//! RAR archive reader (RAR 4 and 5, single or split) via `unrar_sys`, with OS clutter filtering,
//! pause/cancel support, and byte + file progress reporting.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::c_int;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use unrar_sys as native;

use super::clutter;
use super::files::{EntryFile, Output, from_file_time, system_time_to_ms};
use super::{ArchiveEntry, Failure, Listing};

/// UnRAR keeps global error-handler state, so only one archive is processed at a time.
fn one_at_a_time() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(Mutex::default)
}

const NAME_LENGTH: usize = 2048;

struct Handle(*const native::Handle);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: handle came from `RAROpenArchiveEx` and is closed once here.
        unsafe {
            native::RARCloseArchive(self.0);
        }
    }
}

struct Session<'s, 'a> {
    password: Option<Vec<native::WCHAR>>,
    missing: RefCell<Option<String>>,
    asked_password: Cell<bool>,
    writing: RefCell<Writing<'s, 'a>>,
}

struct DestFile {
    file: File,
    part_path: PathBuf,
    final_path: PathBuf,
}

impl DestFile {
    fn open(final_path: PathBuf) -> Result<Self, Failure> {
        let part_path = final_path.with_extension("part");
        let file = File::create(&part_path).map_err(|error| Failure::write(&part_path, &error))?;
        Ok(Self {
            file,
            part_path,
            final_path,
        })
    }

    fn write_all(&mut self, data: &[u8]) -> Result<(), Failure> {
        self.file
            .write_all(data)
            .map_err(|error| Failure::write(&self.part_path, &error))
    }

    fn finish(self) -> Result<PathBuf, Failure> {
        drop(self.file);
        fs::rename(&self.part_path, &self.final_path).map_err(|error| {
            let _ = fs::remove_file(&self.part_path);
            Failure::write(&self.final_path, &error)
        })?;
        Ok(self.final_path)
    }

    fn discard(self) {
        drop(self.file);
        let _ = fs::remove_file(&self.part_path);
    }
}

struct Writing<'s, 'a> {
    output: Option<&'s mut Output<'a>>,
    entry: Option<EntryFile>,
    dest_file: Option<DestFile>,
    stopped: Option<Failure>,
}

impl<'s, 'a> Session<'s, 'a> {
    fn new(password: Option<&str>, output: Option<&'s mut Output<'a>>) -> Self {
        Self {
            password: password.map(|pw| pw.chars().map(wide_char).chain([0]).collect()),
            missing: RefCell::new(None),
            asked_password: Cell::new(false),
            writing: RefCell::new(Writing {
                output,
                entry: None,
                dest_file: None,
                stopped: None,
            }),
        }
    }

    fn address(&self) -> native::LPARAM {
        self as *const Self as native::LPARAM
    }

    fn write(&self, data: &[u8]) -> bool {
        let mut writing = self.writing.borrow_mut();
        let Writing {
            output,
            entry,
            dest_file,
            stopped,
        } = &mut *writing;
        if let Some(dest) = dest_file.as_mut() {
            return match dest.write_all(data) {
                Ok(()) => true,
                Err(failure) => {
                    *stopped = Some(failure);
                    false
                }
            };
        }
        let (Some(output), Some(entry)) = (output.as_deref_mut(), entry.as_mut()) else {
            return true;
        };
        if !output.wait_ready() {
            *stopped = Some(Failure::Cancelled);
            return false;
        }
        match entry.write(data).and_then(|()| output.wrote(data.len())) {
            Ok(()) => true,
            Err(failure) => {
                *stopped = Some(failure);
                false
            }
        }
    }

