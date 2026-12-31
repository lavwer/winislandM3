use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowRect};

/// Adaptive FPS governor:
/// - Normal / interactive mode: 60 FPS (16 ms)
/// - Fullscreen game / D3D exclusive / high CPU load (>= 75%): capped at 15 FPS (66 ms)
pub struct PerfGovernor {
    pub fps: u32,
    pub reason: &'static str,
}

impl Default for PerfGovernor {
    fn default() -> Self {
        Self {
            fps: 60,
            reason: "",
        }
    }
}

impl PerfGovernor {
    pub fn evaluate(&mut self, our_hwnd: HWND, cpu_pct: f32) -> (u32, &'static str) {
        let fullscreen = is_fullscreen_app_active(our_hwnd);
        if fullscreen {
            self.fps = 15;
            self.reason = "Игра/Полный экран";
        } else if cpu_pct >= 75.0 {
            self.fps = 15;
            self.reason = "Высокий CPU";
        } else {
            self.fps = 60;
            self.reason = "";
        }
        (self.fps, self.reason)
    }

    pub fn interval_ms(&self, is_animating: bool) -> u32 {
        if !is_animating {
            // Near 0% CPU when collapsed and nothing is changing
            450
        } else if self.fps <= 15 {
            66
        } else {
            16
        }
    }
}

fn is_fullscreen_app_active(our_hwnd: HWND) -> bool {
    unsafe {
        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN
                || state == QUNS_PRESENTATION_MODE
                || state == QUNS_BUSY
            {
                return true;
            }
        }

        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == our_hwnd {
            return false;
        }

        let mut win_rect = RECT::default();
        if GetWindowRect(fg, &mut win_rect).is_err() {
            return false;
        }

        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return false;
        }

        let r = mi.rcMonitor;
        win_rect.left <= r.left
            && win_rect.top <= r.top
            && win_rect.right >= r.right
            && win_rect.bottom >= r.bottom
    }
}
