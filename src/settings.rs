use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use crate::theme::Tone;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "WinIslandM3";

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub tone: usize,
    pub dark_mode: bool,
    pub autostart: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tone: 0, // Red
            dark_mode: true,
            autostart: false,
        }
    }
}

impl Settings {
    pub fn tone_enum(&self) -> Tone {
        Tone::ALL.get(self.tone).copied().unwrap_or(Tone::Red)
    }

    pub fn set_tone(&mut self, tone: Tone) {
        self.tone = match tone {
            Tone::Red => 0,
            Tone::Green => 1,
            Tone::Blue => 2,
            Tone::Purple => 3,
            Tone::Gray => 4,
        };
    }

    fn file_path() -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        Some(PathBuf::from(appdata).join("WinIslandM3").join("settings.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::file_path() else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };

        let mut cfg = Self::default();
        if let Some(v) = extract_json_usize(&text, "tone") {
            if v < Tone::ALL.len() {
                cfg.tone = v;
            }
        }
        if let Some(v) = extract_json_bool(&text, "dark_mode") {
            cfg.dark_mode = v;
        }
        if let Some(v) = extract_json_bool(&text, "autostart") {
            cfg.autostart = v;
        }
        cfg
    }

    pub fn save(&self) {
        let Some(path) = Self::file_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let body = format!(
            "{{\n  \"tone\": {},\n  \"dark_mode\": {},\n  \"autostart\": {}\n}}\n",
            self.tone, self.dark_mode, self.autostart
        );
        let _ = std::fs::write(&path, body);
    }
}

fn extract_json_usize(json: &str, key: &str) -> Option<usize> {
    let needle = format!("\"{key}\"");
    let pos = json.find(&needle)?;
    let rest = &json[pos + needle.len()..];
    let colon = rest.find(':')?;
    let val_str = rest[colon + 1..].trim_start();
    let digits: String = val_str.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<usize>().ok()
    }
}

fn extract_json_bool(json: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\"");
    let pos = json.find(&needle)?;
    let rest = &json[pos + needle.len()..];
    let colon = rest.find(':')?;
    let val_str = rest[colon + 1..].trim_start();
    if val_str.starts_with("true") {
        Some(true)
    } else if val_str.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

/// Registers or removes WinIslandM3.exe from Windows autostart (HKCU\...\Run).
pub fn apply_autostart(enable: bool) {
    if enable {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exe_quoted = format!("\"{}\"", exe.to_string_lossy());
        let _ = Command::new("reg")
            .args(["add", RUN_KEY, "/v", VALUE_NAME, "/t", "REG_SZ", "/d", &exe_quoted, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    } else {
        let _ = Command::new("reg")
            .args(["delete", RUN_KEY, "/v", VALUE_NAME, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
}