    fn with_output<T>(&self, act: impl FnOnce(&mut Output<'a>) -> T) -> Option<T> {
        self.writing.borrow_mut().output.as_deref_mut().map(act)
    }

    fn failure(&self, code: c_int) -> Failure {
        if let Some(stopped) = self.writing.borrow_mut().stopped.take() {
            return stopped;
        }
        if let Some(missing) = self.missing.borrow_mut().take() {
            return Failure::Missing(missing);
        }
        match code {
            native::ERAR_MISSING_PASSWORD => Failure::NeedsPassword,
            native::ERAR_BAD_PASSWORD => Failure::WrongPassword,
            // RAR 4 cannot distinguish a wrong password from corrupt data.
            native::ERAR_BAD_DATA if self.asked_password.get() && self.password.is_some() => {
                Failure::WrongPassword
            }
            native::ERAR_BAD_DATA => Failure::Damaged("a file's data is damaged".to_owned()),
            native::ERAR_BAD_ARCHIVE | native::ERAR_UNKNOWN_FORMAT => {
                Failure::Damaged("not a rar archive, or a damaged one".to_owned())
            }
            native::ERAR_EOPEN => Failure::Damaged("a part couldn't be opened".to_owned()),
            native::ERAR_EREAD => Failure::Damaged("a part couldn't be read".to_owned()),
            native::ERAR_NO_MEMORY => Failure::Damaged("not enough memory".to_owned()),
            native::ERAR_SMALL_BUF | native::ERAR_EREFERENCE => {
                Failure::Unsupported(format!("unrar error {code}"))
            }
            code => Failure::Damaged(format!("unrar error {code}")),
        }
    }
}

extern "C" fn callback(
    message: native::UINT,
    user_data: native::LPARAM,
    first: native::LPARAM,
    second: native::LPARAM,
) -> c_int {
    // SAFETY: `user_data` points to the `Session` which outlives the archive handle.
    let session = unsafe { &*(user_data as *const Session) };
    match message {
        native::UCM_CHANGEVOLUMEW if second == native::RAR_VOL_ASK => {
            // SAFETY: UnRAR provides a NUL-terminated wide string up to `NAME_LENGTH`.
            let name = unsafe { wide_string(first as *const native::WCHAR, NAME_LENGTH) };
            let name = Path::new(&name)
                .file_name()
                .map_or(name.clone(), |n| n.to_string_lossy().into_owned());
            *session.missing.borrow_mut() = Some(name);
            -1
        }
        native::UCM_NEEDPASSWORDW => {
            session.asked_password.set(true);
            match &session.password {
                Some(password)
                    if usize::try_from(second).is_ok_and(|room| password.len() <= room) =>
                {
                    // SAFETY: buffer holds at least `second` wide chars and `password` fits.
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            password.as_ptr(),
                            first as *mut native::WCHAR,
                            password.len(),
                        );
                    }
                    1
                }
                _ => -1,
            }
        }
        native::UCM_NEEDPASSWORD => -1,
        native::UCM_PROCESSDATA => {
            let Ok(length) = usize::try_from(second) else {
                return -1;
            };
            // SAFETY: UnRAR passes `second` readable bytes valid for the callback duration.
            let data = unsafe { std::slice::from_raw_parts(first as *const u8, length) };
            if session.write(data) { 0 } else { -1 }
        }
        _ => 0,
    }
}

fn open(first: &Path, mode: std::ffi::c_uint, session: &Session) -> Result<Handle, Failure> {
    let name = ArchiveName::of(first)?;
    let mut data = name.open_data(mode);
    data.callback = Some(callback);
    data.user_data = session.address();
    // SAFETY: `data` and `name` outlive the call; `session` outlives the handle.
    let handle = unsafe { native::RAROpenArchiveEx((&raw mut data).cast_const()) };
    if handle.is_null() || data.open_result != 0 {
        if !handle.is_null() {
            drop(Handle(handle));
        }
        return Err(
            session.failure(c_int::try_from(data.open_result).unwrap_or(native::ERAR_UNKNOWN))
        );
    }
    let handle = Handle(handle);
    // SAFETY: handle is open and `session` outlives it.
    unsafe { native::RARSetCallback(handle.0, Some(callback), session.address()) };
    Ok(handle)
}

