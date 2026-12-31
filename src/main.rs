#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod media;
#[cfg(windows)]
mod perf;
#[cfg(windows)]
mod renderer;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod state;
#[cfg(windows)]
mod sys_worker;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod win_util;

#[cfg(windows)]
mod app {
    use std::io::Write;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateBitmap, DeleteObject, HBITMAP, HGDIOBJ,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
    use windows::Win32::UI::Shell::{
        DragAcceptFiles, DragFinish, DragQueryFileW, Shell_NotifyIconW, HDROP, NIF_ICON,
        NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
        DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
        GetWindowLongPtrW, KillTimer, LoadCursorW, LoadIconW, PostQuitMessage, RegisterClassExW,
        RegisterWindowMessageW, SetForegroundWindow, SetProcessDPIAware, SetTimer,
        SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage,
        GWLP_USERDATA, HICON, HTCLIENT, HTTRANSPARENT, ICONINFO, CreateIconIndirect, HWND_TOPMOST, IDC_ARROW, IDI_APPLICATION,
        MF_SEPARATOR, MF_STRING, MSG, SM_CXSCREEN, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
        TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WA_INACTIVE, WM_ACTIVATE, WM_APP,
        WM_CREATE, WM_DESTROY, WM_DPICHANGED, WM_DROPFILES, WM_KEYDOWN, WM_LBUTTONDOWN,
        WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW,
        WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    use crate::clipboard;
    use crate::media;
    use crate::perf::PerfGovernor;
    use crate::renderer::Renderer;
    use crate::settings::{self, Settings};
    use crate::state::{
        Action, AppState, IslandMode, ShelfItem, Tab, CANVAS_H, CANVAS_W, TOP_MARGIN_LOGICAL,
    };
    use crate::sys_worker::{SysWorkerHandle, WorkerCmd};
    use crate::theme::Tone;
    use crate::win_util::{
        open_path_with_shell, play_timer_chime, to_wide_null, trim_working_set, LayeredSurface,
    };

    const TIMER_FRAME: usize = 1;
    const WM_TRAYICON: u32 = WM_APP + 42;
    const TRAY_ICON_ID: u32 = 1;

    const MENU_EXPAND_TOGGLE: usize = 1001;
    const MENU_SHOW_HIDE: usize = 1002;
    const MENU_THEME_TOGGLE: usize = 1003;
    const MENU_AUTOSTART: usize = 1004;
    const MENU_RESET_POS: usize = 1005;
    const MENU_TONE_BASE: usize = 1010;
    const MENU_EXIT: usize = 1099;

    static mut TASKBAR_CREATED_MSG: u32 = 0;

    fn install_panic_hook() {
        std::panic::set_hook(Box::new(|info| {
            let temp = std::env::var("TEMP").unwrap_or_else(|_| ".".to_string());
            let path = PathBuf::from(temp).join("winisland_crash.log");
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = writeln!(f, "[WinIsland M3 crash] {info}");
            }
        }));
    }

    fn init_dpi_awareness() {
        unsafe {
            if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_err() {
                let _ = SetProcessDPIAware();
            }
        }
    }

    fn query_dpi_scale(hwnd: HWND) -> f32 {
        unsafe {
            let dpi = if !hwnd.0.is_null() {
                let w = GetDpiForWindow(hwnd);
                if w > 0 { w } else { GetDpiForSystem() }
            } else {
                GetDpiForSystem()
            };
            let d = if dpi == 0 { 96 } else { dpi };
            (d as f32 / 96.0).clamp(0.75, 4.0)
        }
    }

    fn canvas_metrics_px(scale: f32) -> (i32, i32, i32, i32) {
        let cw = (CANVAS_W * scale).round() as i32;
        let ch = (CANVAS_H * scale).round() as i32;
        let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let dst_x = (screen_w - cw) / 2;
        let dst_y = (TOP_MARGIN_LOGICAL * scale).round() as i32;
        (dst_x, dst_y, cw, ch)
    }

