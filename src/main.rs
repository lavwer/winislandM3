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
mod state;
#[cfg(windows)]
mod sys_worker;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod win_util;

#[cfg(windows)]
mod app {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
    use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowLongPtrW,
        KillTimer, LoadCursorW, PostQuitMessage, RegisterClassExW, SetForegroundWindow, SetTimer,
        SetWindowLongPtrW, ShowWindow, TrackPopupMenu, TranslateMessage, GWLP_USERDATA, IDC_ARROW,
        MF_SEPARATOR, MF_STRING, MSG, SM_CXSCREEN, SW_SHOWNOACTIVATE, TPM_NONOTIFY,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, WA_INACTIVE, WM_ACTIVATE, WM_CREATE, WM_DESTROY,
        WM_DROPFILES, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP,
        WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    use crate::clipboard;
    use crate::media;
    use crate::perf::PerfGovernor;
    use crate::renderer::Renderer;
    use crate::state::{Action, AppState, IslandMode, ShelfItem};
    use crate::sys_worker::{SysWorkerHandle, WorkerCmd};
    use crate::theme::Tone;
    use crate::win_util::{open_path_with_shell, play_timer_chime, present_layered_rgba, to_wide_null};

    const TIMER_FRAME: usize = 1;
    const TOP_MARGIN: i32 = 8;

    const MENU_EXPAND_TOGGLE: usize = 1001;
    const MENU_THEME_TOGGLE: usize = 1002;
    const MENU_TONE_BASE: usize = 1010;
    const MENU_EXIT: usize = 1099;

    struct AppHost {
        hwnd: HWND,
        state: AppState,
        renderer: Renderer,
        worker: SysWorkerHandle,
        perf: PerfGovernor,
        current_interval_ms: u32,
        last_perf_check: Instant,
        last_clip_check: Instant,
        first_telemetry_seen: bool,
        prev_charging: bool,
        prev_volume: f32,
        prev_muted: bool,
        ignore_vol_toast_until: Instant,
    }

    impl AppHost {
        fn new(hwnd: HWND) -> Self {
            let mut state = AppState::new();
            state.last_tick = Instant::now();
            Self {
                hwnd,
                state,
                renderer: Renderer::new(),
                worker: SysWorkerHandle::start(),
                perf: PerfGovernor::default(),
                current_interval_ms: 16,
                last_perf_check: Instant::now() - Duration::from_secs(5),
                last_clip_check: Instant::now() - Duration::from_secs(5),
                first_telemetry_seen: false,
                prev_charging: false,
                prev_volume: 0.5,
                prev_muted: false,
                ignore_vol_toast_until: Instant::now(),
            }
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
                .clamp(0.001, 0.1);
            self.state.last_tick = now;

            // Advance springs & Expressive animation time
            self.state.anim_time += dt;
            self.state.wave_phase += dt * 4.5;
            self.state.w_spring.step(dt, 210.0, 22.0);
            self.state.h_spring.step(dt, 210.0, 22.0);
            self.state.r_spring.step(dt, 210.0, 22.0);

            // Auto-collapse expired toasts
            if let Some(until) = self.state.toast_until {
                if now >= until {
                    self.state.toast_until = None;
                    if matches!(self.state.mode, IslandMode::ToastPower | IslandMode::ToastVolume) {
                        self.state.set_mode(IslandMode::Collapsed);
                    }
                }
            }

            // Countdown timer
            if self.state.timer.running {
                self.state.timer.remaining_secs -= dt;
                if self.state.timer.remaining_secs <= 0.0 {
                    self.state.timer.remaining_secs = 0.0;
                    self.state.timer.running = false;
                    self.state.timer.finished_flash = 3.0;
                    play_timer_chime();
                    if self.state.mode == IslandMode::Collapsed {
                        self.state.set_mode(IslandMode::Expanded);
                        self.state.tab = crate::state::Tab::Timer;
                    }
                }
            } else if self.state.timer.finished_flash > 0.0 {
                self.state.timer.finished_flash = (self.state.timer.finished_flash - dt).max(0.0);
            }

            // Stopwatch
            if self.state.stopwatch.running {
                self.state.stopwatch.elapsed_secs += dt;
            }

            // Fake gentle wave progression when playing media
            if self.state.media_playing {
                self.state.media_progress = (self.state.media_progress + dt * 0.008) % 1.0;
            }

            // Drain latest telemetry snapshot from background worker
            if let Some(snap) = self.worker.drain_latest() {
                let m = &mut self.state.metrics;
                m.cpu_pct = snap.cpu_pct;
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
                m.cpu_hist.push(snap.cpu_pct);
                m.gpu_hist.push(snap.gpu_pct);
                m.net_hist.push(total_net);
                m.bat_hist.push(snap.battery_pct as f32);

                if let (Some(t), Some(a)) = (snap.media_title, snap.media_artist) {
                    self.state.media_title = t;
                    self.state.media_artist = a;
                }

                // Event detection: AC charger plugged/unplugged & external volume change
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
                    }
                    let vol_changed = (snap.volume - self.prev_volume).abs() > 0.015;
                    let mute_changed = snap.muted != self.prev_muted;
                    if (vol_changed || mute_changed) && self.state.dragging_slider.is_none() {
                        self.state.volume = snap.volume;
                        self.state.muted = snap.muted;
                        self.prev_volume = snap.volume;
                        self.prev_muted = snap.muted;
                        if now >= self.ignore_vol_toast_until {
                            self.state.show_volume_toast();
                        }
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
                        self.state.clipboard_history.push_front(txt);
                        if self.state.clipboard_history.len() > 10 {
                            self.state.clipboard_history.pop_back();
                        }
                    }
                }
            }