fn next_header(
    handle: &Handle,
    session: &Session,
) -> Result<Option<Box<native::HeaderDataEx>>, Failure> {
    let mut header = Box::<native::HeaderDataEx>::default();
    // SAFETY: handle is open and `header` is valid storage filled by UnRAR.
    let code = unsafe { native::RARReadHeaderEx(handle.0, (&raw mut *header).cast_const()) };
    match code {
        native::ERAR_SUCCESS => Ok(Some(header)),
        native::ERAR_END_ARCHIVE => Ok(None),
        code => Err(session.failure(code)),
    }
}

fn process(handle: &Handle, session: &Session, operation: c_int) -> Result<(), Failure> {
    // SAFETY: handle is open; null paths are valid for skip/test operations.
    let code =
        unsafe { native::RARProcessFileW(handle.0, operation, std::ptr::null(), std::ptr::null()) };
    if code == native::ERAR_SUCCESS {
        Ok(())
    } else {
        Err(session.failure(code))
    }
}

fn size_of(header: &native::HeaderDataEx) -> u64 {
    u64::from(header.unp_size_high) << 32 | u64::from(header.unp_size)
}

fn is_directory(header: &native::HeaderDataEx) -> bool {
    header.flags & native::RHDF_DIRECTORY != 0
}

pub(super) fn list(first: &Path, password: Option<&str>) -> Result<Listing, Failure> {
    let _guard = one_at_a_time()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let session = Session::new(password, None);
    let handle = open(first, native::RAR_OM_LIST, &session)?;
    let mut listing = Listing::default();
    while let Some(header) = next_header(&handle, &session)? {
        // SAFETY: `header.filename_w` is a NUL-terminated fixed buffer.
        let name = unsafe { wide_string(header.filename_w.as_ptr(), header.filename_w.len()) };
        if !is_directory(&header) && header.redir_type == 0 && !clutter::is_clutter(&name) {
            listing.bytes = listing.bytes.saturating_add(size_of(&header));
            listing.files = listing.files.saturating_add(1);
        }
        process(&handle, &session, native::RAR_SKIP)?;
    }
    Ok(listing)
}

pub(crate) struct PartialRarListing {
    pub(crate) entries: Vec<ArchiveEntry>,
    pub(crate) has_encrypted: bool,
    pub(crate) missing_part: Option<String>,
}

fn entry_from_header(header: &native::HeaderDataEx, index: u32) -> (ArchiveEntry, bool) {
    // SAFETY: `header.filename_w` is a NUL-terminated fixed buffer.
    let path = unsafe { wide_string(header.filename_w.as_ptr(), header.filename_w.len()) }
        .replace('\\', "/");
    let is_dir = is_directory(header);
    let is_symlink = header.redir_type != 0;
    let encrypted = header.flags & native::RHDF_ENCRYPTED != 0;
    let entry_has_encrypted = !is_dir && !is_symlink && encrypted;
    let packed_size =
        (!is_dir).then(|| u64::from(header.pack_size_high) << 32 | u64::from(header.pack_size));
    let modified_ticks = u64::from(header.mtime_high) << 32 | u64::from(header.mtime_low);
    let modified_ms = (modified_ticks != 0)
        .then(|| from_file_time(modified_ticks))
        .flatten()
        .and_then(system_time_to_ms);
    let method = match header.method {
        0x30 => Some("Store".to_owned()),
        0x31 => Some("Fastest".to_owned()),
        0x32 => Some("Fast".to_owned()),
        0x33 => Some("Normal".to_owned()),
        0x34 => Some("Good".to_owned()),
        0x35 => Some("Best".to_owned()),
        _ => None,
    };
    let crc = (!is_dir && header.file_crc != 0).then(|| format!("{:08X}", header.file_crc));
    (
        ArchiveEntry {
            index,
            path,
            size: size_of(header),
            is_dir,
            is_symlink,
            encrypted,
            packed_size,
            modified_ms,
            method,
            crc,
        },
        entry_has_encrypted,
    )
}