    /// Creates a crisp 16x16 Material 3 Expressive crimson pill icon for the Windows tray.
    fn create_tray_icon() -> Option<HICON> {
        unsafe {
            let w: i32 = 16;
            let h: i32 = 16;
            let mut bgra = vec![0u8; (w * h * 4) as usize];
            for y in 0..h {
                for x in 0..w {
                    let fx = (x as f32 + 0.5) - 8.0;
                    let fy = (y as f32 + 0.5) - 8.0;
                    // Scalloped mini badge in Red tone (#E84556) with soft white center dot
                    let theta = fy.atan2(fx);
                    let r = fx.hypot(fy);
                    let outer = 6.2 + 0.75 * (8.0 * theta).cos();
                    let idx = ((y * w + x) * 4) as usize;
                    if r <= 2.1 {
                        bgra[idx] = 0xEE;
                        bgra[idx + 1] = 0xEC;
                        bgra[idx + 2] = 0xFF;
                        bgra[idx + 3] = 0xFF;
                    } else if r <= outer {
                        bgra[idx] = 0x56; // B
                        bgra[idx + 1] = 0x45; // G
                        bgra[idx + 2] = 0xE8; // R
                        bgra[idx + 3] = 0xFF; // A
                    }
                }
            }
            let hcolor: HBITMAP = CreateBitmap(w, h, 1, 32, Some(bgra.as_ptr() as *const _));
            if hcolor.0.is_null() {
                return None;
            }
            let mask = vec![0u8; ((w * h) / 8) as usize];
            let hmask: HBITMAP = CreateBitmap(w, h, 1, 1, Some(mask.as_ptr() as *const _));
            let info = ICONINFO {
                fIcon: true.into(),
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: hmask,
                hbmColor: hcolor,
            };
            let icon = CreateIconIndirect(&info).ok();
            let _ = DeleteObject(HGDIOBJ(hcolor.0));
            if !hmask.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(hmask.0));
            }
            icon
        }
    }

    struct AppHost {
        hwnd: HWND,
        state: AppState,
        settings: Settings,
        renderer: Renderer,
        surface: Option<LayeredSurface>,
        worker: SysWorkerHandle,
        perf: PerfGovernor,
        tray_icon: Option<HICON>,
        owns_tray_icon: bool,
        island_visible: bool,
        dst_x: i32,
        dst_y: i32,
        canvas_w_px: i32,
        canvas_h_px: i32,
        current_interval_ms: u32,
        last_perf_check: Instant,
        last_clip_check: Instant,
        last_trim: Instant,
        first_telemetry_seen: bool,
        prev_charging: bool,
        prev_volume: f32,
        prev_muted: bool,
        ignore_vol_toast_until: Instant,
    }

    impl AppHost {
        fn new(hwnd: HWND) -> Self {
            let scale = query_dpi_scale(hwnd);
            let (dst_x, dst_y, cw, ch) = canvas_metrics_px(scale);
            let surface = LayeredSurface::new(cw, ch);
            let settings = Settings::load();
            let mut state = AppState::new(scale);
            state.tone = settings.tone_enum();
            state.dark = settings.dark_mode;
            state.autostart = settings.autostart;
            state.last_tick = Instant::now();

            let (tray_icon, owns_tray_icon) = match create_tray_icon() {
                Some(h) => (Some(h), true),
                None => {
                    let fallback = unsafe { LoadIconW(None, IDI_APPLICATION).ok() };
                    (fallback, false)
                }
            };

            let mut host = Self {
                hwnd,
                state,
                settings,
                renderer: Renderer::new(),
                surface,
                worker: SysWorkerHandle::start(),
                perf: PerfGovernor::default(),
                tray_icon,
                owns_tray_icon,
                island_visible: true,
                dst_x,
                dst_y,
                canvas_w_px: cw,
                canvas_h_px: ch,
                current_interval_ms: 16,
                last_perf_check: Instant::now() - Duration::from_secs(5),
                last_clip_check: Instant::now() - Duration::from_secs(5),
                last_trim: Instant::now(),
                first_telemetry_seen: false,
                prev_charging: false,
                prev_volume: 0.5,
                prev_muted: false,
                ignore_vol_toast_until: Instant::now(),
            };
            host.add_tray_icon();
            host
        }

        fn make_nid(&self) -> NOTIFYICONDATAW {
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ICON_ID,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: WM_TRAYICON,
                hIcon: self.tray_icon.unwrap_or_default(),
                ..Default::default()
            };
            let tip = to_wide_null("WinIsland M3");
            let max_len = nid.szTip.len().saturating_sub(1);
            let n = tip.len().min(max_len);
            nid.szTip[..n].copy_from_slice(&tip[..n]);
            nid
        }

        fn add_tray_icon(&self) {
            let nid = self.make_nid();
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            }
        }

        fn remove_tray_icon(&self) {
            let nid = self.make_nid();
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        }

        fn apply_dpi(&mut self, scale: f32) {
            let s = scale.clamp(0.75, 4.0);
            if (self.state.dpi_scale - s).abs() < 0.01 {
                return;
            }
            self.state.dpi_scale = s;
            let (dst_x, dst_y, cw, ch) = canvas_metrics_px(s);
            self.dst_x = dst_x;
            self.dst_y = dst_y;
            self.canvas_w_px = cw;
            self.canvas_h_px = ch;
            if let Some(surf) = self.surface.as_mut() {
                surf.ensure_size(cw, ch);
            } else {
                self.surface = LayeredSurface::new(cw, ch);
            }
            self.state.dirty = true;
            self.redraw();
        }

        fn update_timer_interval(&mut self) {
            let desired = self.perf.interval_ms(self.state.is_animating());
            if desired != self.current_interval_ms {
                self.current_interval_ms = desired;
                unsafe {
                    let _ = SetTimer(self.hwnd, TIMER_FRAME, desired, None);
                }
            }
        }

        fn tick(&mut self) {
            let now = Instant::now();
            let dt = now
                .duration_since(self.state.last_tick)
                .as_secs_f32()
                .clamp(0.001, 0.05);
            self.state.last_tick = now;

            let mut need_redraw = self.state.dirty;

            // Advance smooth critically damped springs
            let mw = self.state.w_spring.step(dt, 460.0, 43.0);
            let mh = self.state.h_spring.step(dt, 460.0, 43.0);
            let mr = self.state.r_spring.step(dt, 460.0, 43.0);
            let ma = self.state.content_alpha.step_unit(dt, 520.0, 46.0);
            let mt = self.state.tab_x_spring.step(dt, 520.0, 46.0);
            if mw || mh || mr || ma || mt {
                need_redraw = true;
            }

            if self.state.is_animating() {
                self.state.anim_time += dt;
                self.state.wave_phase += dt * 4.5;
                if self.state.mode != IslandMode::Collapsed || self.state.media_playing {
                    need_redraw = true;
                }
            }

            // Auto-collapse expired toasts
            if let Some(until) = self.state.toast_until {
                if now >= until {
                    self.state.toast_until = None;
                    if matches!(self.state.mode, IslandMode::ToastPower | IslandMode::ToastVolume) {
                        self.state.set_mode(IslandMode::Collapsed);
                        need_redraw = true;
                    }
                }
            }

            // Countdown timer
            if self.state.timer.running {
                self.state.timer.remaining_secs -= dt;
                need_redraw = true;
                if self.state.timer.remaining_secs <= 0.0 {
                    self.state.timer.remaining_secs = 0.0;
                    self.state.timer.running = false;
                    self.state.timer.finished_flash = 3.0;
                    play_timer_chime();
                    if self.state.mode == IslandMode::Collapsed {
                        self.state.set_mode(IslandMode::Expanded);
                        self.state.set_tab(Tab::Timer);
                        self.ensure_visible();
                    }
                }
            } else if self.state.timer.finished_flash > 0.0 {
                self.state.timer.finished_flash = (self.state.timer.finished_flash - dt).max(0.0);
                need_redraw = true;
            }

            // Stopwatch
            if self.state.stopwatch.running {
                self.state.stopwatch.elapsed_secs += dt;
                need_redraw = true;
            }

            // Gentle media wave progression
            if self.state.media_playing {
                self.state.media_progress = (self.state.media_progress + dt * 0.008) % 1.0;
            }

            // Drain latest telemetry from background worker
            if let Some(snap) = self.worker.drain_latest() {
                let prev_cpu = self.state.metrics.cpu_pct;
                let m = &mut self.state.metrics;
                m.cpu_smooth = if !self.first_telemetry_seen {
                    snap.cpu_pct
                } else {
                    m.cpu_smooth * 0.65 + snap.cpu_pct * 0.35
                };
                m.cpu_pct = m.cpu_smooth.round();
                m.gpu_pct = snap.gpu_pct;
                m.net_rx_kbps = snap.net_rx_kbps;
                m.net_tx_kbps = snap.net_tx_kbps;
                let total_net = snap.net_rx_kbps + snap.net_tx_kbps;
                if total_net > m.net_peak_kbps {
                    m.net_peak_kbps = total_net * 1.15;
                }
                m.battery_pct = snap.battery_pct;
                m.battery_charging = snap.battery_charging;
                m.has_battery = snap.has_battery;
                m.cpu_hist.push(m.cpu_pct);
                m.gpu_hist.push(snap.gpu_pct);
                m.net_hist.push(total_net);
                m.bat_hist.push(snap.battery_pct as f32);

                if (prev_cpu - snap.cpu_pct).abs() >= 1.0 || self.state.mode == IslandMode::Expanded {
                    need_redraw = true;
                }

                if let (Some(t), Some(a)) = (snap.media_title, snap.media_artist) {
                    if t != self.state.media_title {
                        need_redraw = true;
                    }
                    self.state.media_title = t.chars().take(80).collect();
                    self.state.media_artist = a.chars().take(80).collect();
                }

                if !self.first_telemetry_seen {
                    self.first_telemetry_seen = true;
                    self.prev_charging = snap.battery_charging;
                    self.prev_volume = snap.volume;
                    self.prev_muted = snap.muted;
                    self.state.volume = snap.volume;
                    self.state.muted = snap.muted;
                } else {
                    if snap.battery_charging != self.prev_charging {
                        self.prev_charging = snap.battery_charging;
                        self.state.show_power_toast(snap.battery_charging);
                        self.ensure_visible();
                        need_redraw = true;
                    }
                    let vol_changed = (snap.volume - self.prev_volume).abs() >= 0.01;
                    let mute_changed = snap.muted != self.prev_muted;
                    if (vol_changed || mute_changed) && self.state.dragging_slider.is_none() {
                        self.state.volume = snap.volume;
                        self.state.muted = snap.muted;
                        self.prev_volume = snap.volume;
                        self.prev_muted = snap.muted;
                        if now >= self.ignore_vol_toast_until {
                            self.state.show_volume_toast();
                            self.ensure_visible();
                        }
                        need_redraw = true;
                    }
                }
            }

            // Clipboard history check (~1s)
            if self.last_clip_check.elapsed() >= Duration::from_millis(1000) {
                self.last_clip_check = now;
                if let Some(txt) = clipboard::read_text() {
                    if txt != self.state.last_clipboard_seen {
                        self.state.last_clipboard_seen = txt.clone();
                        self.state.clipboard_history.retain(|x| x != &txt);
                        let clipped: String = txt.chars().take(256).collect();
                        self.state.clipboard_history.push_front(clipped);
                        if self.state.clipboard_history.len() > 12 {
                            self.state.clipboard_history.pop_back();
                        }
                        if self.state.mode == IslandMode::Expanded && self.state.tab == Tab::Shelf {
                            need_redraw = true;
                        }
                    }
                }
            }

            // Adaptive FPS governor (~1.2s): fullscreen game / CPU >= 75% -> 15 FPS
            if self.last_perf_check.elapsed() >= Duration::from_millis(1200) {
                self.last_perf_check = now;
                let (fps, reason) = self.perf.evaluate(self.hwnd, self.state.metrics.cpu_pct);
                if fps != self.state.target_fps || reason != self.state.low_fps_reason {
                    self.state.target_fps = fps;
                    self.state.low_fps_reason = reason;
                    need_redraw = true;
                }
            }

            self.worker.set_stats_visible(
                self.island_visible
                    && self.state.mode == IslandMode::Expanded
                    && self.state.tab == Tab::Stats,
            );
            // Only invoke UpdateLayeredWindow when something actually changed!
            if need_redraw && self.island_visible {
                self.redraw();
            }
            // Periodically trim unused heap pages when collapsed & idle
            if !self.state.is_animating()
                && self.state.mode == IslandMode::Collapsed
                && self.last_trim.elapsed() >= Duration::from_secs(30)
            {
                self.last_trim = now;
                trim_working_set();
            }
            self.update_timer_interval();
        }

        fn redraw(&mut self) {
            if self.canvas_w_px <= 0 || self.canvas_h_px <= 0 {
                return;
            }
            self.state.dirty = false;
            if let Some(data) = self
                .renderer
                .render(&mut self.state, self.canvas_w_px as u32, self.canvas_h_px as u32)
            {
                if let Some(surf) = self.surface.as_mut() {
                    surf.present(self.hwnd, self.dst_x, self.dst_y, data);
                }
            }
        }

        fn ensure_visible(&mut self) {
            self.island_visible = true;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    self.dst_x,
                    self.dst_y,
                    self.canvas_w_px,
                    self.canvas_h_px,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            self.state.dirty = true;
        }

        fn toggle_visible(&mut self) {
            if self.island_visible {
                self.island_visible = false;
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
            } else {
                self.ensure_visible();
                self.redraw();
            }
        }

        fn handle_left_down(&mut self, px_x: f32, px_y: f32) {
            let s = self.state.dpi_scale.max(0.5);
            let x = px_x / s;
            let y = px_y / s;

            let mut matched = None;
            for hz in self.state.hit_zones.iter().rev() {
                if hz.rect.contains(x, y) {
                    matched = Some(hz.action);
                    break;
                }
            }

            let Some(action) = matched else {
                if self.state.tone_menu_open {
                    self.state.tone_menu_open = false;
                    self.redraw();
                }
                return;
            };

            match action {
                Action::ExpandToggle => {
                    if self.state.mode == IslandMode::Expanded {
                        self.state.set_mode(IslandMode::Collapsed);
                    } else {
                        self.state.toast_until = None;
                        self.state.set_mode(IslandMode::Expanded);
                    }
                }
                Action::SelectTab(tab) => {
                    self.state.set_tab(tab);
                }
                Action::ToggleToneMenu => {
                    self.state.tone_menu_open = !self.state.tone_menu_open;
                }
                Action::SetTone(tone) => {
                    self.state.tone = tone;
                    self.state.tone_menu_open = false;
                    self.settings.set_tone(tone);
                    self.settings.save();
                }
                Action::SetDark(dark) => {
                    self.state.dark = dark;
                    self.settings.dark_mode = dark;
                    self.settings.save();
                }
                Action::MediaPrev => {
                    media::prev_track();
                    self.state.media_playing = true;
                }
                Action::MediaPlayPause => {
                    media::play_pause();
                    self.state.media_playing = !self.state.media_playing;
                }
                Action::MediaNext => {
                    media::next_track();
                    self.state.media_playing = true;
                }
                Action::ToggleWifi => {
                    self.state.wifi_on = !self.state.wifi_on;
                    self.worker.send(WorkerCmd::ToggleWifi(self.state.wifi_on));
                }
                Action::ToggleBluetooth => {
                    self.state.bt_on = !self.state.bt_on;
                    self.worker.send(WorkerCmd::ToggleBluetooth(self.state.bt_on));
                }
                Action::ToggleMuteAll => {
                    self.state.muted = !self.state.muted;
                    self.prev_muted = self.state.muted;
                    self.ignore_vol_toast_until = Instant::now() + Duration::from_millis(600);
                    self.worker.send(WorkerCmd::SetMute(self.state.muted));
                }
                Action::SliderVolume => {
                    self.state.dragging_slider = Some(Action::SliderVolume);
                    self.update_slider(Action::SliderVolume, px_x);
                }
                Action::SliderBrightness => {
                    self.state.dragging_slider = Some(Action::SliderBrightness);
                    self.update_slider(Action::SliderBrightness, px_x);
                }
                Action::OpenShelfItem(idx) => {
                    if let Some(item) = self.state.shelf.get(idx) {
                        open_path_with_shell(&item.path.to_string_lossy());
                    }
                }
                Action::RemoveShelfItem(idx) => {
                    if idx < self.state.shelf.len() {
                        self.state.shelf.remove(idx);
                    }
                }
                Action::ClearShelf => {
                    self.state.shelf.clear();
                }
                Action::CopyClipItem(idx) => {
                    if let Some(text) = self.state.clipboard_history.get(idx).cloned() {
                        clipboard::write_text(&text);
                        self.state.last_clipboard_seen = text;
                    }
                }
                Action::ClearClipboardHistory => {
                    self.state.clipboard_history.clear();
                }
                Action::TimerPreset(secs) => {
                    self.state.timer.total_secs = secs as f32;
                    self.state.timer.remaining_secs = secs as f32;
                    self.state.timer.running = false;
                    self.state.timer.finished_flash = 0.0;
                }
                Action::TimerAddMinute => {
                    self.state.timer.total_secs += 60.0;
                    self.state.timer.remaining_secs += 60.0;
                }
                Action::TimerStartPause => {
                    if self.state.timer.remaining_secs <= 0.0 {
                        self.state.timer.remaining_secs = self.state.timer.total_secs.max(60.0);
                    }
                    self.state.timer.running = !self.state.timer.running;
                    self.state.timer.finished_flash = 0.0;
                }
                Action::TimerReset => {
                    self.state.timer.running = false;
                    self.state.timer.remaining_secs = self.state.timer.total_secs;
                    self.state.timer.finished_flash = 0.0;
                }
                Action::SwStartPause => {
                    self.state.stopwatch.running = !self.state.stopwatch.running;
                }
                Action::SwReset => {
                    self.state.stopwatch.running = false;
                    self.state.stopwatch.elapsed_secs = 0.0;
                }
            }

            self.redraw();
            self.update_timer_interval();
        }

        fn update_slider(&mut self, which: Action, px_x: f32) {
            let s = self.state.dpi_scale.max(0.5);
            let x = px_x / s;
            let rect_opt = match which {
                Action::SliderVolume => self.state.vol_slider_rect.as_ref(),
                Action::SliderBrightness => self.state.bri_slider_rect.as_ref(),
                _ => None,
            };
            let Some(rect) = rect_opt else {
                return;
            };
            if rect.w <= 1.0 {
                return;
            }
            let v = ((x - rect.x) / rect.w).clamp(0.0, 1.0);
            match which {
                Action::SliderVolume => {
                    self.state.volume = v;
                    self.state.muted = false;
                    self.prev_volume = v;
                    self.prev_muted = false;
                    self.ignore_vol_toast_until = Instant::now() + Duration::from_millis(600);
                    self.worker.send(WorkerCmd::SetVolume(v));
                    self.worker.send(WorkerCmd::SetMute(false));
                }
                Action::SliderBrightness => {
                    self.state.brightness = v;
                    self.worker.set_brightness(v);
                }
                _ => {}
            }
        }

        fn handle_drop_files(&mut self, hdrop: HDROP) {
            unsafe {
                let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
                for i in 0..count.min(64) {
                    let len = DragQueryFileW(hdrop, i, None);
                    if len == 0 || len > 1024 {
                        continue;
                    }
                    let mut buf = vec![0u16; (len as usize) + 1];
                    let read = DragQueryFileW(hdrop, i, Some(&mut buf));
                    if read > 0 {
                        let s = String::from_utf16_lossy(&buf[..read as usize]);
                        let path = PathBuf::from(&s);
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| s.clone());
                        if self.state.shelf.len() < 20 && !self.state.shelf.iter().any(|x| x.path == path) {
                            self.state.shelf.push(ShelfItem {
                                path,
                                display_name: name,
                            });
                        }
                    }
                }
                DragFinish(hdrop);
            }
            self.ensure_visible();
            self.state.set_mode(IslandMode::Expanded);
            self.state.set_tab(Tab::Shelf);
            self.redraw();
            self.update_timer_interval();
        }

        fn show_context_menu(&mut self, is_tray: bool) {
            unsafe {
                let Ok(menu) = CreatePopupMenu() else {
                    return;
                };
                let expand_lbl = to_wide_null(if self.state.mode == IslandMode::Expanded {
                    "Свернуть остров"
                } else {
                    "Раскрыть остров"
                });
                let vis_lbl = to_wide_null(if self.island_visible {
                    "Скрыть остров"
                } else {
                    "Показать остров"
                });
                let _ = AppendMenuW(menu, MF_STRING, MENU_EXPAND_TOGGLE, PCWSTR(expand_lbl.as_ptr()));
                let _ = AppendMenuW(menu, MF_STRING, MENU_SHOW_HIDE, PCWSTR(vis_lbl.as_ptr()));

                if !is_tray {
                    let theme_lbl = to_wide_null(if self.state.dark {
                        "Тема: Светлая"
                    } else {
                        "Тема: Тёмная"
                    });
                    let _ = AppendMenuW(menu, MF_STRING, MENU_THEME_TOGGLE, PCWSTR(theme_lbl.as_ptr()));
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

                    for (i, tone) in Tone::ALL.iter().enumerate() {
                        let prefix = if self.state.tone == *tone { "● " } else { "   " };
                        let lbl = to_wide_null(&format!("{prefix}{}", tone.name_ru()));
                        let _ = AppendMenuW(menu, MF_STRING, MENU_TONE_BASE + i, PCWSTR(lbl.as_ptr()));
                    }
                }

                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let auto_lbl = to_wide_null(if self.settings.autostart {
                    "✓ Автозапуск с Windows"
                } else {
                    "   Автозапуск с Windows"
                });
                let _ = AppendMenuW(menu, MF_STRING, MENU_AUTOSTART, PCWSTR(auto_lbl.as_ptr()));
                let reset_lbl = to_wide_null("Сбросить позицию");
                let _ = AppendMenuW(menu, MF_STRING, MENU_RESET_POS, PCWSTR(reset_lbl.as_ptr()));
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let exit_lbl = to_wide_null("Выход");
                let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, PCWSTR(exit_lbl.as_ptr()));

                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let _ = SetForegroundWindow(self.hwnd);
                let cmd = TrackPopupMenu(
                    menu,
                    TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                    pt.x,
                    pt.y,
                    0,
                    self.hwnd,
                    None,
                );
                let _ = DestroyMenu(menu);

                let id = cmd.0 as usize;
                if id == MENU_EXPAND_TOGGLE {
                    self.ensure_visible();
                    if self.state.mode == IslandMode::Expanded {
                        self.state.set_mode(IslandMode::Collapsed);
                    } else {
                        self.state.set_mode(IslandMode::Expanded);
                    }
                    self.redraw();
                    self.update_timer_interval();
                } else if id == MENU_SHOW_HIDE {
                    self.toggle_visible();
                } else if id == MENU_THEME_TOGGLE {
                    self.state.dark = !self.state.dark;
                    self.settings.dark_mode = self.state.dark;
                    self.settings.save();
                    self.redraw();
                } else if id == MENU_AUTOSTART {
                    self.settings.autostart = !self.settings.autostart;
                    self.state.autostart = self.settings.autostart;
                    self.settings.save();
                    settings::apply_autostart(self.settings.autostart);
                } else if id == MENU_RESET_POS {
                    let (dx, dy, cw, ch) = canvas_metrics_px(self.state.dpi_scale);
                    self.dst_x = dx;
                    self.dst_y = dy;
                    self.canvas_w_px = cw;
                    self.canvas_h_px = ch;
                    self.ensure_visible();
                    self.redraw();
                } else if id >= MENU_TONE_BASE && id < MENU_TONE_BASE + Tone::ALL.len() {
                    let t = Tone::ALL[id - MENU_TONE_BASE];
                    self.state.tone = t;
                    self.settings.set_tone(t);
                    self.settings.save();
                    self.redraw();
                } else if id == MENU_EXIT {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
        }
    }

    impl Drop for AppHost {
        fn drop(&mut self) {
            self.remove_tray_icon();
            if self.owns_tray_icon {
                if let Some(icon) = self.tray_icon.take() {
                    unsafe {
                        let _ = DestroyIcon(icon);
                    }
                }
            }
        }
    }

    fn loword_i16(v: isize) -> f32 {
        (v as u16 as i16) as f32
    }

    fn hiword_i16(v: isize) -> f32 {
        (((v >> 16) as u16) as i16) as f32
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let res = catch_unwind(AssertUnwindSafe(|| {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppHost;

            if TASKBAR_CREATED_MSG != 0 && msg == TASKBAR_CREATED_MSG {
                if !ptr.is_null() {
                    (*ptr).add_tray_icon();
                }
                return LRESULT(0);
            }

            match msg {
                WM_CREATE => {
                    let mut host = Box::new(AppHost::new(hwnd));
                    host.redraw();
                    let _ = SetTimer(hwnd, TIMER_FRAME, 16, None);
                    DragAcceptFiles(hwnd, true);
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(host) as isize);
                    LRESULT(0)
                }
                WM_NCHITTEST => {
                    if !ptr.is_null() {
                        let s = (*ptr).state.dpi_scale.max(0.5);
                        let sx = loword_i16(lparam.0);
                        let sy = hiword_i16(lparam.0);
                        let lx = (sx - (*ptr).dst_x as f32) / s;
                        let ly = (sy - (*ptr).dst_y as f32) / s;
                        if (*ptr).state.current_pill_rect.contains(lx, ly) {
                            return LRESULT(HTCLIENT as isize);
                        }
                        return LRESULT(HTTRANSPARENT as isize);
                    }
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
                WM_DPICHANGED => {
                    if !ptr.is_null() {
                        let new_dpi = (wparam.0 & 0xFFFF) as u32;
                        if new_dpi > 0 {
                            (*ptr).apply_dpi(new_dpi as f32 / 96.0);
                        }
                    }
                    LRESULT(0)
                }
                WM_TRAYICON => {
                    if !ptr.is_null() {
                        let event = (lparam.0 & 0xFFFF) as u32;
                        if event == WM_LBUTTONUP {
                            let (dx, dy, cw, ch) = canvas_metrics_px((*ptr).state.dpi_scale);
                            (*ptr).dst_x = dx;
                            (*ptr).dst_y = dy;
                            (*ptr).canvas_w_px = cw;
                            (*ptr).canvas_h_px = ch;
                            (*ptr).ensure_visible();
                            if (*ptr).state.mode == IslandMode::Expanded {
                                (*ptr).state.set_mode(IslandMode::Collapsed);
                            } else {
                                (*ptr).state.set_mode(IslandMode::Expanded);
                            }
                            (*ptr).redraw();
                            (*ptr).update_timer_interval();
                        } else if event == WM_RBUTTONUP {
                            (*ptr).show_context_menu(true);
                        }
                    }
                    LRESULT(0)
                }
                WM_TIMER => {
                    if !ptr.is_null() && wparam.0 == TIMER_FRAME {
                        (*ptr).tick();
                    }
                    LRESULT(0)
                }
                WM_LBUTTONDOWN => {
                    if !ptr.is_null() {
                        (*ptr).handle_left_down(loword_i16(lparam.0), hiword_i16(lparam.0));
                    }
                    LRESULT(0)
                }
                WM_MOUSEMOVE => {
                    if !ptr.is_null() {
                        if let Some(slider) = (*ptr).state.dragging_slider {
                            (*ptr).update_slider(slider, loword_i16(lparam.0));
                            (*ptr).redraw();
                        }
                    }
                    LRESULT(0)
                }
                WM_LBUTTONUP => {
                    if !ptr.is_null() {
                        if let Some(slider) = (*ptr).state.dragging_slider.take() {
                            match slider {
                                Action::SliderBrightness => {
                                    (*ptr).worker.set_brightness((*ptr).state.brightness);
                                }
                                Action::SliderVolume => {
                                    (*ptr).ignore_vol_toast_until =
                                        Instant::now() + Duration::from_millis(500);
                                    (*ptr).worker.send(WorkerCmd::SetVolume((*ptr).state.volume));
                                }
                                _ => {}
                            }
                        }
                    }
                    LRESULT(0)
                }
                WM_RBUTTONUP => {
                    if !ptr.is_null() {
                        (*ptr).show_context_menu(false);
                    }
                    LRESULT(0)
                }
                WM_DROPFILES => {
                    if !ptr.is_null() {
                        (*ptr).handle_drop_files(HDROP(wparam.0 as *mut std::ffi::c_void));
                    }
                    LRESULT(0)
                }
                WM_KEYDOWN => {
                    if !ptr.is_null() && wparam.0 as u16 == VK_ESCAPE.0 {
                        (*ptr).state.set_mode(IslandMode::Collapsed);
                        (*ptr).redraw();
                        (*ptr).update_timer_interval();
                    }
                    LRESULT(0)
                }
                WM_ACTIVATE => {
                    if !ptr.is_null()
                        && (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE
                        && (*ptr).state.mode == IslandMode::Expanded
                        && !(*ptr).state.tone_menu_open
                        && (*ptr).state.tab != Tab::Shelf
                    {
                        (*ptr).state.set_mode(IslandMode::Collapsed);
                        (*ptr).redraw();
                        (*ptr).update_timer_interval();
                    }
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
                WM_DESTROY => {
                    let _ = KillTimer(hwnd, TIMER_FRAME);
                    if !ptr.is_null() {
                        let host = Box::from_raw(ptr);
                        host.worker.stop_brightness();
                        host.worker.send(WorkerCmd::Shutdown);
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        drop(host);
                    }
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }));

        match res {
            Ok(lr) => lr,
            Err(_) => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn run() {
        install_panic_hook();
        init_dpi_awareness();

        unsafe {
            let tb_name = to_wide_null("TaskbarCreated");
            TASKBAR_CREATED_MSG = RegisterWindowMessageW(PCWSTR(tb_name.as_ptr()));

            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = to_wide_null("WinIslandM3Class");
            let window_title = to_wide_null("WinIsland M3");

            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);

            let init_scale = query_dpi_scale(HWND::default());
            let (dst_x, dst_y, cw, ch) = canvas_metrics_px(init_scale);

            let hwnd_res = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(window_title.as_ptr()),
                WS_POPUP,
                dst_x,
                dst_y,
                cw,
                ch,
                None,
                None,
                hinst,
                None,
            );
            let Ok(hwnd) = hwnd_res else {
                return;
            };
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

fn main() {
    #[cfg(windows)]
    app::run();

    #[cfg(not(windows))]
    eprintln!("WinIsland M3 предназначен для Windows 10 x64. Соберите проект через GitHub Actions (.github/workflows/build-win.yml).");
}
