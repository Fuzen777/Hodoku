#[tauri::command]
pub async fn browse_icon(
    extension: String,
    folder: bool,
    size: u32,
) -> Result<tauri::ipc::Response, String> {
    if !matches!(size, 16 | 32 | 48 | 64 | 96)
        || extension.len() > 64
        || !extension
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '+'))
    {
        return Err("Invalid icon request".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(windows)]
        if let Some(bytes) = render(&extension, folder, size) {
            return Ok(tauri::ipc::Response::new(bytes));
        }
        Err("No system icon".to_owned())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[cfg(windows)]
fn render(extension: &str, folder: bool, size: u32) -> Option<Vec<u8>> {
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Graphics::Gdi::{
            BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
            DeleteDC, DeleteObject, GdiFlush, SelectObject,
        },
        Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::{
            Shell::{
                SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
            },
            WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx},
        },
    };
    let name = if folder || extension.is_empty() {
        "item".to_owned()
    } else {
        format!("item.{extension}")
    };
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let attributes = if folder {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    let flags = SHGFI_ICON | SHGFI_USEFILEATTRIBUTES | if size == 16 { SHGFI_SMALLICON } else { 0 };
    let edge = size as i32;
    let mut bitmap = BITMAPINFO::default();
    bitmap.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bitmap.bmiHeader.biWidth = edge;
    bitmap.bmiHeader.biHeight = -edge;
    bitmap.bmiHeader.biPlanes = 1;
    bitmap.bmiHeader.biBitCount = 32;
    let mut info = SHFILEINFOW::default();
    let mut bits = null_mut();
    // SAFETY: Only a synthetic name reaches the shell. The top-down 32-bit DIB owns
    // size * size pixels until it is deselected and released below on the same thread.
    unsafe {
        let initialized = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let found = SHGetFileInfoW(
            wide.as_ptr(),
            attributes,
            &mut info,
            size_of::<SHFILEINFOW>() as u32,
            flags,
        );
        let dc = CreateCompatibleDC(null_mut());
        let dib = CreateDIBSection(dc, &bitmap, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut result = None;
        if found != 0 && !info.hIcon.is_null() && !dc.is_null() && !dib.is_null() && !bits.is_null()
        {
            let old = SelectObject(dc, dib);
            if !old.is_null() {
                // Render against both backgrounds to recover alpha even for legacy masked icons.
                let draw = |background: u8| {
                    let length = (size * size * 4) as usize;
                    bits.cast::<u8>().write_bytes(background, length);
                    let ok = DrawIconEx(dc, 0, 0, info.hIcon, edge, edge, 0, null_mut(), DI_NORMAL);
                    GdiFlush();
                    (ok != 0)
                        .then(|| std::slice::from_raw_parts(bits.cast::<u8>(), length).to_vec())
                };
                if let (Some(mut dark), Some(light)) = (draw(0), draw(255)) {
                    for (pixel, white) in dark
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(light.as_chunks::<4>().0)
                    {
                        let alpha = 255 - white[0].saturating_sub(pixel[0]);
                        pixel.swap(0, 2);
                        pixel[3] = alpha;
                        if alpha > 0 {
                            for channel in &mut pixel[..3] {
                                *channel =
                                    (u16::from(*channel) * 255 / u16::from(alpha)).min(255) as u8;
                            }
                        }
                    }
                    result = Some(dark);
                }
                SelectObject(dc, old);
            }
        }
        if !dib.is_null() {
            DeleteObject(dib);
        }
        if !dc.is_null() {
            DeleteDC(dc);
        }
        if !info.hIcon.is_null() {
            DestroyIcon(info.hIcon);
        }
        if initialized {
            CoUninitialize();
        }
        result
    }
}

#[cfg(all(test, windows))]
#[test]
fn shell_icons_have_visible_pixels() {
    for (extension, folder, size) in [("md", false, 16), ("", true, 32), ("exe", false, 64)] {
        let pixels = render(extension, folder, size).unwrap();
        assert_eq!(pixels.len(), (size * size * 4) as usize);
        assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
    }
}