/// Lists readable entries from available RAR volumes. If a subsequent volume is missing after at
/// least one entry was read, returns the collected entries together with `missing_part`.
pub(crate) fn list_entries_partial(
    first: &Path,
    password: Option<&str>,
) -> Result<PartialRarListing, Failure> {
    let _guard = one_at_a_time()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let session = Session::new(password, None);
    let handle = open(first, native::RAR_OM_LIST, &session)?;
    let mut entries = Vec::new();
    let mut has_encrypted = false;
    let mut missing_part = None;
    let mut index = 0_u32;
    loop {
        let header = match next_header(&handle, &session) {
            Ok(Some(header)) => header,
            Ok(None) => break,
            Err(Failure::Missing(part)) => {
                missing_part = Some(part);
                break;
            }
            Err(failure) => return Err(failure),
        };
        let (entry, encrypted) = entry_from_header(&header, index);
        if encrypted {
            has_encrypted = true;
        }
        entries.push(entry);
        match process(&handle, &session, native::RAR_SKIP) {
            Ok(()) => {}
            Err(Failure::Missing(part)) => {
                missing_part = Some(part);
                break;
            }
            Err(failure) => return Err(failure),
        }
        index = index
            .checked_add(1)
            .ok_or_else(|| Failure::Unsupported("too many archive entries".to_owned()))?;
    }
    if let Some(part) = missing_part.as_ref()
        && entries.is_empty()
    {
        return Err(Failure::Missing(part.clone()));
    }
    Ok(PartialRarListing {
        entries,
        has_encrypted,
        missing_part,
    })
}

pub(crate) fn list_entries(
    first: &Path,
    password: Option<&str>,
) -> Result<(Vec<ArchiveEntry>, bool), Failure> {
    let partial = list_entries_partial(first, password)?;
    if let Some(part) = partial.missing_part {
        return Err(Failure::Missing(part));
    }
    Ok((partial.entries, partial.has_encrypted))
}

pub(super) fn unpack_selected(
    first: &Path,
    selected_indices: &HashSet<u32>,
    password: Option<&str>,
    output: &mut Output,
) -> Result<(), Failure> {
    if selected_indices.is_empty() {
        return Ok(());
    }
    let _guard = one_at_a_time()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let session = Session::new(password, Some(output));
    let handle = open(first, native::RAR_OM_EXTRACT, &session)?;
    let mut index = 0_u32;
    let mut remaining = selected_indices.len();
    while let Some(header) = next_header(&handle, &session)? {
        if session
            .with_output(|out| out.wait_ready())
            .is_some_and(|ready| !ready)
        {
            return Err(Failure::Cancelled);
        }
        if !selected_indices.contains(&index) {
            process(&handle, &session, native::RAR_SKIP)?;
            index = index.saturating_add(1);
            continue;
        }
        remaining = remaining.saturating_sub(1);
        // SAFETY: `header.filename_w` is a NUL-terminated fixed buffer.
        let name = unsafe { wide_string(header.filename_w.as_ptr(), header.filename_w.len()) };
        if clutter::is_clutter(&name) {
            process(&handle, &session, native::RAR_SKIP)?;
            index = index.saturating_add(1);
            if remaining == 0 {
                break;
            }
            continue;
        }
        let modified_ticks = u64::from(header.mtime_high) << 32 | u64::from(header.mtime_low);
        let modified = (modified_ticks != 0)
            .then(|| from_file_time(modified_ticks))
            .flatten();
        if header.redir_type != 0 {
            session.with_output(|out| out.leave_out(&name));
            process(&handle, &session, native::RAR_SKIP)?;
            index = index.saturating_add(1);
            if remaining == 0 {
                break;
            }
            continue;
        }
        if is_directory(&header) {
            session
                .with_output(|out| out.directory(&name))
                .transpose()?;
            process(&handle, &session, native::RAR_SKIP)?;
            index = index.saturating_add(1);
            if remaining == 0 {
                break;
            }
            continue;
        }
        let entry = session
            .with_output(|out| out.open(&name))
            .transpose()?
            .flatten();
        let Some(entry) = entry else {
            process(&handle, &session, native::RAR_SKIP)?;
            index = index.saturating_add(1);
            if remaining == 0 {
                break;
            }
            continue;
        };
        session.writing.borrow_mut().entry = Some(entry);
        let tested = process(&handle, &session, native::RAR_TEST);
        let entry = session.writing.borrow_mut().entry.take();
        match (tested, entry) {
            (Ok(()), Some(entry)) => {
                entry.close(modified)?;
                session.with_output(Output::finish_file);
            }
            (Err(failure), entry) => {
                if let Some(entry) = entry {
                    entry.discard();
                }
                return Err(failure);
            }
            (Ok(()), None) => {}
        }
        index = index.saturating_add(1);
        if remaining == 0 {
            break;
        }
    }
    Ok(())
}

