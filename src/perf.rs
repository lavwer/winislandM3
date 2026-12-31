use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect, GWL_STYLE, WS_CAPTION,
    WS_THICKFRAME,
};

/// Adaptive FPS governor with strict desktop/shell filtering and hysteresis:
/// - Always 60 FPS (16 ms) on the normal desktop, browser, Explorer, apps.
/// - Drops to 15 FPS (66 ms) ONLY when:
///   (a) a REAL non-shell fullscreen game/video window is active for >= 2s, OR
///   (b) CPU load stays >= 85% continuously for >= 3s.
/// - Returns to 60 FPS once clear for >= 1s.
pub struct PerfGovernor {
    pub fps: u32,
    pub reason: &'static str,
    low_cond_since: Option<Instant>,
    high_cpu_since: Option<Instant>,
    clear_since: Option<Instant>,
}

impl Default for PerfGovernor {
    fn default() -> Self {
        Self {
            fps: 60,
            reason: "",
            low_cond_since: None,
            high_cpu_since: None,
            clear_since: None,
        }
    }
}

impl PerfGovernor {
    pub fn evaluate(&mut self, our_hwnd: HWND, cpu_pct: f32) -> (u32, &'static str) {
        let now = Instant::now();
        let fullscreen_game = is_real_fullscreen_game(our_hwnd);

        if cpu_pct >= 85.0 {
            if self.high_cpu_since.is_none() {
                self.high_cpu_since = Some(now);
            }
        } else {
            self.high_cpu_since = None;
        }

        let cpu_sustained_high = self
            .high_cpu_since
            .map(|t| now.duration_since(t) >= Duration::from_secs(3))
            .unwrap_or(false);

        let want_low = if fullscreen_game {
            Some("Игра/Полный экран")
        } else if cpu_sustained_high {
            Some("Высокий CPU")
        } else {
            None
        };

        if let Some(reason) = want_low {
            self.clear_since = None;
            if self.fps > 15 {
                let since = self.low_cond_since.get_or_insert(now);
                let needed = if fullscreen_game {
                    Duration::from_secs(2)
                } else {
                    // CPU already sustained >= 3s
                    Duration::from_millis(0)
                };
                if now.duration_since(*since) >= needed {
                    self.fps = 15;
                    self.reason = reason;
                }
            } else {
                self.reason = reason;
            }
        } else {
            self.low_cond_since = None;
            if self.fps <= 15 {
                let since = self.clear_since.get_or_insert(now);
                if now.duration_since(*since) >= Duration::from_secs(1) {
                    self.fps = 60;
                    self.reason = "";
                    self.clear_since = None;
                }
            } else {
                self.fps = 60;
                self.reason = "";
            }
        }

        (self.fps, self.reason)
    }

    pub fn interval_ms(&self, is_animating: bool) -> u32 {
        if !is_animating {
            // Near 0% CPU when collapsed and idle
            450
        } else if self.fps <= 15 {
            66
        } else {
            16
        }
    }
}

fn is_ignored_shell_class(class: &str) -> bool {
    matches!(
        class,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TaskSwitcherWnd"
            | "MultitaskingViewFrame"
            | "Windows.UI.Core.CoreWindow"
            | "WinIslandM3Class"
    )
}

fn is_real_fullscreen_game(our_hwnd: HWND) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == our_hwnd {
            return false;
        }

        // 1. Explicitly ignore Windows desktop, taskbar, alt-tab, and our own island
        let mut class_buf = [0u16; 128];
        let clen = GetClassNameW(fg, &mut class_buf);
        if clen > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..clen as usize]);
            if is_ignored_shell_class(&class_name) {
                return false;
            }
        }

        // 2. Check window rect covers >= 98% of its monitor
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

        let mr = mi.rcMonitor;
        let mw = (mr.right - mr.left).max(1) as f32;
        let mh = (mr.bottom - mr.top).max(1) as f32;
        let ww = (win_rect.right.min(mr.right) - win_rect.left.max(mr.left)).max(0) as f32;
        let wh = (win_rect.bottom.min(mr.bottom) - win_rect.top.max(mr.top)).max(0) as f32;
        let coverage_ok = (ww / mw) >= 0.98 && (wh / mh) >= 0.98;
        if !coverage_ok {
            return false;
        }

        // 3. Require either genuine D3D exclusive/presentation state OR a borderless window
        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE {
                return true;
            }
        }

        let style = GetWindowLongW(fg, GWL_STYLE) as u32;
        let has_caption = (style & WS_CAPTION.0) != 0;
        let has_thick = (style & WS_THICKFRAME.0) != 0;
        !has_caption && !has_thick
    }
}
