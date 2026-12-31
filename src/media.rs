use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_VOLUME_MUTE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, IsWindowVisible,
};

fn send_media_vk(vk: VIRTUAL_KEY) {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: Default::default(),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn play_pause() {
    send_media_vk(VK_MEDIA_PLAY_PAUSE);
}

pub fn next_track() {
    send_media_vk(VK_MEDIA_NEXT_TRACK);
}

pub fn prev_track() {
    send_media_vk(VK_MEDIA_PREV_TRACK);
}

#[derive(Default)]
struct TitleSearch {
    found_title: Option<String>,
    found_artist: Option<String>,
}

unsafe extern "system" fn enum_media_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    let len = GetWindowTextLengthW(hwnd);
    if len <= 2 || len > 512 {
        return BOOL(1);
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let read = GetWindowTextW(hwnd, &mut buf);
    if read <= 0 {
        return BOOL(1);
    }
    let title = String::from_utf16_lossy(&buf[..read as usize]);
    let lower = title.to_lowercase();

    let state = &mut *(lparam.0 as *mut TitleSearch);

    // Spotify / YouTube / YouTube Music / VLC / AIMP / Foobar2000 window detection
    let is_youtube = lower.contains(" - youtube")
        || lower.contains("youtube music")
        || lower.contains("vk music")
        || lower.contains("яндекс музыка");
    let is_vlc = lower.ends_with(" - vlc media player");
    let is_aimp = lower.contains(" - aimp");
    let is_spotify_track = lower.contains(" - ")
        && !lower.contains("google chrome")
        && !lower.contains("microsoft edge")
        && !lower.contains("mozilla firefox")
        && !lower.contains("opera")
        && !lower.contains("yandex browser")
        && !lower.contains("visual studio")
        && !lower.contains("explorer")
        && !lower.contains("проводник")
        && !lower.contains("блокнот")
        && !lower.contains("notepad")
        && !lower.contains("powershell")
        && !lower.contains("cmd.exe");

    if is_youtube {
        let clean = title
            .replace(" - Google Chrome", "")
            .replace(" - Microsoft\u{200b} Edge", "")
            .replace(" - Microsoft Edge", "")
            .replace(" — Mozilla Firefox", "")
            .replace(" - YouTube Music", "")
            .replace(" - YouTube", "");
        let parts: Vec<&str> = clean.splitn(2, " - ").collect();
        if parts.len() == 2 {
            state.found_artist = Some(parts[0].trim().to_string());
            state.found_title = Some(parts[1].trim().to_string());
        } else {
            state.found_title = Some(clean.trim().to_string());
            state.found_artist = Some("YouTube / Браузер".to_string());
        }
        return BOOL(0);
    }

    if is_vlc {
        let clean = title.replace(" - VLC media player", "");
        state.found_title = Some(clean.trim().to_string());
        state.found_artist = Some("VLC Media Player".to_string());
        return BOOL(0);
    }

    if is_aimp {
        let clean = title.replace(" - AIMP", "");
        state.found_title = Some(clean.trim().to_string());
        state.found_artist = Some("AIMP".to_string());
        return BOOL(0);
    }

    // Heuristic for Spotify desktop window ("Artist - Song")
    if is_spotify_track && state.found_title.is_none() {
        let mut class_match = false;
        if let Some((artist, song)) = title.split_once(" - ") {
            if !artist.trim().is_empty() && !song.trim().is_empty() && title.len() < 120 {
                // Keep only reasonable media-like candidates (no file paths)
                if !title.contains(":\\") && !title.contains('/') {
                    class_match = true;
                    state.found_artist = Some(artist.trim().to_string());
                    state.found_title = Some(song.trim().to_string());
                }
            }
        }
        let _ = class_match;
    }

    BOOL(1)
}

/// Detects the currently playing track title/artist from active media windows.
/// Non-blocking, zero-COM fallback that works with Spotify, YouTube, VLC, AIMP, etc.
pub fn detect_now_playing() -> Option<(String, String)> {
    let mut search = TitleSearch::default();
    unsafe {
        let _ = EnumWindows(
            Some(enum_media_window),
            LPARAM(&mut search as *mut TitleSearch as isize),
        );
    }
    match (search.found_title, search.found_artist) {
        (Some(t), Some(a)) if !t.is_empty() => Some((t, a)),
        (Some(t), None) if !t.is_empty() => Some((t, "Медиа".to_string())),
        _ => None,
    }
}

/// System mute toggle fallback via Win32 VK_VOLUME_MUTE key event.
pub fn toggle_mute_vk() {
    send_media_vk(VK_VOLUME_MUTE);
}
