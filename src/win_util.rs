use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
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

/// Persistent offscreen 32-bit premultiplied BGRA DIB surface for zero-flicker,
/// zero-allocation per-frame UpdateLayeredWindow presentation.
/// Recreated ONLY when DPI/monitor size changes — never during animations.
pub struct LayeredSurface {
    screen_dc: HDC,
    mem_dc: HDC,
    hbm: HBITMAP,
    old_obj: HGDIOBJ,
    bits_ptr: *mut u8,
    pub width: i32,
    pub height: i32,
}

impl LayeredSurface {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        let w = width.max(1);
        let h = height.max(1);
        unsafe {
            let screen_dc = GetDC(HWND::default());
            if screen_dc.0.is_null() {
                return None;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.0.is_null() {
                let _ = ReleaseDC(HWND::default(), screen_dc);
                return None;
            }

            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };

            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let Ok(hbm) = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(HWND::default(), screen_dc);
                return None;
            };
            if hbm.0.is_null() || bits.is_null() {
                let _ = DeleteObject(HGDIOBJ(hbm.0));
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(HWND::default(), screen_dc);
                return None;
            }

            let old_obj = SelectObject(mem_dc, HGDIOBJ(hbm.0));
            let total_bytes = (w as usize) * (h as usize) * 4;
            std::ptr::write_bytes(bits as *mut u8, 0, total_bytes);

            Some(Self {
                screen_dc,
                mem_dc,
                hbm,
                old_obj,
                bits_ptr: bits as *mut u8,
                width: w,
                height: h,
            })
        }
    }

    pub fn ensure_size(&mut self, width: i32, height: i32) {
        if self.width != width || self.height != height {
            if let Some(new_surf) = Self::new(width, height) {
                *self = new_surf;
            }
        }
    }

    /// Copies a premultiplied RGBA8 tiny-skia pixmap into the persistent BGRA DIB
    /// and presents it at a FIXED window position (dst_x, dst_y) without resizing the HWND.
    pub fn present(&mut self, hwnd: HWND, dst_x: i32, dst_y: i32, rgba_premul: &[u8]) {
        let total_bytes = (self.width as usize) * (self.height as usize) * 4;
        if rgba_premul.len() < total_bytes {
            return;
        }
        unsafe {
            let dst = std::slice::from_raw_parts_mut(self.bits_ptr, total_bytes);
            // Convert premultiplied RGBA -> premultiplied BGRA (strictly zero outside pill)
            for (d, s) in dst
                .chunks_exact_mut(4)
                .zip(rgba_premul[..total_bytes].chunks_exact(4))
            {
                if s[3] == 0 {
                    d[0] = 0;
                    d[1] = 0;
                    d[2] = 0;
                    d[3] = 0;
                } else {
                    d[0] = s[2]; // B
                    d[1] = s[1]; // G
                    d[2] = s[0]; // R
                    d[3] = s[3]; // A
                }
            }

            let pt_dst = POINT { x: dst_x, y: dst_y };
            let size = SIZE {
                cx: self.width,
                cy: self.height,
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
                self.screen_dc,
                Some(&pt_dst),
                Some(&size),
                self.mem_dc,
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_dc.0.is_null() {
                if !self.old_obj.0.is_null() {
                    SelectObject(self.mem_dc, self.old_obj);
                }
                if !self.hbm.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(self.hbm.0));
                }
                let _ = DeleteDC(self.mem_dc);
            }
            if !self.screen_dc.0.is_null() {
                let _ = ReleaseDC(HWND::default(), self.screen_dc);
            }
        }
    }
}

/// Asks Windows to trim unused heap pages from the process working set.
/// Safe to call when collapsed & idle (throttled to <= once every 30s).
pub fn trim_working_set() {
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}
