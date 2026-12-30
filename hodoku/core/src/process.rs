//! Runs external helper programs (7-Zip) without a console window, inside a Windows Job Object so
//! cancelling terminates the entire process tree, with thread suspend/resume support for `PauseToken`.

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::cancel::CancelToken;
use crate::pause::PauseToken;

/// Poll interval for cancellation, pause/resume transitions, timeouts, and exited children.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// A program invocation with arguments.
#[derive(Debug, Clone)]
pub struct ProgramCommand {
    program: PathBuf,
    args: Vec<OsString>,
}

impl ProgramCommand {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
        }
    }

    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn program(&self) -> &Path {
        &self.program
    }
}

/// One line emitted by a child process. Both `\n` and `\r` terminate a line so progress updates
/// rewritten in place (such as 7-Zip's `-bsp1`) arrive live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputLine {
    Stdout(String),
    Stderr(String),
}

impl OutputLine {
    pub fn text(&self) -> &str {
        match self {
            Self::Stdout(text) | Self::Stderr(text) => text,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error("couldn't start {program}: {source}")]
    Start { program: PathBuf, source: io::Error },
    #[error("cancelled")]
    Cancelled,
    #[error("didn't finish in time")]
    TimedOut,
    #[error("couldn't wait for the program: {0}")]
    Wait(io::Error),
}

/// Collected exit status and lines from a finished invocation.
#[derive(Debug)]
pub struct CollectedOutput {
    pub status: ExitStatus,
    pub lines: Vec<OutputLine>,
}

impl CollectedOutput {
    pub fn stdout_text(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            if let OutputLine::Stdout(text) = line {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(text);
            }
        }
        out
    }

    pub fn stderr_text(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            if let OutputLine::Stderr(text) = line {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(text);
            }
        }
        out
    }
}

/// Runs `command` to completion, streaming output lines to `on_line`, honoring `cancel` and `pause`.
pub fn run_streaming(
    command: &ProgramCommand,
    cancel: &CancelToken,
    pause: &PauseToken,
    timeout: Option<Duration>,
    mut on_line: impl FnMut(OutputLine),
) -> Result<ExitStatus, RunError> {
    if cancel.is_cancelled() {
        return Err(RunError::Cancelled);
    }
    let started = Instant::now();
    let mut process = SpawnedProcess::start(command)?;
    let (sender, lines) = mpsc::channel();
    if let Some(stdout) = process.child.stdout.take() {
        forward_lines(stdout, OutputLine::Stdout, sender.clone());
    }
    if let Some(stderr) = process.child.stderr.take() {
        forward_lines(stderr, OutputLine::Stderr, sender);
    }

    let mut suspended = false;
    let mut stopped_because: Option<RunError> = None;

    loop {
        match lines.recv_timeout(POLL_INTERVAL) {
            Ok(line) => on_line(line),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if process.has_exited() {
                    process.end_tree();
                }
            }
        }

        if stopped_because.is_none() {
            if cancel.is_cancelled() {
                stopped_because = Some(RunError::Cancelled);
            } else if timeout.is_some_and(|limit| started.elapsed() >= limit) {
                stopped_because = Some(RunError::TimedOut);
            }
            if stopped_because.is_some() {
                if suspended {
                    process.resume();
                    suspended = false;
                }
                process.end_tree();
                break;
            }

            let want_pause = pause.is_paused();
            if want_pause && !suspended && !process.has_exited() {
                process.suspend();
                suspended = true;
            } else if !want_pause && suspended {
                process.resume();
                suspended = false;
            }
        }
    }

    if suspended {
        process.resume();
    }
    let status = process.child.wait().map_err(RunError::Wait)?;
    match stopped_because {
        Some(reason) => Err(reason),
        None => Ok(status),
    }
}

/// Runs `command` and collects all stdout and stderr lines.
pub fn run_collecting(
    command: &ProgramCommand,
    cancel: &CancelToken,
    timeout: Option<Duration>,
) -> Result<CollectedOutput, RunError> {
    let pause = PauseToken::new();
    let mut lines = Vec::new();
    let status = run_streaming(command, cancel, &pause, timeout, |line| lines.push(line))?;
    Ok(CollectedOutput { status, lines })
}

