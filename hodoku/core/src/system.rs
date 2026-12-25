//! Windows build detection for backdrop capability checks.

/// Returns the current Windows build number (for example `22631` on Windows 11 23H2), or `0` on
/// non-Windows platforms.
#[cfg(windows)]
pub fn windows_build() -> u32 {
    #[repr(C)]
    struct OsVersionInfoW {
        dw_os_version_info_size: u32,
        dw_major_version: u32,
        dw_minor_version: u32,
        dw_build_number: u32,
        dw_platform_id: u32,
        sz_csd_version: [u16; 128],
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(version_information: *mut OsVersionInfoW) -> i32;
    }

    let mut info = OsVersionInfoW {
        dw_os_version_info_size: std::mem::size_of::<OsVersionInfoW>() as u32,
        dw_major_version: 0,
        dw_minor_version: 0,
        dw_build_number: 0,
        dw_platform_id: 0,
        sz_csd_version: [0; 128],
    };
    // SAFETY: `info` is valid writable storage with `dw_os_version_info_size` initialized.
    let status = unsafe { RtlGetVersion(&mut info) };
    if status == 0 { info.dw_build_number } else { 0 }
}

#[cfg(not(windows))]
pub fn windows_build() -> u32 {
    0
}

pub fn supports_mica(build: u32) -> bool {
    build >= 22000
}

pub fn supports_mica_alt(build: u32) -> bool {
    build >= 22621
}

pub fn supports_acrylic(build: u32) -> bool {
    build >= 17763
}
