use std::os::windows::process::CommandExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::NetworkManagement::IpHelper::{GetIfTable, MIB_IFTABLE};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Threading::GetSystemTimes;

use crate::media;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub enum WorkerCmd {
    SetVolume(f32),
    SetMute(bool),
    ToggleWifi(bool),
    ToggleBluetooth(bool),
    Shutdown,
}

#[derive(Debug, Clone)]
pub struct TelemetrySnapshot {
    pub cpu_pct: f32,
    pub gpu_pct: f32,
    pub net_rx_kbps: f32,
    pub net_tx_kbps: f32,
    pub battery_pct: u8,
    pub battery_charging: bool,
    pub has_battery: bool,
    pub volume: f32,
    pub muted: bool,
    pub media_title: Option<String>,
    pub media_artist: Option<String>,
}

pub struct SysWorkerHandle {
    pub cmd_tx: Sender<WorkerCmd>,
    pub snap_rx: Receiver<TelemetrySnapshot>,
    /// Coalescing (last-write-wins) brightness slot: -1 means idle, 5..=100 is pending %
    pending_brightness: Arc<AtomicI32>,
    stats_visible: Arc<AtomicBool>,
    _join: Option<thread::JoinHandle<()>>,
    _bri_join: Option<thread::JoinHandle<()>>,
}

impl SysWorkerHandle {
    pub fn start() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
        let (snap_tx, snap_rx) = mpsc::channel::<TelemetrySnapshot>();
        let pending_brightness = Arc::new(AtomicI32::new(-1));
        let stats_visible = Arc::new(AtomicBool::new(false));
        let stats_flag = Arc::clone(&stats_visible);

        let bri_slot = Arc::clone(&pending_brightness);
        let bri_join = thread::spawn(move || {
            brightness_worker(bri_slot);
        });

        let join = thread::spawn(move || {
            worker_loop(cmd_rx, snap_tx, stats_flag);
        });

        Self {
            cmd_tx,
            snap_rx,
            pending_brightness,
            stats_visible,
            _join: Some(join),
            _bri_join: Some(bri_join),
        }
    }

    pub fn send(&self, cmd: WorkerCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    /// Last-write-wins brightness update: never queues laggy PowerShell invocations.
    pub fn set_brightness(&self, level: f32) {
        let pct = (level.clamp(0.05, 1.0) * 100.0).round() as i32;
        self.pending_brightness.store(pct.clamp(5, 100), Ordering::Relaxed);
    }

    pub fn set_stats_visible(&self, visible: bool) {
        self.stats_visible.store(visible, Ordering::Relaxed);
    }

    pub fn stop_brightness(&self) {
        self.pending_brightness.store(-2, Ordering::Relaxed);
    }

    pub fn drain_latest(&self) -> Option<TelemetrySnapshot> {
        let mut latest = None;
        while let Ok(s) = self.snap_rx.try_recv() {
            latest = Some(s);
        }
        latest
    }
}

/// Dedicated coalesced brightness worker:
/// Polls the single AtomicI32 slot, throttled to ~100 ms so dragging is silky smooth
/// and only the latest target value is ever applied to the monitor.
fn brightness_worker(slot: Arc<AtomicI32>) {
    let mut last_applied: i32 = -1;
    let mut last_sent = Instant::now() - Duration::from_secs(1);

    loop {
        let val = slot.load(Ordering::Relaxed);
        if val == -2 {
            break;
        }
        if val >= 0 && last_sent.elapsed() >= Duration::from_millis(100) {
            let pct = slot.swap(-1, Ordering::Relaxed);
            if pct == -2 {
                break;
            }
            if pct >= 5 && pct != last_applied {
                last_applied = pct;
                last_sent = Instant::now();
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    let script = format!(
                        "(Get-WmiObject -Namespace root/WMI -Class WmiMonitorBrightnessMethods -ErrorAction SilentlyContinue).WmiSetBrightness(1, {pct})"
                    );
                    let _ = run_hidden_powershell(&script);
                }));
            }
        }
        thread::sleep(Duration::from_millis(25));
    }
}

struct AudioController {
    endpoint: Option<IAudioEndpointVolume>,
}

impl AudioController {
    fn new() -> Self {
        let endpoint = Self::acquire();
        Self { endpoint }
    }

