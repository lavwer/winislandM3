use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Instant;

use crate::theme::Tone;

pub const HISTORY_LEN: usize = 60;

// Fixed transparent canvas size in LOGICAL pixels (multiplied by dpi_scale).
// The HWND stays locked at this size — NEVER resized during animations (zero flicker!).
pub const CANVAS_W: f32 = 508.0;
pub const CANVAS_H: f32 = 246.0;
pub const TOP_MARGIN_LOGICAL: f32 = 6.0;

// Sleek, slimmed-down Material 3 Expressive island sizes (logical px)
pub const COLLAPSED_W: f32 = 190.0;
pub const COLLAPSED_H: f32 = 30.0;
pub const COLLAPSED_R: f32 = 15.0;

pub const TOAST_W: f32 = 240.0;
pub const TOAST_H: f32 = 32.0;
pub const TOAST_R: f32 = 16.0;

pub const EXPANDED_W: f32 = 480.0;
pub const EXPANDED_H: f32 = 224.0;
pub const EXPANDED_R: f32 = 24.0;

// Header tab geometry (logical px inside expanded island)
pub const TAB_START_X: f32 = 14.0;
pub const TAB_W: f32 = 64.0;
pub const TAB_GAP: f32 = 5.0;
pub const TAB_H: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandMode {
    Collapsed,
    ToastPower,
    ToastVolume,
    Expanded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Player,
    Controls,
    Stats,
    Shelf,
    Timer,
}

impl Tab {
    pub const ALL: [Tab; 5] = [
        Tab::Player,
        Tab::Controls,
        Tab::Stats,
        Tab::Shelf,
        Tab::Timer,
    ];

    pub fn index(self) -> usize {
        match self {
            Tab::Player => 0,
            Tab::Controls => 1,
            Tab::Stats => 2,
            Tab::Shelf => 3,
            Tab::Timer => 4,
        }
    }

    pub fn target_offset_x(self) -> f32 {
        TAB_START_X + (self.index() as f32) * (TAB_W + TAB_GAP)
    }

    pub fn label_ru(self) -> &'static str {
        match self {
            Tab::Player => "Плеер",
            Tab::Controls => "Пульт",
            Tab::Stats => "Стат",
            Tab::Shelf => "Полка",
            Tab::Timer => "Таймер",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    ExpandToggle,
    SelectTab(Tab),
    ToggleToneMenu,
    SetTone(Tone),
    SetDark(bool),
    // Player
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    // Controls
    ToggleWifi,
    ToggleBluetooth,
    ToggleMuteAll,
    SliderVolume,
    SliderBrightness,
    // Shelf / Clipboard
    OpenShelfItem(usize),
    RemoveShelfItem(usize),
    ClearShelf,
    CopyClipItem(usize),
    ClearClipboardHistory,
    // Timer
    TimerPreset(u64),
    TimerAddMinute,
    TimerStartPause,
    TimerReset,
    SwStartPause,
    SwReset,
}

#[derive(Debug, Clone)]
pub struct HitZone {
    /// Stored in LOGICAL canvas coordinates (divided by dpi_scale on hit test)
    pub rect: RectF,
    pub action: Action,
}

#[derive(Debug, Clone)]
pub struct RingHistory {
    values: [f32; HISTORY_LEN],
    head: usize,
}

impl RingHistory {
    pub const fn new() -> Self {
        Self {
            values: [0.0; HISTORY_LEN],
            head: 0,
        }
    }

    pub fn push(&mut self, v: f32) {
        self.values[self.head] = v;
        self.head = (self.head + 1) % HISTORY_LEN;
    }

    pub fn copy_ordered(&self, out: &mut [f32; HISTORY_LEN]) {
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.values[(self.head + i) % HISTORY_LEN];
        }
    }
}

#[derive(Debug, Clone)]
pub struct SystemMetrics {
    pub cpu_pct: f32,
    pub cpu_smooth: f32,
    pub gpu_pct: f32,
    pub net_rx_kbps: f32,
    pub net_tx_kbps: f32,
    pub net_peak_kbps: f32,
    pub battery_pct: u8,
    pub battery_charging: bool,
    pub has_battery: bool,
    pub cpu_hist: RingHistory,
    pub gpu_hist: RingHistory,
    pub net_hist: RingHistory,
    pub bat_hist: RingHistory,
}

