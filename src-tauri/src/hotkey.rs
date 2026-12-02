//! Windows global push-to-talk hotkey (`Ctrl+Shift+Space` by default).
//!
//! Uses `windows-sys` `RegisterHotKey` / `UnregisterHotKey` on a dedicated message-pump
//! thread so the user can toggle voice dictation from UE 5.8, Blender, or any window.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use tauri::{AppHandle, Emitter, Manager};

use crate::AppState;

const HOTKEY_ID: i32 = 0x434C; // 'CL'

#[cfg(windows)]
const WM_RELOAD_HOTKEY: u32 = 0x8001; // WM_APP + 1

#[derive(Debug, Clone, PartialEq, Eq)]
struct HotkeyConfig {
    enabled: bool,
    chord: String,
}

static THREAD_ID: AtomicU32 = AtomicU32::new(0);
static CONFIG: OnceLock<Mutex<HotkeyConfig>> = OnceLock::new();

fn config_lock() -> &'static Mutex<HotkeyConfig> {
    CONFIG.get_or_init(|| {
        Mutex::new(HotkeyConfig {
            enabled: true,
            chord: "Ctrl+Shift+Space".into(),
        })
    })
}

/// Parse a human-readable hotkey chord (e.g. "Ctrl+Shift+Space", "Ctrl+Alt+V", "Alt+F9")
/// into `(win32_modifiers, win32_vk)`.
pub fn parse_hotkey(spec: &str) -> Result<(u32, u32), String> {
    const MOD_ALT: u32 = 0x0001;
    const MOD_CONTROL: u32 = 0x0002;
    const MOD_SHIFT: u32 = 0x0004;
    const MOD_WIN: u32 = 0x0008;
    const MOD_NOREPEAT: u32 = 0x4000;

    let mut mods: u32 = MOD_NOREPEAT;
    let mut vk: Option<u32> = None;

    for raw in spec.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let lower = raw.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "shift" => mods |= MOD_SHIFT,
            "alt" => mods |= MOD_ALT,
            "win" | "super" | "meta" => mods |= MOD_WIN,
            "space" | "spacebar" => vk = Some(0x20),
            "insert" | "ins" => vk = Some(0x2D),
            "pause" => vk = Some(0x13),
            "backtick" | "`" | "~" => vk = Some(0xC0),
            "tab" => vk = Some(0x09),
            _ => {
                if let Some(num) = lower.strip_prefix('f').and_then(|s| s.parse::<u32>().ok()) {
                    if (1..=12).contains(&num) {
                        vk = Some(0x70 + (num - 1));
                        continue;
                    }
                }
                let chars: Vec<char> = raw.chars().collect();
                if chars.len() == 1 && chars[0].is_ascii_alphanumeric() {
                    vk = Some(chars[0].to_ascii_uppercase() as u32);
                } else {
                    return Err(format!("Unsupported hotkey token: {raw}"));
                }
            }
        }
    }

    let key = vk.ok_or_else(|| "Hotkey must include a non-modifier key (e.g. Space or V).".to_string())?;
    if (mods & !MOD_NOREPEAT) == 0 {
        return Err("Global hotkey must include at least one modifier (Ctrl, Shift, or Alt).".into());
    }
    Ok((mods, key))
}

pub fn start(app: AppHandle) {
    let initial = app
        .try_state::<AppState>()
        .and_then(|state| state.store.lock().ok().and_then(|s| s.get_settings().ok()))
        .map(|s| HotkeyConfig {
            enabled: s.global_ptt_enabled,
            chord: s.global_ptt_hotkey,
        })
        .unwrap_or(HotkeyConfig {
            enabled: true,
            chord: "Ctrl+Shift+Space".into(),
        });

    if let Ok(mut cfg) = config_lock().lock() {
        *cfg = initial;
    }

    #[cfg(windows)]
    {
        let _ = std::thread::Builder::new()
            .name("global-ptt-hotkey".into())
            .spawn(move || run_win32_loop(app));
    }
    #[cfg(not(windows))]
    {
        let _ = app;
    }
}

pub fn reconfigure(enabled: bool, chord: &str) {
    if let Ok(mut cfg) = config_lock().lock() {
        cfg.enabled = enabled;
        cfg.chord = if chord.trim().is_empty() {
            "Ctrl+Shift+Space".into()
        } else {
            chord.trim().to_string()
        };
    }
    #[cfg(windows)]
    {
        let tid = THREAD_ID.load(Ordering::Relaxed);
        if tid != 0 {
            unsafe {
                let _ = windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                    tid,
                    WM_RELOAD_HOTKEY,
                    0,
                    0,
                );
            }
        }
    }
}

#[cfg(windows)]
fn run_win32_loop(app: AppHandle) {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

    let tid = unsafe { GetCurrentThreadId() };
    THREAD_ID.store(tid, Ordering::Relaxed);

    let mut registered = false;
    let apply = |is_registered: &mut bool| {
        if *is_registered {
            unsafe {
                let _ = UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
            }
            *is_registered = false;
        }
        let cfg = config_lock().lock().ok().map(|c| c.clone());
        if let Some(cfg) = cfg {
            if cfg.enabled {
                if let Ok((mods, vk)) = parse_hotkey(&cfg.chord) {
                    let ok = unsafe { RegisterHotKey(std::ptr::null_mut(), HOTKEY_ID, mods, vk) };
                    *is_registered = ok != 0;
                }
            }
        }
    };

    apply(&mut registered);

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    loop {
        let ret = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
        if ret <= 0 {
            break;
        }
        if msg.message == WM_HOTKEY && msg.wParam as i32 == HOTKEY_ID {
            let _ = app.emit("global-ptt-toggle", ());
        } else if msg.message == WM_RELOAD_HOTKEY {
            apply(&mut registered);
        }
    }

    if registered {
        unsafe {
            let _ = UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hotkey_handles_default_and_custom_chords() {
        let (mods, vk) = parse_hotkey("Ctrl+Shift+Space").unwrap();
        assert_eq!(vk, 0x20);
        assert_ne!(mods & 0x0002, 0);
        assert_ne!(mods & 0x0004, 0);

        let (mods2, vk2) = parse_hotkey("Ctrl+Alt+V").unwrap();
        assert_eq!(vk2, b'V' as u32);
        assert_ne!(mods2 & 0x0001, 0);

        let (_, vk3) = parse_hotkey("Alt+F9").unwrap();
        assert_eq!(vk3, 0x78);

        assert!(parse_hotkey("Space").is_err());
        assert!(parse_hotkey("Ctrl+Shift").is_err());
    }
}