    fn acquire() -> Option<IAudioEndpointVolume> {
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
        }
    }

    fn read(&mut self) -> Option<(f32, bool)> {
        if self.endpoint.is_none() {
            self.endpoint = Self::acquire();
        }
        let attempt = |ep: &IAudioEndpointVolume| unsafe {
            let vol = ep.GetMasterVolumeLevelScalar().ok()?;
            let muted = ep.GetMute().ok()?.as_bool();
            Some((vol.clamp(0.0, 1.0), muted))
        };
        if let Some(ep) = self.endpoint.as_ref() {
            if let Some(v) = attempt(ep) {
                return Some(v);
            }
        }
        self.endpoint = Self::acquire();
        self.endpoint.as_ref().and_then(attempt)
    }

    fn set_volume(&mut self, vol: f32) {
        if self.endpoint.is_none() {
            self.endpoint = Self::acquire();
        }
        if let Some(ep) = self.endpoint.as_ref() {
            unsafe {
                let _ = ep.SetMasterVolumeLevelScalar(vol.clamp(0.0, 1.0), std::ptr::null());
            }
        }
    }

    fn set_mute(&mut self, mute: bool) {
        if self.endpoint.is_none() {
            self.endpoint = Self::acquire();
        }
        let ok = if let Some(ep) = self.endpoint.as_ref() {
            unsafe { ep.SetMute(mute, std::ptr::null()).is_ok() }
        } else {
            false
        };
        if !ok {
            // Re-acquire once in case audio device switched, else fallback to VK_VOLUME_MUTE
            self.endpoint = Self::acquire();
            let retry_ok = if let Some(ep) = self.endpoint.as_ref() {
                unsafe { ep.SetMute(mute, std::ptr::null()).is_ok() }
            } else {
                false
            };
            if !retry_ok {
                media::toggle_mute_vk();
            }
        }
    }
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

struct CpuSampler {
    prev_idle: u64,
    prev_total: u64,
}

impl CpuSampler {
    fn new() -> Self {
        let (idle, total) = Self::raw_times().unwrap_or((0, 0));
        Self {
            prev_idle: idle,
            prev_total: total,
        }
    }

    fn raw_times() -> Option<(u64, u64)> {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
        }
        let i = filetime_to_u64(idle);
        let k = filetime_to_u64(kernel);
        let u = filetime_to_u64(user);
        Some((i, k.saturating_add(u)))
    }

    fn sample(&mut self) -> f32 {
        let Some((idle, total)) = Self::raw_times() else {
            return 0.0;
        };
        let d_idle = idle.saturating_sub(self.prev_idle);
        let d_total = total.saturating_sub(self.prev_total);
        self.prev_idle = idle;
        self.prev_total = total;
        if d_total == 0 {
            return 0.0;
        }
        let busy = d_total.saturating_sub(d_idle) as f32;
        ((busy / d_total as f32) * 100.0).clamp(0.0, 100.0)
    }
}

struct NetSampler {
    prev_rx: u64,
    prev_tx: u64,
    prev_time: Instant,
}

impl NetSampler {
    fn new() -> Self {
        let (rx, tx) = Self::read_bytes();
        Self {
            prev_rx: rx,
            prev_tx: tx,
            prev_time: Instant::now(),
        }
    }

    fn read_bytes() -> (u64, u64) {
        unsafe {
            let mut size: u32 = 0;
            let _ = GetIfTable(None, &mut size, false);
            if size == 0 || size > 2 * 1024 * 1024 {
                return (0, 0);
            }
            let mut buf = vec![0u8; size as usize];
            let table_ptr = buf.as_mut_ptr() as *mut MIB_IFTABLE;
            if GetIfTable(Some(table_ptr), &mut size, false) != 0 {
                return (0, 0);
            }
            let table = &*table_ptr;
            let count = (table.dwNumEntries as usize).min(256);
            let rows = std::slice::from_raw_parts(table.table.as_ptr(), count);
            let mut rx: u64 = 0;
            let mut tx: u64 = 0;
            for row in rows {
                if row.dwType == 24 {
                    continue;
                }
                rx = rx.saturating_add(row.dwInOctets as u64);
                tx = tx.saturating_add(row.dwOutOctets as u64);
            }
            (rx, tx)
        }
    }

    fn sample_kbps(&mut self) -> (f32, f32) {
        let now = Instant::now();
        let dt = now.duration_since(self.prev_time).as_secs_f32().max(0.1);
        let (rx, tx) = Self::read_bytes();
        let d_rx = rx.saturating_sub(self.prev_rx);
        let d_tx = tx.saturating_sub(self.prev_tx);
        self.prev_rx = rx;
        self.prev_tx = tx;
        self.prev_time = now;
        ((d_rx as f32 / 1024.0) / dt, (d_tx as f32 / 1024.0) / dt)
    }
}

fn read_battery() -> (u8, bool, bool) {
    let mut sps = SYSTEM_POWER_STATUS::default();
    unsafe {
        if GetSystemPowerStatus(&mut sps).is_err() {
            return (100, false, false);
        }
    }
    let no_battery = (sps.BatteryFlag & 128) != 0 || sps.BatteryLifePercent == 255;
    let charging = sps.ACLineStatus == 1;
    let pct = if no_battery {
        100
    } else {
        sps.BatteryLifePercent.min(100)
    };
    (pct, charging, !no_battery)
}