/// Tests `password` against a single RAR entry in memory without writing to disk.
pub(super) fn verify_password(
    first: &Path,
    entry_index: u32,
    password: Option<&str>,
) -> Result<(), Failure> {
    let _guard = one_at_a_time()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let session = Session::new(password, None);
    let handle = open(first, native::RAR_OM_EXTRACT, &session)?;
    let mut index = 0_u32;
    while let Some(_header) = next_header(&handle, &session)? {
        if index == entry_index {
            return process(&handle, &session, native::RAR_TEST);
        }
        process(&handle, &session, native::RAR_SKIP)?;
        index = index.saturating_add(1);
    }
    Ok(())
}

pub(super) fn extract_entries_to(
    first: &Path,
    entry_indices: &[u32],
    password: Option<&str>,
    dest_dir: &Path,
) -> Result<HashMap<u32, PathBuf>, Failure> {
    if entry_indices.is_empty() {
        return Ok(HashMap::new());
    }
    fs::create_dir_all(dest_dir).map_err(|error| Failure::write(dest_dir, &error))?;
    let wanted: HashSet<u32> = entry_indices.iter().copied().collect();
    let _guard = one_at_a_time()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let session = Session::new(password, None);
    let handle = open(first, native::RAR_OM_EXTRACT, &session)?;
    let mut extracted = HashMap::with_capacity(wanted.len());
    let mut index = 0_u32;
    while let Some(header) = next_header(&handle, &session)? {
        let take = wanted.contains(&index) && !is_directory(&header) && header.redir_type == 0;
        if !take {
            process(&handle, &session, native::RAR_SKIP)?;
            index = index.saturating_add(1);
            continue;
        }
        let final_path = dest_dir.join(format!("entry-{index}.bin"));
        session.writing.borrow_mut().dest_file = Some(DestFile::open(final_path)?);
        let tested = process(&handle, &session, native::RAR_TEST);
        let dest = session.writing.borrow_mut().dest_file.take();
        match (tested, dest) {
            (Ok(()), Some(dest)) => {
                extracted.insert(index, dest.finish()?);
            }
            (Err(failure), dest) => {
                if let Some(dest) = dest {
                    dest.discard();
                }
                return Err(failure);
            }
            (Ok(()), None) => {}
        }
        if extracted.len() == wanted.len() {
            break;
        }
        index = index.saturating_add(1);
    }
    Ok(extracted)
}