            // Adaptive FPS check (~1.2s): fullscreen game / high CPU -> 15 FPS
            if self.last_perf_check.elapsed() >= Duration::from_millis(1200) {
                self.last_perf_check = now;
                let (fps, reason) = self.perf.evaluate(self.hwnd, self.state.metrics.cpu_pct);
                self.state.target_fps = fps;
                self.state.low_fps_reason = reason;
            }

            self.redraw();
            self.update_timer_interval();
        }

        fn redraw(&mut self) {
            let (pixmap, cw, ch) = self.renderer.render(&mut self.state);
            let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
            let dst_x = (screen_w - cw) / 2;
            let dst_y = TOP_MARGIN;
            present_layered_rgba(self.hwnd, dst_x, dst_y, cw, ch, pixmap.data());
        }

        fn handle_left_down(&mut self, x: f32, y: f32) {
            let mut matched = None;
            // Iterate in reverse so top-most overlay (e.g., Tone menu) wins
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
                    self.state.tab = tab;
                    self.state.tone_menu_open = false;
                }
                Action::ToggleToneMenu => {
                    self.state.tone_menu_open = !self.state.tone_menu_open;
                }
                Action::SetTone(tone) => {
                    self.state.tone = tone;
                    self.state.tone_menu_open = false;
                }
                Action::SetDark(dark) => {
                    self.state.dark = dark;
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
                    self.update_slider(Action::SliderVolume, x);
                }
                Action::SliderBrightness => {
                    self.state.dragging_slider = Some(Action::SliderBrightness);
                    self.update_slider(Action::SliderBrightness, x);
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

        fn update_slider(&mut self, which: Action, x: f32) {
            let rect_opt = match which {
                Action::SliderVolume => self.state.vol_slider_rect.as_ref(),
                Action::SliderBrightness => self.state.bri_slider_rect.as_ref(),
                _ => None,
            };
            let Some(rect) = rect_opt else {
                return;
            };
            let v = ((x - rect.x) / rect.w.max(1.0)).clamp(0.0, 1.0);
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
                    self.worker.send(WorkerCmd::SetBrightness(v));
                }
                _ => {}
            }
        }

        fn handle_drop_files(&mut self, hdrop: HDROP) {
            unsafe {
                let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
                for i in 0..count {
                    let len = DragQueryFileW(hdrop, i, None);
                    if len == 0 {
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
                        if !self.state.shelf.iter().any(|x| x.path == path) {
                            self.state.shelf.push(ShelfItem {
                                path,
                                display_name: name,
                            });
                        }
                    }
                }
                DragFinish(hdrop);
            }
            self.state.set_mode(IslandMode::Expanded);
            self.state.tab = crate::state::Tab::Shelf;
            self.redraw();
            self.update_timer_interval();
        }

        fn show_context_menu(&mut self) {
            unsafe {
                let Ok(menu) = CreatePopupMenu() else {
                    return;
                };
                let expand_lbl = to_wide_null(if self.state.mode == IslandMode::Expanded {
                    "Свернуть остров"
                } else {
                    "Развернуть остров"
                });
                let theme_lbl = to_wide_null(if self.state.dark {
                    "Тема: Светлая"
                } else {
                    "Тема: Тёмная"
                });
                let _ = AppendMenuW(menu, MF_STRING, MENU_EXPAND_TOGGLE, PCWSTR(expand_lbl.as_ptr()));
                let _ = AppendMenuW(menu, MF_STRING, MENU_THEME_TOGGLE, PCWSTR(theme_lbl.as_ptr()));
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

                for (i, tone) in Tone::ALL.iter().enumerate() {
                    let prefix = if self.state.tone == *tone { "● " } else { "   " };
                    let lbl = to_wide_null(&format!("{prefix}{}", tone.name_ru()));
                    let _ = AppendMenuW(menu, MF_STRING, MENU_TONE_BASE + i, PCWSTR(lbl.as_ptr()));
                }

                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let exit_lbl = to_wide_null("Выход из WinIsland M3");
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
                    if self.state.mode == IslandMode::Expanded {
                        self.state.set_mode(IslandMode::Collapsed);
                    } else {
                        self.state.set_mode(IslandMode::Expanded);
                    }
                    self.redraw();
                    self.update_timer_interval();
                } else if id == MENU_THEME_TOGGLE {
                    self.state.dark = !self.state.dark;
                    self.redraw();
                } else if id >= MENU_TONE_BASE && id < MENU_TONE_BASE + Tone::ALL.len() {
                    self.state.tone = Tone::ALL[id - MENU_TONE_BASE];
                    self.redraw();
                } else if id == MENU_EXIT {
                    let _ = DestroyWindow(self.hwnd);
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
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppHost;

        match msg {
            WM_CREATE => {
                let mut host = Box::new(AppHost::new(hwnd));
                host.redraw();
                let _ = SetTimer(hwnd, TIMER_FRAME, 16, None);
                DragAcceptFiles(hwnd, true);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(host) as isize);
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
                    (*ptr).state.dragging_slider = None;
                }
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                if !ptr.is_null() {
                    (*ptr).show_context_menu();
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
                    host.worker.send(WorkerCmd::Shutdown);
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                }
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn run() {
        unsafe {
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

            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let hwnd_res = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(window_title.as_ptr()),
                WS_POPUP,
                (screen_w - 240) / 2,
                TOP_MARGIN,
                240,
                56,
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