fn forward_lines(
    source: impl Read + Send + 'static,
    wrap: fn(String) -> OutputLine,
    sender: Sender<OutputLine>,
) {
    thread::spawn(move || {
        let mut reader = BufReader::new(source);
        let mut buffer = Vec::new();
        loop {
            match read_until_line_end(&mut reader, &mut buffer) {
                Ok(0) | Err(_) => return,
                Ok(_) => {
                    if buffer.is_empty() {
                        continue;
                    }
                    let line = wrap(String::from_utf8_lossy(&buffer).into_owned());
                    if sender.send(line).is_err() {
                        return;
                    }
                }
            }
        }
    });
}

/// Reads bytes up to `\n` or `\r` (consuming the delimiter), without buffering until `\n` when a
/// child emits `\r`-separated progress updates.
fn read_until_line_end(reader: &mut impl BufRead, out: &mut Vec<u8>) -> io::Result<usize> {
    out.clear();
    let mut total = 0_usize;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(total);
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n' || b == b'\r') {
            out.extend_from_slice(&available[..pos]);
            let consumed = pos + 1;
            reader.consume(consumed);
            return Ok(total + consumed);
        }
        let len = available.len();
        out.extend_from_slice(available);
        reader.consume(len);
        total += len;
    }
}

/// Read a bounded binary prefix, draining the rest for password and CRC validation.
pub(crate) fn read_binary(
    command: &ProgramCommand,
    limit: u64,
) -> Result<(ExitStatus, Vec<u8>, String), RunError> {
    let mut process = SpawnedProcess::start(command)?;
    let stdout = process.child.stdout.take().expect("piped output");
    let stderr = process.child.stderr.take().expect("piped errors");
    fn collect(mut pipe: impl Read, limit: u64) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        pipe.by_ref().take(limit).read_to_end(&mut bytes)?;
        io::copy(&mut pipe, &mut io::sink())?;
        Ok(bytes)
    }
    let output = thread::spawn(move || collect(stdout, limit));
    let errors = thread::spawn(move || collect(stderr, 8192));
    let start = Instant::now();
    while !process.has_exited() {
        if start.elapsed() > Duration::from_secs(60) {
            process.end_tree();
            let _ = process.child.wait();
            return Err(RunError::TimedOut);
        }
        thread::sleep(POLL_INTERVAL);
    }
    let status = process.child.wait().map_err(RunError::Wait)?;
    let join = |reader: thread::JoinHandle<io::Result<Vec<u8>>>| {
        reader
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("preview reader stopped")))
            .map_err(RunError::Wait)
    };
    Ok((
        status,
        join(output)?,
        String::from_utf8_lossy(&join(errors)?).into_owned(),
    ))
}

struct SpawnedProcess {
    child: Child,
    tree: process_tree::ProcessTree,
}