pub(super) fn unpack(
    first: &Path,
    password: Option<&str>,
    output: &mut Output,
) -> Result<(), Failure> {
    let _guard = one_at_a_time()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let session = Session::new(password, Some(output));
    let handle = open(first, native::RAR_OM_EXTRACT, &session)?;
    while let Some(header) = next_header(&handle, &session)? {
        if session
            .with_output(|out| out.wait_ready())
            .is_some_and(|ready| !ready)
        {
            return Err(Failure::Cancelled);
        }
        // SAFETY: `header.filename_w` is a NUL-terminated fixed buffer.
        let name = unsafe { wide_string(header.filename_w.as_ptr(), header.filename_w.len()) };
        if clutter::is_clutter(&name) {
            process(&handle, &session, native::RAR_SKIP)?;
            continue;
        }
        let modified_ticks = u64::from(header.mtime_high) << 32 | u64::from(header.mtime_low);
        let modified = (modified_ticks != 0)
            .then(|| from_file_time(modified_ticks))
            .flatten();
        if header.redir_type != 0 {
            session.with_output(|out| out.leave_out(&name));
            process(&handle, &session, native::RAR_SKIP)?;
            continue;
        }
        if is_directory(&header) {
            session
                .with_output(|out| out.directory(&name))
                .transpose()?;
            process(&handle, &session, native::RAR_SKIP)?;
            continue;
        }
        let entry = session
            .with_output(|out| out.open(&name))
            .transpose()?
            .flatten();
        let Some(entry) = entry else {
            process(&handle, &session, native::RAR_SKIP)?;
            continue;
        };
        session.writing.borrow_mut().entry = Some(entry);
        let tested = process(&handle, &session, native::RAR_TEST);
        let entry = session.writing.borrow_mut().entry.take();
        match (tested, entry) {
            (Ok(()), Some(entry)) => {
                entry.close(modified)?;
                session.with_output(Output::finish_file);
            }
            (Err(failure), entry) => {
                if let Some(entry) = entry {
                    entry.discard();
                }
                return Err(failure);
            }
            (Ok(()), None) => {}
        }
    }
    Ok(())
}

#[cfg(windows)]
fn wide_char(character: char) -> native::WCHAR {
    u16::try_from(u32::from(character)).unwrap_or(0xFFFD)
}

#[cfg(not(windows))]
fn wide_char(character: char) -> native::WCHAR {
    native::WCHAR::try_from(u32::from(character)).unwrap_or(0xFFFD)
}

/// # Safety
/// `pointer` must point to at least `length` readable wide characters, or to a NUL before them.
#[cfg(windows)]
unsafe fn wide_string(pointer: *const native::WCHAR, length: usize) -> String {
    // SAFETY: guaranteed by caller.
    let chars = unsafe { std::slice::from_raw_parts(pointer, length) };
    let end = chars.iter().position(|&unit| unit == 0).unwrap_or(length);
    String::from_utf16_lossy(&chars[..end])
}

#[cfg(not(windows))]
unsafe fn wide_string(pointer: *const native::WCHAR, length: usize) -> String {
    // SAFETY: guaranteed by caller.
    let chars = unsafe { std::slice::from_raw_parts(pointer, length) };
    chars
        .iter()
        .take_while(|&&unit| unit != 0)
        .map(|&unit| {
            u32::try_from(unit)
                .ok()
                .and_then(char::from_u32)
                .unwrap_or(char::REPLACEMENT_CHARACTER)
        })
        .collect()
}

struct ArchiveName {
    #[cfg(windows)]
    wide: Vec<u16>,
    #[cfg(not(windows))]
    narrow: std::ffi::CString,
}

impl ArchiveName {
    #[cfg(windows)]
    fn of(path: &Path) -> Result<Self, Failure> {
        use std::os::windows::ffi::OsStrExt;
        Ok(Self {
            wide: path.as_os_str().encode_wide().chain([0]).collect(),
        })
    }

    #[cfg(not(windows))]
    fn of(path: &Path) -> Result<Self, Failure> {
        use std::os::unix::ffi::OsStrExt;
        std::ffi::CString::new(path.as_os_str().as_bytes())
            .map(|narrow| Self { narrow })
            .map_err(|_| Failure::Damaged("a NUL in its path".to_owned()))
    }

    #[cfg(windows)]
    fn open_data(&self, mode: std::ffi::c_uint) -> native::OpenArchiveDataEx {
        native::OpenArchiveDataEx::new(self.wide.as_ptr(), mode)
    }

    #[cfg(not(windows))]
    fn open_data(&self, mode: std::ffi::c_uint) -> native::OpenArchiveDataEx {
        native::OpenArchiveDataEx::new(self.narrow.as_ptr(), mode)
    }
}
