use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HDC, HGDIOBJ,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    UpdateLayeredWindow, MB_ICONINFORMATION, SW_SHOWNORMAL, ULW_ALPHA,
};

pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn open_path_with_shell(path: &str) {
    let verb = to_wide_null("open");
    let target = to_wide_null(path);
    unsafe {
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn play_timer_chime() {
    unsafe {
        let _ = MessageBeep(MB_ICONINFORMATION);
    }
}

/// Presents a premultiplied RGBA8 tiny-skia pixmap onto a WS_EX_LAYERED Win32 window
/// using UpdateLayeredWindow (per-pixel alpha, zero GPU driver dependency).
pub fn present_layered_rgba(
    hwnd: HWND,
    dst_x: i32,
    dst_y: i32,
    width: i32,
    height: i32,
    rgba_premul: &[u8],
) {
    if width <= 0 || height <= 0 {
        return;
    }
    let expected = (width as usize) * (height as usize) * 4;
    if rgba_premul.len() < expected {
        return;
    }

    unsafe {
        let screen_dc: HDC = GetDC(HWND::default());
        if screen_dc.0.is_null() {
            return;
        }
        let mem_dc: HDC = CreateCompatibleDC(screen_dc);
        if mem_dc.0.is_null() {
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return;
        }

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };

        let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbm_res = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0);
        if let Ok(hbm) = hbm_res {
            if !hbm.0.is_null() && !bits_ptr.is_null() {
                // Convert RGBA premultiplied -> BGRA premultiplied for GDI
                let dst = std::slice::from_raw_parts_mut(bits_ptr as *mut u8, expected);
                for (d, s) in dst.chunks_exact_mut(4).zip(rgba_premul[..expected].chunks_exact(4)) {
                    d[0] = s[2]; // B
                    d[1] = s[1]; // G
                    d[2] = s[0]; // R
                    d[3] = s[3]; // A
                }

                let hobj = HGDIOBJ(hbm.0);
                let old_obj = SelectObject(mem_dc, hobj);
                let pt_dst = POINT { x: dst_x, y: dst_y };
                let size = SIZE {
                    cx: width,
                    cy: height,
                };
                let pt_src = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };

                let _ = UpdateLayeredWindow(
                    hwnd,
                    screen_dc,
                    Some(&pt_dst),
                    Some(&size),
                    mem_dc,
                    Some(&pt_src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );

                SelectObject(mem_dc, old_obj);
            }
            let _ = DeleteObject(HGDIOBJ(hbm.0));
        }

        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(HWND::default(), screen_dc);
    }
}