impl SpawnedProcess {
    fn start(command: &ProgramCommand) -> Result<Self, RunError> {
        let mut std_command = Command::new(&command.program);
        std_command
            .args(&command.args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let (child, tree) =
            process_tree::spawn(&mut std_command).map_err(|source| RunError::Start {
                program: command.program.clone(),
                source,
            })?;
        Ok(Self { child, tree })
    }

    fn has_exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    fn end_tree(&mut self) {
        self.tree.end(&mut self.child);
    }

    fn suspend(&self) {
        self.tree.suspend(self.child.id());
    }

    fn resume(&self) {
        self.tree.resume(self.child.id());
    }
}

#[cfg(windows)]
mod process_tree {
    use std::io;
    use std::mem;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};
    use std::ptr;

    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, SuspendThread,
        THREAD_SUSPEND_RESUME,
    };

    pub struct ProcessTree {
        job: OwnedHandle,
    }

    impl ProcessTree {
        pub fn end(&self, _child: &mut Child) {
            // SAFETY: `job` is an open job object owned by this struct.
            unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
        }

        pub fn suspend(&self, process_id: u32) {
            let _ = for_each_thread(process_id, |thread| {
                // SAFETY: `thread` is open with THREAD_SUSPEND_RESUME access.
                unsafe { SuspendThread(thread.as_raw_handle()) != u32::MAX }
            });
        }

        pub fn resume(&self, process_id: u32) {
            let _ = for_each_thread(process_id, |thread| {
                // SAFETY: `thread` is open with THREAD_SUSPEND_RESUME access.
                unsafe { ResumeThread(thread.as_raw_handle()) != u32::MAX }
            });
        }
    }

    pub fn spawn(command: &mut Command) -> io::Result<(Child, ProcessTree)> {
        let job = create_job()?;
        command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        let mut child = command.spawn()?;

        // SAFETY: both handles are valid and owned.
        let assigned =
            unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } != 0;
        let started = if assigned {
            resume_threads(child.id())
        } else {
            Err(io::Error::last_os_error())
        };
        if let Err(error) = started {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok((child, ProcessTree { job }))
    }

    fn create_job() -> io::Result<OwnedHandle> {
        // SAFETY: null attributes/name creates a default unnamed job object.
        let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `handle` is freshly returned and uniquely owned.
        let job = unsafe { OwnedHandle::from_raw_handle(handle) };

        // SAFETY: zeroed is valid for plain-data JOBOBJECT_EXTENDED_LIMIT_INFORMATION.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: pointer and size describe `limits`, which outlives the call.
        let set = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    fn for_each_thread(
        process_id: u32,
        mut act: impl FnMut(&OwnedHandle) -> bool,
    ) -> io::Result<bool> {
        // SAFETY: plain ToolHelp snapshot call.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `snapshot` is a new valid handle uniquely owned here.
        let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };

        // SAFETY: zeroed is valid for THREADENTRY32.
        let mut entry: THREADENTRY32 = unsafe { mem::zeroed() };
        entry.dwSize = mem::size_of::<THREADENTRY32>() as u32;
        let mut acted_any = false;
        // SAFETY: `entry` has `dwSize` initialized as required.
        let mut has_entry = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) } != 0;
        while has_entry {
            if entry.th32OwnerProcessID == process_id {
                // SAFETY: plain OpenThread call.
                let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if !thread.is_null() {
                    // SAFETY: `thread` is a new valid handle uniquely owned here.
                    let thread = unsafe { OwnedHandle::from_raw_handle(thread) };
                    acted_any |= act(&thread);
                }
            }
            // SAFETY: continues enumerating the valid snapshot.
            has_entry = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) } != 0;
        }
        Ok(acted_any)
    }

    fn resume_threads(process_id: u32) -> io::Result<()> {
        if for_each_thread(process_id, |thread| {
            // SAFETY: `thread` is open with THREAD_SUSPEND_RESUME access.
            unsafe { ResumeThread(thread.as_raw_handle()) != u32::MAX }
        })? {
            Ok(())
        } else {
            Err(io::Error::other(
                "couldn't resume the program after starting it",
            ))
        }
    }
}

#[cfg(not(windows))]
mod process_tree {
    use std::io;
    use std::process::{Child, Command};

    pub struct ProcessTree;

    impl ProcessTree {
        pub fn end(&self, child: &mut Child) {
            let _ = child.kill();
        }

        pub fn suspend(&self, _process_id: u32) {}
        pub fn resume(&self, _process_id: u32) {}
    }

    pub fn spawn(command: &mut Command) -> io::Result<(Child, ProcessTree)> {
        Ok((command.spawn()?, ProcessTree))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn cmd(script: &str) -> ProgramCommand {
        ProgramCommand::new("cmd.exe").args(["/d", "/c", script])
    }

    #[test]
    fn collects_stdout_and_stderr_lines() {
        let output = run_collecting(
            &cmd("echo first&& 1>&2 echo second&& echo third"),
            &CancelToken::new(),
            Some(Duration::from_secs(10)),
        )
        .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout_text(), "first\nthird");
        assert_eq!(output.stderr_text(), "second");
    }

    #[test]
    fn cancelling_terminates_process_tree() {
        let cancel = CancelToken::new();
        let canceller = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(250));
            canceller.cancel();
        });
        let started = Instant::now();
        let err = run_streaming(
            &cmd("ping -n 30 127.0.0.1"),
            &cancel,
            &PauseToken::new(),
            None,
            |_| {},
        )
        .unwrap_err();
        assert!(matches!(err, RunError::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn splits_carriage_return_delimited_updates() {
        let mut reader = io::Cursor::new(b"10%\r50%\r100%\n");
        let mut buf = Vec::new();
        let mut lines = Vec::new();
        while read_until_line_end(&mut reader, &mut buf).unwrap() > 0 {
            lines.push(String::from_utf8_lossy(&buf).into_owned());
        }
        assert_eq!(lines, vec!["10%", "50%", "100%"]);
    }
}