fn run_hidden_powershell(script: &str) -> Option<String> {
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn spawn_wifi_toggle(enable: bool) {
    thread::spawn(move || {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let action = if enable { "Enable-NetAdapter" } else { "Disable-NetAdapter" };
            let script = format!(
                "Get-NetAdapter | Where-Object {{ $_.InterfaceDescription -match 'Wi-Fi|Wireless|802\\.11' -or $_.Name -match 'Wi-Fi|Беспроводн' }} | {action} -Confirm:$false -ErrorAction SilentlyContinue"
            );
            let _ = run_hidden_powershell(&script);
        }));
    });
}

fn spawn_bluetooth_toggle(enable: bool) {
    thread::spawn(move || {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let state = if enable { "On" } else { "Off" };
            let script = format!(
                "Add-Type -AssemblyName System.Runtime.WindowsRuntime; \
                 $radios = [Windows.Devices.Radios.Radio,Windows.System.Devices,ContentType=WindowsRuntime]::GetRadiosAsync().GetAwaiter().GetResult(); \
                 foreach ($r in $radios) {{ if ($r.Kind -eq 'Bluetooth') {{ $null = $r.SetStateAsync('{state}').GetAwaiter().GetResult() }} }}"
            );
            let _ = run_hidden_powershell(&script);
        }));
    });
}

fn read_gpu_pct_quick() -> Option<f32> {
    let out = run_hidden_powershell(
        "(Get-Counter '\\GPU Engine(*engtype_3D)\\Utilization Percentage' -ErrorAction SilentlyContinue).CounterSamples | Measure-Object -Property CookedValue -Sum | Select-Object -ExpandProperty Sum",
    )?;
    let normalized = out.replace(',', ".");
    normalized.parse::<f32>().ok().map(|v| v.clamp(0.0, 100.0))
}

fn worker_loop(cmd_rx: Receiver<WorkerCmd>, snap_tx: Sender<TelemetrySnapshot>, stats_visible: Arc<AtomicBool>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    let mut audio = AudioController::new();
    let mut cpu = CpuSampler::new();
    let mut net = NetSampler::new();

    let (gpu_tx, gpu_rx) = mpsc::channel::<f32>();
    let mut last_gpu_pct: f32 = 0.0;
    let mut last_gpu_poll = Instant::now() - Duration::from_secs(10);
    let mut gpu_busy = false;

    let mut last_media_poll = Instant::now() - Duration::from_secs(5);
    let mut cached_media: Option<(String, String)> = None;

    let mut running = true;
    while running {
        loop {
            match cmd_rx.try_recv() {
                Ok(WorkerCmd::SetVolume(v)) => audio.set_volume(v),
                Ok(WorkerCmd::SetMute(m)) => audio.set_mute(m),
                Ok(WorkerCmd::ToggleWifi(on)) => spawn_wifi_toggle(on),
                Ok(WorkerCmd::ToggleBluetooth(on)) => spawn_bluetooth_toggle(on),
                Ok(WorkerCmd::Shutdown) => {
                    running = false;
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    running = false;
                    break;
                }
            }
        }
        if !running {
            break;
        }

        while let Ok(g) = gpu_rx.try_recv() {
            last_gpu_pct = g;
            gpu_busy = false;
        }
        if stats_visible.load(Ordering::Relaxed) && !gpu_busy && last_gpu_poll.elapsed() >= Duration::from_secs(5) {
            gpu_busy = true;
            last_gpu_poll = Instant::now();
            let tx = gpu_tx.clone();
            thread::spawn(move || {
                let v = catch_unwind(AssertUnwindSafe(|| read_gpu_pct_quick().unwrap_or(0.0)))
                    .unwrap_or(0.0);
                let _ = tx.send(v);
            });
        }

        if last_media_poll.elapsed() >= Duration::from_millis(1500) {
            cached_media = media::detect_now_playing();
            last_media_poll = Instant::now();
        }

        let cpu_pct = cpu.sample();
        let (net_rx_kbps, net_tx_kbps) = net.sample_kbps();
        let (battery_pct, battery_charging, has_battery) = read_battery();
        let (volume, muted) = audio.read().unwrap_or((0.5, false));

        let (media_title, media_artist) = match &cached_media {
            Some((t, a)) => (Some(t.clone()), Some(a.clone())),
            None => (None, None),
        };

        let _ = snap_tx.send(TelemetrySnapshot {
            cpu_pct,
            gpu_pct: last_gpu_pct,
            net_rx_kbps,
            net_tx_kbps,
            battery_pct,
            battery_charging,
            has_battery,
            volume,
            muted,
            media_title,
            media_artist,
        });

        thread::sleep(Duration::from_millis(120));
    }

    unsafe {
        CoUninitialize();
    }
}