impl Default for SystemMetrics {
    fn default() -> Self {
        Self {
            cpu_pct: 0.0,
            cpu_smooth: 0.0,
            gpu_pct: 0.0,
            net_rx_kbps: 0.0,
            net_tx_kbps: 0.0,
            net_peak_kbps: 512.0,
            battery_pct: 100,
            battery_charging: false,
            has_battery: false,
            cpu_hist: RingHistory::new(),
            gpu_hist: RingHistory::new(),
            net_hist: RingHistory::new(),
            bat_hist: RingHistory::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TimerState {
    pub total_secs: f32,
    pub remaining_secs: f32,
    pub running: bool,
    pub finished_flash: f32,
}

impl Default for TimerState {
    fn default() -> Self {
        Self {
            total_secs: 300.0,
            remaining_secs: 300.0,
            running: false,
            finished_flash: 0.0,
        }
    }
}

impl TimerState {
    pub fn progress(&self) -> f32 {
        if self.total_secs <= 0.001 {
            0.0
        } else {
            (1.0 - self.remaining_secs / self.total_secs).clamp(0.0, 1.0)
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct StopwatchState {
    pub elapsed_secs: f32,
    pub running: bool,
}

/// Critically damped smooth spring (zero overshoot jitter, silky M3 Expressive motion)
#[derive(Debug, Clone)]
pub struct Spring {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
}

impl Spring {
    pub const fn new(initial: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
        }
    }

    pub fn step(&mut self, dt: f32, stiffness: f32, damping: f32) -> bool {
        let force = (self.target - self.value) * stiffness;
        let accel = force - self.velocity * damping;
        self.velocity += accel * dt;
        self.value += self.velocity * dt;

        let settled =
            (self.target - self.value).abs() < 0.08 && self.velocity.abs() < 0.25;
        if settled {
            self.value = self.target;
            self.velocity = 0.0;
        }
        !settled
    }

    pub fn step_unit(&mut self, dt: f32, stiffness: f32, damping: f32) -> bool {
        let force = (self.target - self.value) * stiffness;
        let accel = force - self.velocity * damping;
        self.velocity += accel * dt;
        self.value += self.velocity * dt;

        let settled =
            (self.target - self.value).abs() < 0.004 && self.velocity.abs() < 0.01;
        if settled {
            self.value = self.target;
            self.velocity = 0.0;
        }
        !settled
    }
}

#[derive(Debug, Clone)]
pub struct ShelfItem {
    pub path: PathBuf,
    pub display_name: String,
}

pub struct AppState {
    pub mode: IslandMode,
    pub tab: Tab,
    pub tone: Tone,
    pub dark: bool,
    pub autostart: bool,
    pub tone_menu_open: bool,

    // DPI scale (dpi / 96.0)
    pub dpi_scale: f32,
    pub dirty: bool,

    // Animation springs (logical pixels)
    pub w_spring: Spring,
    pub h_spring: Spring,
    pub r_spring: Spring,
    pub content_alpha: Spring,
    pub tab_x_spring: Spring,
    pub anim_time: f32,
    pub wave_phase: f32,
    pub last_tick: Instant,

    // Current rendered pill bounds in logical canvas coordinates (for WM_NCHITTEST)
    pub current_pill_rect: RectF,

    // Toast deadlines
    pub toast_until: Option<Instant>,
    pub toast_power_connected: bool,

    // Performance governor
    pub target_fps: u32,
    pub low_fps_reason: &'static str,

    // Media player
    pub media_title: String,
    pub media_artist: String,
    pub media_playing: bool,
    pub media_progress: f32,

    // Controls
    pub wifi_on: bool,
    pub bt_on: bool,
    pub muted: bool,
    pub volume: f32,
    pub brightness: f32,
    pub dragging_slider: Option<Action>,
    pub vol_slider_rect: Option<RectF>,
    pub bri_slider_rect: Option<RectF>,

    // Telemetry
    pub metrics: SystemMetrics,

    // Shelf & Clipboard
    pub shelf: Vec<ShelfItem>,
    pub clipboard_history: VecDeque<String>,
    pub last_clipboard_seen: String,

    // Timer & Stopwatch
    pub timer: TimerState,
    pub stopwatch: StopwatchState,

    // Interactive hit-zones rebuilt on render (logical coords)
    pub hit_zones: Vec<HitZone>,
}

impl AppState {
    pub fn new(dpi_scale: f32) -> Self {
        let init_x = (CANVAS_W - COLLAPSED_W) * 0.5;
        Self {
            mode: IslandMode::Collapsed,
            tab: Tab::Player,
            tone: Tone::Red,
            dark: true,
            autostart: false,
            tone_menu_open: false,

            dpi_scale: dpi_scale.clamp(0.75, 4.0),
            dirty: true,

            w_spring: Spring::new(COLLAPSED_W),
            h_spring: Spring::new(COLLAPSED_H),
            r_spring: Spring::new(COLLAPSED_R),
            content_alpha: Spring::new(0.0),
            tab_x_spring: Spring::new(Tab::Player.target_offset_x()),
            anim_time: 0.0,
            wave_phase: 0.0,
            last_tick: Instant::now(),

            current_pill_rect: RectF::new(init_x, 2.0, COLLAPSED_W, COLLAPSED_H),

            toast_until: None,
            toast_power_connected: false,

            target_fps: 60,
            low_fps_reason: "",

            media_title: "Нет активного трека".to_string(),
            media_artist: "Spotify / YouTube / VLC".to_string(),
            media_playing: false,
            media_progress: 0.35,

            wifi_on: true,
            bt_on: false,
            muted: false,
            volume: 0.5,
            brightness: 0.75,
            dragging_slider: None,
            vol_slider_rect: None,
            bri_slider_rect: None,

            metrics: SystemMetrics::default(),

            shelf: Vec::new(),
            clipboard_history: VecDeque::with_capacity(12),
            last_clipboard_seen: String::new(),

            timer: TimerState::default(),
            stopwatch: StopwatchState::default(),

            hit_zones: Vec::new(),
        }
    }

    pub fn set_mode(&mut self, mode: IslandMode) {
        self.mode = mode;
        self.dirty = true;
        if mode != IslandMode::Expanded {
            self.tone_menu_open = false;
            self.dragging_slider = None;
        }
        let (w, h, r, ca) = match mode {
            IslandMode::Collapsed => (COLLAPSED_W, COLLAPSED_H, COLLAPSED_R, 0.0),
            IslandMode::ToastPower => (TOAST_W, TOAST_H, TOAST_R, 1.0),
            IslandMode::ToastVolume => (TOAST_W, TOAST_H, TOAST_R, 1.0),
            IslandMode::Expanded => (EXPANDED_W, EXPANDED_H, EXPANDED_R, 1.0),
        };
        self.w_spring.target = w;
        self.h_spring.target = h;
        self.r_spring.target = r;
        self.content_alpha.target = ca;
    }

    pub fn set_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.tab_x_spring.target = tab.target_offset_x();
        self.tone_menu_open = false;
        self.dirty = true;
    }

    pub fn show_power_toast(&mut self, charging: bool) {
        self.toast_power_connected = charging;
        if self.mode != IslandMode::Expanded {
            self.set_mode(IslandMode::ToastPower);
            self.toast_until = Some(Instant::now() + std::time::Duration::from_millis(3000));
        }
    }

    pub fn show_volume_toast(&mut self) {
        if self.mode == IslandMode::ToastVolume {
            // Extend deadline cleanly without resetting springs
            self.toast_until = Some(Instant::now() + std::time::Duration::from_millis(2000));
            self.dirty = true;
        } else if self.mode != IslandMode::Expanded {
            self.set_mode(IslandMode::ToastVolume);
            self.toast_until = Some(Instant::now() + std::time::Duration::from_millis(2000));
        }
    }

    pub fn is_animating(&self) -> bool {
        let springs_moving = (self.w_spring.value - self.w_spring.target).abs() > 0.1
            || (self.h_spring.value - self.h_spring.target).abs() > 0.1
            || (self.r_spring.value - self.r_spring.target).abs() > 0.1
            || (self.tab_x_spring.value - self.tab_x_spring.target).abs() > 0.2
            || (self.content_alpha.value - self.content_alpha.target).abs() > 0.01
            || self.w_spring.velocity.abs() > 0.2
            || self.h_spring.velocity.abs() > 0.2;
        springs_moving
            || self.mode != IslandMode::Collapsed
            || self.timer.running
            || self.stopwatch.running
            || self.media_playing
            || self.timer.finished_flash > 0.01
    }
}
