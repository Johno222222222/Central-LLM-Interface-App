//! See the primary monitor and act on it, one approved step at a time.
//!
//! Capture and input are Windows-only. The approval rules live in the core crate.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use base64::Engine;
use central_llm_core::{
    action_hits_own_window, consider_repeat, desktop_can_see, desktop_instructions,
    local_can_drive_desktop, on_model_action, parse_desktop_action, ActionOutcome, ApprovalChoice,
    ApprovalReply, CaptureGeometry, DesktopAction,
    DesktopTask, ImagePart, OutgoingMessage, RepeatDecision, RepeatGuard, StepPermit, StreamPiece,
    ToolStep, WindowRect, ALREADY_ACTED,
};
#[cfg(windows)]
use central_llm_core::{map_point, primary_input_point};
use tauri::{AppHandle, Emitter, Manager};

use crate::commands;
use crate::AppState;

static DESKTOP_APP: OnceLock<AppHandle> = OnceLock::new();
static LAST_SNAPSHOT: OnceLock<Mutex<Option<DesktopSnapshot>>> = OnceLock::new();

#[derive(Debug, Clone)]
pub struct UiElement {
    pub id: String,
    pub control_type: String,
    pub name: String,
    pub automation_id: String,
    /// Center coordinates in screenshot pixel space (matching the drawn grid).
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone)]
pub struct DesktopSnapshot {
    pub geometry: CaptureGeometry,
    pub active_window: String,
    pub elements: Vec<UiElement>,
}

pub struct DesktopToolOutput {
    pub text: String,
    pub preview: Option<String>,
    pub image: Option<ImagePart>,
}

fn snapshot_store() -> &'static Mutex<Option<DesktopSnapshot>> {
    LAST_SNAPSHOT.get_or_init(|| Mutex::new(None))
}

/// Execute one of the first-class hybrid computer-use tools (`desktop_screenshot`,
/// `desktop_click`, `desktop_type`, `desktop_key`, `desktop_scroll`, `desktop_windows`,
/// `desktop_open`, `desktop_wait`) directly inside the main chat / Orchestrator tool loop.
pub async fn run_desktop_tool(
    app: &AppHandle,
    name: &str,
    args: &serde_json::Value,
    flag: &AtomicBool,
) -> DesktopToolOutput {
    let state = app.state::<AppState>();
    if flag.load(Ordering::Relaxed) || state.desktop_stop.load(Ordering::Relaxed) {
        return DesktopToolOutput {
            text: "Desktop control stopped by user.".into(),
            preview: None,
            image: None,
        };
    }

    match name {
        "desktop_wait" => {
            let ms = args
                .get("ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(1_000)
                .clamp(100, 30_000);
            let mut waited = 0u64;
            while waited < ms {
                if flag.load(Ordering::Relaxed)
                    || app.state::<AppState>().desktop_stop.load(Ordering::Relaxed)
                {
                    return DesktopToolOutput {
                        text: format!("Wait interrupted after {waited} ms (stopped by user)."),
                        preview: None,
                        image: None,
                    };
                }
                let step = (ms - waited).min(100);
                tokio::time::sleep(Duration::from_millis(step)).await;
                waited += step;
            }
            DesktopToolOutput {
                text: format!("Waited {ms} ms."),
                preview: None,
                image: None,
            }
        }
        "desktop_windows" => {
            let action = args
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("list")
                .trim()
                .to_ascii_lowercase();
            let title = args
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let text = tokio::task::spawn_blocking(move || windows_action(&action, &title))
                .await
                .unwrap_or_else(|e| format!("Window action failed: {e}"));
            DesktopToolOutput {
                text,
                preview: None,
                image: None,
            }
        }
        "desktop_screenshot" => {
            let draw_grid = args.get("grid").and_then(|v| v.as_bool()).unwrap_or(true);
            let include_uia = args
                .get("include_uia")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            show_banner(app);
            // If our own window is currently foreground, hide briefly so we see the target desktop/app behind it.
            let hid_own = should_hide_own_window(app);
            if hid_own {
                set_main_visible(app, false);
                tokio::time::sleep(Duration::from_millis(180)).await;
            }
            let result = tokio::task::spawn_blocking(move || {
                capture_hybrid_snapshot(draw_grid, include_uia)
            })
            .await
            .unwrap_or_else(|e| Err(format!("Desktop capture failed: {e}")));
            if hid_own {
                set_main_visible(app, true);
            }
            match result {
                Ok(out) => out,
                Err(error) => DesktopToolOutput {
                    text: error,
                    preview: None,
                    image: None,
                },
            }
        }
        "desktop_open" => {
            let target = args
                .get("target")
                .or_else(|| args.get("app"))
                .or_else(|| args.get("path"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if target.is_empty() {
                return DesktopToolOutput {
                    text: "desktop_open requires a non-empty `target`.".into(),
                    preview: None,
                    image: None,
                };
            }
            show_banner(app);
            let action = DesktopAction::Open {
                target: target.clone(),
            };
            let geo = current_geometry();
            let res = tokio::task::spawn_blocking(move || perform_action(&action, &geo))
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            DesktopToolOutput {
                text: res.unwrap_or_else(|e| e),
                preview: None,
                image: None,
            }
        }
        "desktop_click" => {
            show_banner(app);
            let button = args
                .get("button")
                .and_then(|v| v.as_str())
                .unwrap_or("left")
                .trim()
                .to_ascii_lowercase();
            let element_id = args
                .get("element_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let label = args
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let (x, y, resolved_label, geo) = match resolve_target_point(
                element_id,
                args.get("x").and_then(|v| v.as_i64()).map(|n| n as i32),
                args.get("y").and_then(|v| v.as_i64()).map(|n| n as i32),
                &label,
            ) {
                Ok(found) => found,
                Err(err) => {
                    return DesktopToolOutput {
                        text: err,
                        preview: None,
                        image: None,
                    };
                }
            };
            let to_x = args.get("to_x").and_then(|v| v.as_i64()).map(|n| n as i32);
            let to_y = args.get("to_y").and_then(|v| v.as_i64()).map(|n| n as i32);
            let hid_own = point_hits_own_app(app, x, y, &geo);
            if hid_own {
                set_main_visible(app, false);
                tokio::time::sleep(Duration::from_millis(160)).await;
            }
            let res = tokio::task::spawn_blocking(move || {
                perform_click_or_drag(&button, x, y, to_x, to_y, &resolved_label, &geo)
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            if hid_own {
                tokio::time::sleep(Duration::from_millis(120)).await;
                set_main_visible(app, true);
            }
            DesktopToolOutput {
                text: res.unwrap_or_else(|e| e),
                preview: None,
                image: None,
            }
        }
        "desktop_type" => {
            let text_val = args
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if text_val.is_empty() {
                return DesktopToolOutput {
                    text: "desktop_type requires non-empty `text`.".into(),
                    preview: None,
                    image: None,
                };
            }
            show_banner(app);
            let press_enter = args
                .get("press_enter")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let element_id = args
                .get("element_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let target_click = if let Some(eid) = element_id {
                match resolve_target_point(Some(eid), None, None, "") {
                    Ok(found) => Some(found),
                    Err(err) => {
                        return DesktopToolOutput {
                            text: err,
                            preview: None,
                            image: None,
                        };
                    }
                }
            } else {
                None
            };
            let hid_own = should_hide_own_window(app);
            if hid_own {
                set_main_visible(app, false);
                tokio::time::sleep(Duration::from_millis(180)).await;
            }
            let res = tokio::task::spawn_blocking(move || {
                if let Some((x, y, label, geo)) = target_click {
                    perform_click_or_drag("left", x, y, None, None, &label, &geo)?;
                    std::thread::sleep(Duration::from_millis(120));
                }
                let geo = current_geometry();
                let mut msg = perform_action(&DesktopAction::Type { text: text_val }, &geo)?;
                if press_enter {
                    std::thread::sleep(Duration::from_millis(80));
                    let _ = perform_action(
                        &DesktopAction::Key {
                            keys: vec!["enter".into()],
                            label: "Enter".into(),
                        },
                        &geo,
                    )?;
                    msg.push_str(" + Enter");
                }
                Ok::<String, String>(msg)
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            if hid_own {
                tokio::time::sleep(Duration::from_millis(120)).await;
                set_main_visible(app, true);
            }
            DesktopToolOutput {
                text: res.unwrap_or_else(|e| e),
                preview: None,
                image: None,
            }
        }
        "desktop_key" => {
            let keys: Vec<String> = if let Some(arr) = args.get("keys").and_then(|v| v.as_array()) {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect()
            } else if let Some(raw) = args
                .get("keys")
                .or_else(|| args.get("key"))
                .and_then(|v| v.as_str())
            {
                raw.split('+')
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect()
            } else {
                Vec::new()
            };
            if keys.is_empty() {
                return DesktopToolOutput {
                    text: "desktop_key requires `keys` (e.g. [\"ctrl\",\"s\"]).".into(),
                    preview: None,
                    image: None,
                };
            }
            show_banner(app);
            let label = args
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let hid_own = should_hide_own_window(app);
            if hid_own {
                set_main_visible(app, false);
                tokio::time::sleep(Duration::from_millis(160)).await;
            }
            let geo = current_geometry();
            let action = DesktopAction::Key { keys, label };
            let res = tokio::task::spawn_blocking(move || perform_action(&action, &geo))
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            if hid_own {
                tokio::time::sleep(Duration::from_millis(120)).await;
                set_main_visible(app, true);
            }
            DesktopToolOutput {
                text: res.unwrap_or_else(|e| e),
                preview: None,
                image: None,
            }
        }
        "desktop_scroll" => {
            show_banner(app);
            let dy = args
                .get("dy")
                .or_else(|| args.get("amount"))
                .and_then(|v| v.as_i64())
                .unwrap_or(-4) as i32;
            let element_id = args
                .get("element_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let (x, y, label, geo) = match resolve_target_point(
                element_id,
                args.get("x").and_then(|v| v.as_i64()).map(|n| n as i32),
                args.get("y").and_then(|v| v.as_i64()).map(|n| n as i32),
                "scroll target",
            ) {
                Ok(found) => found,
                Err(_) => {
                    let g = current_geometry();
                    ((g.shot_width / 2) as i32, (g.shot_height / 2) as i32, "screen center".into(), g)
                }
            };
            let action = DesktopAction::Scroll { x, y, dy, label };
            let res = tokio::task::spawn_blocking(move || perform_action(&action, &geo))
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            DesktopToolOutput {
                text: res.unwrap_or_else(|e| e),
                preview: None,
                image: None,
            }
        }
        _ => DesktopToolOutput {
            text: format!("Unknown desktop tool {name}."),
            preview: None,
            image: None,
        },
    }
}

pub fn end_desktop_banner(app: &AppHandle) {
    hide_banner(app);
}

fn current_geometry() -> CaptureGeometry {
    if let Ok(slot) = snapshot_store().lock() {
        if let Some(snap) = slot.as_ref() {
            return snap.geometry;
        }
    }
    if let Ok(shot) = capture_primary() {
        return shot.geometry;
    }
    CaptureGeometry {
        shot_width: 1280,
        shot_height: 720,
        capture_width: 1920,
        capture_height: 1080,
        origin_x: 0,
        origin_y: 0,
    }
}

fn resolve_target_point(
    element_id: Option<&str>,
    x: Option<i32>,
    y: Option<i32>,
    fallback_label: &str,
) -> Result<(i32, i32, String, CaptureGeometry), String> {
    if let Some(eid) = element_id {
        let needle = eid.trim().to_ascii_lowercase();
        if let Ok(slot) = snapshot_store().lock() {
            if let Some(snap) = slot.as_ref() {
                if let Some(el) = snap
                    .elements
                    .iter()
                    .find(|item| item.id.eq_ignore_ascii_case(&needle))
                {
                    let desc = if el.name.is_empty() {
                        format!("{} ({})", el.control_type, el.id)
                    } else {
                        format!("{} \"{}\"", el.control_type, el.name)
                    };
                    return Ok((el.x, el.y, desc, snap.geometry));
                }
            }
        }
        return Err(format!(
            "Element ID \"{eid}\" was not found in the latest desktop_screenshot. Call desktop_screenshot first to refresh UI element IDs."
        ));
    }
    let (Some(px), Some(py)) = (x, y) else {
        return Err("Pass either `element_id` (from desktop_screenshot) or both `x` and `y` coordinates.".into());
    };
    let geo = current_geometry();
    let desc = if fallback_label.is_empty() {
        format!("({px}, {py})")
    } else {
        fallback_label.to_string()
    };
    Ok((px, py, desc, geo))
}

fn should_hide_own_window(app: &AppHandle) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() {
            return false;
        }
        let mut buf = [0u16; 256];
        let len = unsafe { GetWindowTextW(fg, buf.as_mut_ptr(), buf.len() as i32) };
        let title = if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        };
        let is_own = title.contains("Central LLM Interface App")
            || app
                .get_webview_window("main")
                .and_then(|w| w.title().ok())
                .is_some_and(|t| !t.is_empty() && title == t);
        is_own
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        false
    }
}

fn point_hits_own_app(app: &AppHandle, x: i32, y: i32, geo: &CaptureGeometry) -> bool {
    if !should_hide_own_window(app) {
        return false;
    }
    let Some(own) = own_window(app) else {
        return false;
    };
    let click = DesktopAction::Click {
        x,
        y,
        label: String::new(),
    };
    action_hits_own_window(&click, geo, own)
}

#[cfg(windows)]
fn perform_click_or_drag(
    button: &str,
    x: i32,
    y: i32,
    to_x: Option<i32>,
    to_y: Option<i32>,
    label: &str,
    geo: &CaptureGeometry,
) -> Result<String, String> {
    use enigo::{Button, Coordinate, Direction, Enigo, Mouse, Settings};
    let (screen_x, screen_y) = map_point(x as f64, y as f64, geo);
    let (input_x, input_y) = primary_input_point(screen_x, screen_y, geo);
    let mut enigo = Enigo::new(&Settings::default()).map_err(|error| error.to_string())?;
    enigo
        .move_mouse(input_x, input_y, Coordinate::Abs)
        .map_err(|error| error.to_string())?;
    std::thread::sleep(Duration::from_millis(40));
    match button {
        "right" => {
            enigo
                .button(Button::Right, Direction::Click)
                .map_err(|e| e.to_string())?;
            Ok(format!("Right-clicked {label} at screenshot ({x}, {y}) -> screen ({screen_x}, {screen_y})"))
        }
        "double" => {
            enigo
                .button(Button::Left, Direction::Click)
                .map_err(|e| e.to_string())?;
            std::thread::sleep(Duration::from_millis(75));
            enigo
                .button(Button::Left, Direction::Click)
                .map_err(|e| e.to_string())?;
            Ok(format!("Double-clicked {label} at screenshot ({x}, {y}) -> screen ({screen_x}, {screen_y})"))
        }
        "middle" => {
            enigo
                .button(Button::Middle, Direction::Click)
                .map_err(|e| e.to_string())?;
            Ok(format!("Middle-clicked {label} at screenshot ({x}, {y}) -> screen ({screen_x}, {screen_y})"))
        }
        "drag" => {
            let (Some(tx), Some(ty)) = (to_x, to_y) else {
                return Err("button=\"drag\" requires `to_x` and `to_y`.".into());
            };
            let (end_sx, end_sy) = map_point(tx as f64, ty as f64, geo);
            let (end_ix, end_iy) = primary_input_point(end_sx, end_sy, geo);
            enigo
                .button(Button::Left, Direction::Press)
                .map_err(|e| e.to_string())?;
            let steps = 10;
            for step in 1..=steps {
                let ix = input_x + ((end_ix - input_x) * step) / steps;
                let iy = input_y + ((end_iy - input_y) * step) / steps;
                let _ = enigo.move_mouse(ix, iy, Coordinate::Abs);
                std::thread::sleep(Duration::from_millis(15));
            }
            enigo
                .button(Button::Left, Direction::Release)
                .map_err(|e| e.to_string())?;
            Ok(format!(
                "Dragged {label} from ({x}, {y}) to ({tx}, {ty}) [screen ({screen_x}, {screen_y}) -> ({end_sx}, {end_sy})]"
            ))
        }
        _ => {
            enigo
                .button(Button::Left, Direction::Click)
                .map_err(|e| e.to_string())?;
            Ok(format!("Clicked {label} at screenshot ({x}, {y}) -> screen ({screen_x}, {screen_y})"))
        }
    }
}

#[cfg(not(windows))]
fn perform_click_or_drag(
    _button: &str,
    _x: i32,
    _y: i32,
    _to_x: Option<i32>,
    _to_y: Option<i32>,
    _label: &str,
    _geo: &CaptureGeometry,
) -> Result<String, String> {
    Err("Desktop control runs on Windows.".into())
}

#[cfg(windows)]
fn capture_hybrid_snapshot(draw_grid: bool, include_uia: bool) -> Result<DesktopToolOutput, String> {
    let shot = capture_primary_windows()?;
    let geo = shot.geometry;
    let (active_window, elements) = if include_uia {
        inspect_foreground_uia(&geo)
    } else {
        (foreground_window_title(), Vec::new())
    };
    let mut annotated = shot.image.clone();
    if draw_grid {
        paint_coordinate_grid(&mut annotated);
    }
    paint_uia_markers(&mut annotated, &elements);
    let annotated_png = png_bytes(&annotated)?;
    let thumb = if annotated.width() > 540 {
        let h = ((u64::from(annotated.height()) * 540) / u64::from(annotated.width())).max(1) as u32;
        image::imageops::resize(&annotated, 540, h, image::imageops::FilterType::Triangle)
    } else {
        annotated.clone()
    };
    let preview = Some(data_url(&png_bytes(&thumb).unwrap_or_default()));
    let image_part = ImagePart {
        mime: "image/png".into(),
        data_base64: base64::engine::general_purpose::STANDARD.encode(&annotated_png),
    };

    if let Ok(mut slot) = snapshot_store().lock() {
        *slot = Some(DesktopSnapshot {
            geometry: geo,
            active_window: active_window.clone(),
            elements: elements.clone(),
        });
    }

    let mut report = format!(
        "Desktop screenshot captured ({}x{} screenshot space; monitor {}x{} at origin {},{}).\nActive window: {}\n",
        geo.shot_width,
        geo.shot_height,
        geo.capture_width,
        geo.capture_height,
        geo.origin_x,
        geo.origin_y,
        if active_window.is_empty() { "(unknown)" } else { &active_window }
    );
    if elements.is_empty() {
        report.push_str("UI Automation elements: none detected (use coordinate grid x/y from the screenshot).\n");
    } else {
        report.push_str(&format!(
            "Interactive Windows UI Automation elements ({} — pass element_id to desktop_click / desktop_type):\n",
            elements.len()
        ));
        for el in &elements {
            let aid = if el.automation_id.is_empty() {
                String::new()
            } else {
                format!(" id={}", el.automation_id)
            };
            report.push_str(&format!(
                "- [{}] {} \"{}\" @ ({}, {}) [{}x{}]{}\n",
                el.id, el.control_type, el.name, el.x, el.y, el.width, el.height, aid
            ));
        }
    }
    Ok(DesktopToolOutput {
        text: report,
        preview,
        image: Some(image_part),
    })
}

#[cfg(not(windows))]
fn capture_hybrid_snapshot(_draw_grid: bool, _include_uia: bool) -> Result<DesktopToolOutput, String> {
    Err("Desktop control runs on Windows.".into())
}

#[cfg(windows)]
fn foreground_window_title() -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }
}

/// Query Windows UI Automation on the active foreground window using built-in Windows .NET
/// `UIAutomationClient` (hidden process, ~200-400ms, zero external binaries).
#[cfg(windows)]
fn inspect_foreground_uia(geo: &CaptureGeometry) -> (String, Vec<UiElement>) {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let title = foreground_window_title();
    const SCRIPT: &str = r#"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class UiaWin32 {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
}
"@
$hwnd = [UiaWin32]::GetForegroundWindow()
if ($hwnd -eq [IntPtr]::Zero) { '[]'; exit 0 }
$root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
if ($null -eq $root) { '[]'; exit 0 }
$types = @(
    [System.Windows.Automation.ControlType]::Button,
    [System.Windows.Automation.ControlType]::Edit,
    [System.Windows.Automation.ControlType]::Hyperlink,
    [System.Windows.Automation.ControlType]::MenuItem,
    [System.Windows.Automation.ControlType]::TabItem,
    [System.Windows.Automation.ControlType]::CheckBox,
    [System.Windows.Automation.ControlType]::RadioButton,
    [System.Windows.Automation.ControlType]::ComboBox,
    [System.Windows.Automation.ControlType]::ListItem,
    [System.Windows.Automation.ControlType]::TreeItem,
    [System.Windows.Automation.ControlType]::Document
)
$conds = @()
foreach ($t in $types) {
    $conds += New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, $t)
}
$orCond = New-Object System.Windows.Automation.OrCondition($conds)
$found = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $orCond)
$out = New-Object System.Collections.Generic.List[object]
$max = [Math]::Min($found.Count, 120)
for ($i = 0; $i -lt $max; $i++) {
    try {
        $el = $found.Item($i)
        if ($el.Current.IsOffscreen) { continue }
        $r = $el.Current.BoundingRectangle
        if ([double]::IsInfinity($r.Width) -or [double]::IsNaN($r.Width) -or $r.Width -lt 6 -or $r.Height -lt 6) { continue }
        $name = [string]$el.Current.Name
        $aid = [string]$el.Current.AutomationId
        $ct = ($el.Current.ControlType.ProgrammaticName -replace '^ControlType\.', '')
        if ([string]::IsNullOrWhiteSpace($name) -and [string]::IsNullOrWhiteSpace($aid) -and $ct -ne 'Edit' -and $ct -ne 'Document') { continue }
        $out.Add([PSCustomObject]@{
            ct = $ct
            n = if ($name.Length -gt 64) { $name.Substring(0, 64) } else { $name }
            a = if ($aid.Length -gt 40) { $aid.Substring(0, 40) } else { $aid }
            x = [int][Math]::Round($r.Left + ($r.Width / 2.0))
            y = [int][Math]::Round($r.Top + ($r.Height / 2.0))
            w = [int][Math]::Round($r.Width)
            h = [int][Math]::Round($r.Height)
        })
        if ($out.Count -ge 70) { break }
    } catch {}
}
$out | ConvertTo-Json -Compress
"#;

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", SCRIPT]);
    cmd.creation_flags(0x0800_0000);
    let Ok(output) = cmd.output() else {
        return (title, Vec::new());
    };
    if !output.status.success() {
        return (title, Vec::new());
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return (title, Vec::new());
    }
    let parsed: serde_json::Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) => return (title, Vec::new()),
    };
    let items: Vec<&serde_json::Value> = match &parsed {
        serde_json::Value::Array(arr) => arr.iter().collect(),
        serde_json::Value::Object(_) => vec![&parsed],
        _ => Vec::new(),
    };
    let cap_w = geo.capture_width.max(1) as f64;
    let cap_h = geo.capture_height.max(1) as f64;
    let shot_w = geo.shot_width.max(1) as f64;
    let shot_h = geo.shot_height.max(1) as f64;

    let mut elements = Vec::new();
    for item in items {
        let sx = item.get("x").and_then(|v| v.as_i64()).unwrap_or(-1) as i32;
        let sy = item.get("y").and_then(|v| v.as_i64()).unwrap_or(-1) as i32;
        let sw = item.get("w").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let sh = item.get("h").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        if sx < geo.origin_x
            || sy < geo.origin_y
            || sx >= geo.origin_x + geo.capture_width as i32
            || sy >= geo.origin_y + geo.capture_height as i32
        {
            continue;
        }
        let mapped_x = (((sx - geo.origin_x) as f64 / cap_w) * shot_w).round() as i32;
        let mapped_y = (((sy - geo.origin_y) as f64 / cap_h) * shot_h).round() as i32;
        let mapped_w = ((sw as f64 / cap_w) * shot_w).round().max(1.0) as i32;
        let mapped_h = ((sh as f64 / cap_h) * shot_h).round().max(1.0) as i32;
        let idx = elements.len() + 1;
        elements.push(UiElement {
            id: format!("e{idx}"),
            control_type: item.get("ct").and_then(|v| v.as_str()).unwrap_or("Control").to_string(),
            name: item
                .get("n")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .replace(['\r', '\n'], " ")
                .trim()
                .to_string(),
            automation_id: item.get("a").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
            x: mapped_x,
            y: mapped_y,
            width: mapped_w,
            height: mapped_h,
        });
    }
    (title, elements)
}

#[cfg(windows)]
fn paint_coordinate_grid(image: &mut image::RgbaImage) {
    let w = image.width();
    let h = image.height();
    let step_x = 160u32;
    let step_y = 120u32;
    for x in (step_x..w).step_by(step_x as usize) {
        for y in 0..h {
            blend_pixel(image, x, y, [0, 210, 255], 0.35);
        }
        draw_label_box(image, x.saturating_add(3), 4, &x.to_string(), [0, 210, 255]);
    }
    for y in (step_y..h).step_by(step_y as usize) {
        for x in 0..w {
            blend_pixel(image, x, y, [0, 210, 255], 0.35);
        }
        draw_label_box(image, 4, y.saturating_add(3), &y.to_string(), [0, 210, 255]);
    }
}

#[cfg(windows)]
fn paint_uia_markers(image: &mut image::RgbaImage, elements: &[UiElement]) {
    for el in elements.iter().take(45) {
        let x = el.x.clamp(0, image.width().saturating_sub(1) as i32) as u32;
        let y = el.y.clamp(0, image.height().saturating_sub(1) as i32) as u32;
        for dx in -3i32..=3 {
            let px = (x as i32 + dx).clamp(0, image.width().saturating_sub(1) as i32) as u32;
            image.put_pixel(px, y, image::Rgba([255, 190, 40, 255]));
        }
        for dy in -3i32..=3 {
            let py = (y as i32 + dy).clamp(0, image.height().saturating_sub(1) as i32) as u32;
            image.put_pixel(x, py, image::Rgba([255, 190, 40, 255]));
        }
        let num = el.id.trim_start_matches('e');
        draw_label_box(
            image,
            x.saturating_add(4),
            y.saturating_sub(8),
            num,
            [255, 190, 40],
        );
    }
}

#[cfg(windows)]
fn blend_pixel(image: &mut image::RgbaImage, x: u32, y: u32, rgb: [u8; 3], alpha: f32) {
    if x >= image.width() || y >= image.height() {
        return;
    }
    let p = image.get_pixel(x, y);
    let inv = 1.0 - alpha;
    let r = (p[0] as f32 * inv + rgb[0] as f32 * alpha).round() as u8;
    let g = (p[1] as f32 * inv + rgb[1] as f32 * alpha).round() as u8;
    let b = (p[2] as f32 * inv + rgb[2] as f32 * alpha).round() as u8;
    image.put_pixel(x, y, image::Rgba([r, g, b, 255]));
}

/// Tiny 3x5 bitmap font for digits (0-9) inside a dark pill box so grid & UIA IDs stay legible on any background.
#[cfg(windows)]
fn draw_label_box(image: &mut image::RgbaImage, x: u32, y: u32, digits: &str, fg: [u8; 3]) {
    let chars: Vec<char> = digits.chars().filter(|c| c.is_ascii_digit()).collect();
    if chars.is_empty() {
        return;
    }
    let box_w = (chars.len() as u32) * 4 + 3;
    let box_h = 9u32;
    let max_x = image.width();
    let max_y = image.height();
    for by in y..(y + box_h).min(max_y) {
        for bx in x..(x + box_w).min(max_x) {
            blend_pixel(image, bx, by, [10, 14, 22], 0.82);
        }
    }
    for (idx, ch) in chars.iter().enumerate() {
        let glyph = digit_3x5(*ch);
        let ox = x + 2 + (idx as u32) * 4;
        let oy = y + 2;
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..3u32 {
                if (bits >> (2 - col)) & 1 == 1 {
                    let px = ox + col;
                    let py = oy + row as u32;
                    if px < max_x && py < max_y {
                        image.put_pixel(px, py, image::Rgba([fg[0], fg[1], fg[2], 255]));
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
fn digit_3x5(ch: char) -> [u8; 5] {
    match ch {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        _ => [0; 5],
    }
}

#[cfg(windows)]
fn windows_action(action: &str, title_query: &str) -> String {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, GetWindowTextW, IsIconic, IsWindowVisible, ShowWindow,
        SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
    };

    struct WinRow {
        hwnd: isize,
        title: String,
        rect: (i32, i32, i32, i32),
        minimized: bool,
    }

    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]).trim().to_string();
        if title.is_empty() || title == "Program Manager" {
            return 1;
        }
        let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let _ = GetWindowRect(hwnd, &mut rect);
        let minimized = IsIconic(hwnd) != 0;
        let rows = &mut *(lparam as *mut Vec<WinRow>);
        rows.push(WinRow {
            hwnd: hwnd as isize,
            title,
            rect: (rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top),
            minimized,
        });
        1
    }

    let mut rows: Vec<WinRow> = Vec::new();
    unsafe {
        EnumWindows(Some(collect), (&mut rows as *mut Vec<WinRow>) as LPARAM);
    }

    if action == "list" || title_query.is_empty() {
        if rows.is_empty() {
            return "No visible top-level windows found.".into();
        }
        let lines: Vec<String> = rows
            .iter()
            .take(40)
            .map(|r| {
                let state = if r.minimized { " [minimized]" } else { "" };
                format!("- \"{}\" @ ({}, {}) {}x{}{}", r.title, r.rect.0, r.rect.1, r.rect.2, r.rect.3, state)
            })
            .collect();
        return format!("Visible desktop windows ({}):\n{}", rows.len(), lines.join("\n"));
    }

    let needle = title_query.to_ascii_lowercase();
    let Some(target) = rows.iter().find(|r| r.title.to_ascii_lowercase().contains(&needle)) else {
        return format!("No open window title matched \"{title_query}\". Call desktop_windows(action=\"list\") to inspect open windows.");
    };
    let hwnd = target.hwnd as HWND;
    unsafe {
        match action {
            "minimize" => {
                ShowWindow(hwnd, SW_MINIMIZE);
                format!("Minimized \"{}\".", target.title)
            }
            "maximize" => {
                ShowWindow(hwnd, SW_MAXIMIZE);
                focus_window(hwnd);
                format!("Maximized and focused \"{}\".", target.title)
            }
            _ => {
                if target.minimized {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                focus_window(hwnd);
                format!("Focused \"{}\".", target.title)
            }
        }
    }
}

#[cfg(not(windows))]
fn windows_action(_action: &str, _title_query: &str) -> String {
    "Desktop windows runs on Windows.".into()
}

#[allow(dead_code)]
pub struct SessionResult {
    pub text: String,
    pub steps: Vec<ToolStep>,
    pub cancelled: bool,
    pub error: Option<String>,
}

pub fn install(app: &AppHandle) {
    let _ = DESKTOP_APP.set(app.clone());
    #[cfg(windows)]
    std::thread::Builder::new()
        .name("desktop-hotkey".into())
        .spawn(hotkey_thread)
        .ok();
}

pub fn request_stop(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.desktop_stop.store(true, Ordering::Relaxed);
    let chat_id = state.desktop_chat.lock().ok().and_then(|slot| slot.clone());
    if let Some(id) = chat_id {
        if let Ok(cancels) = state.cancels.lock() {
            if let Some(flag) = cancels.get(&id) {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }
    let pending = state.approvals.lock().ok().map(|mut approvals| {
        approvals.drain().map(|(_, sender)| sender).collect::<Vec<_>>()
    });
    if let Some(pending) = pending {
        for sender in pending {
            let _ = sender.send(ApprovalReply::Stop);
        }
    }
}

#[tauri::command]
pub fn stop_desktop(app: AppHandle) {
    request_stop(&app);
}

#[allow(dead_code)]
pub async fn run_session(
    app: &AppHandle,
    client: &reqwest::Client,
    request: &mut central_llm_core::CompletionRequest,
    key: &str,
    flag: &Arc<AtomicBool>,
    chat_id: &str,
    assistant_id: &str,
    cap: u32,
    has_mmproj: bool,
) -> SessionResult {
    let state = app.state::<AppState>();
    state.desktop_stop.store(false, Ordering::Relaxed);
    if let Ok(mut slot) = state.desktop_chat.lock() {
        *slot = Some(chat_id.to_string());
    }
    let result = run_session_inner(app, client, request, key, flag, chat_id, assistant_id, cap, has_mmproj).await;
    hide_banner(app);
    set_main_visible(app, true);
    state.desktop_stop.store(false, Ordering::Relaxed);
    if let Ok(mut slot) = state.desktop_chat.lock() {
        if slot.as_deref() == Some(chat_id) {
            *slot = None;
        }
    }
    result
}

async fn run_session_inner(
    app: &AppHandle,
    client: &reqwest::Client,
    request: &mut central_llm_core::CompletionRequest,
    key: &str,
    flag: &Arc<AtomicBool>,
    chat_id: &str,
    assistant_id: &str,
    cap: u32,
    has_mmproj: bool,
) -> SessionResult {
    let allowed = if request.provider == central_llm_core::ProviderId::Local {
        let props = fetch_props(client, &request.origin).await;
        local_can_drive_desktop(props.as_deref(), has_mmproj)
    } else {
        desktop_can_see(request.provider, &request.model, has_mmproj)
    };
    if let Err(message) = allowed {
        return SessionResult {
            text: message.clone(),
            steps: Vec::new(),
            cancelled: false,
            error: Some(message),
        };
    }
    let data_dir = app.state::<AppState>().data_dir.clone();
    let log_dir = session_dir(&data_dir);
    if let Err(error) = std::fs::create_dir_all(&log_dir) {
        let message = format!("Could not open the desktop log folder: {error}");
        return SessionResult {
            text: message.clone(),
            steps: Vec::new(),
            cancelled: false,
            error: Some(message),
        };
    }
    show_banner(app);
    let goal = request
        .messages
        .iter()
        .rev()
        .find(|message| message.role == "user")
        .map(|message| message.content.clone())
        .unwrap_or_default();
    let mut task = DesktopTask::new(cap);
    let mut repeats = RepeatGuard::default();
    let mut steps = Vec::new();
    let mut history = String::new();
    let mut final_text = "Looking at the screen.".to_string();
    let mut stopped = false;

    loop {
        if flag.load(Ordering::Relaxed) || app.state::<AppState>().desktop_stop.load(Ordering::Relaxed) {
            stopped = true;
            final_text = "Stopped.".into();
            break;
        }
        match task.gate() {
            StepPermit::CapReached => {
                final_text = format!("Stopped after {} actions.", task.cap);
                break;
            }
            StepPermit::Stopped => {
                stopped = true;
                final_text = "Stopped.".into();
                break;
            }
            StepPermit::NeedsApproval | StepPermit::Auto => {}
        }
        let shot = match capture_primary() {
            Ok(shot) => shot,
            Err(error) => {
                return SessionResult {
                    text: error.clone(),
                    steps,
                    cancelled: false,
                    error: Some(error),
                };
            }
        };
        let _ = std::fs::write(log_dir.join(format!("{:02}-screen.png", steps.len() + 1)), &shot.png);
        let turn = screenshot_request(request, &goal, &history, &shot);
        let reply = match ask_model(client, &turn, key, flag).await {
            Ok(text) => text,
            Err(error) if error == "stopped" => {
                stopped = true;
                final_text = "Stopped.".into();
                break;
            }
            Err(error) => {
                return SessionResult {
                    text: error.clone(),
                    steps,
                    cancelled: false,
                    error: Some(error),
                };
            }
        };
        let action = match parse_desktop_action(&reply) {
            Ok(action) => action,
            Err(reason) => {
                history.push_str(&format!("The last reply was not one action. {reason}\n"));
                let retry = screenshot_request(request, &goal, &history, &shot);
                match ask_model(client, &retry, key, flag).await {
                    Ok(text) => match parse_desktop_action(&text) {
                        Ok(action) => action,
                        Err(again) => {
                            final_text = again;
                            break;
                        }
                    },
                    Err(_) => {
                        final_text = reason;
                        break;
                    }
                }
            }
        };
        if let ActionOutcome::Finish { message } = on_model_action(task.steps, &action) {
            final_text = message;
            log_line(&log_dir, &action, "done");
            break;
        }
        if let Some(own) = own_window(app) {
            if action_hits_own_window(&action, &shot.geometry, own) {
                let note = "That point is on this app. The app hides while it acts and will not click itself. Choose a point on another window.";
                history.push_str(note);
                history.push('\n');
                log_line(&log_dir, &action, note);
                continue;
            }
        }
        match consider_repeat(&mut repeats, &action) {
            RepeatDecision::Run => {}
            RepeatDecision::AlreadySeen => {
                history.push_str(ALREADY_ACTED);
                history.push('\n');
                log_line(&log_dir, &action, ALREADY_ACTED);
                continue;
            }
            RepeatDecision::StopTools => {
                final_text = "Stopped because the same action was repeated.".into();
                log_line(&log_dir, &action, "repeat stop");
                break;
            }
        }
        let marked = marked_png(&shot, action.point());
        let _ = std::fs::write(log_dir.join(format!("{:02}-marked.png", steps.len() + 1)), &marked);
        let preview = Some(data_url(&marked));
        let description = action.describe();
        let mut step = ToolStep {
            id: format!("desktop-{}-{}", steps.len() + 1, assistant_id),
            name: "desktop".into(),
            arguments: description.clone(),
            result: None,
            status: "running".into(),
            started_at: Some(central_llm_core::now_stamp()),
            finished_at: None,
            preview: preview.clone(),
            children: Vec::new(),
        };
        let auto = task.gate() == StepPermit::Auto;
        if !auto {
            step.status = "approval".into();
            commands::emit_step(app, chat_id, assistant_id, &step);
            let reply = commands::wait_approval(app, &step.id).await;
            let choice = match reply {
                ApprovalReply::Allow => ApprovalChoice::Allow,
                ApprovalReply::AllowAll => ApprovalChoice::AllowAll,
                ApprovalReply::Stop | ApprovalReply::Deny => ApprovalChoice::Stop,
            };
            if !task.apply(choice) {
                step.status = "denied".into();
                step.result = Some("Stopped.".into());
                step.finished_at = Some(central_llm_core::now_stamp());
                steps.push(step.clone());
                commands::emit_step(app, chat_id, assistant_id, &step);
                final_text = "Stopped.".into();
                stopped = true;
                log_line(&log_dir, &action, "stopped");
                break;
            }
        }
        set_main_visible(app, false);
        tokio::time::sleep(Duration::from_millis(250)).await;
        let acted = action.clone();
        let geometry = shot.geometry;
        let performed = tokio::task::spawn_blocking(move || perform_action(&acted, &geometry))
            .await
            .unwrap_or_else(|_| Err("The action was interrupted.".into()));
        set_main_visible(app, true);
        let result_text = match performed {
            Ok(text) => text,
            Err(error) => error,
        };
        task.record_executed();
        history.push_str(&format!("{description}: {result_text}\n"));
        log_line(&log_dir, &action, &result_text);
        let _ = std::fs::write(
            log_dir.join(format!("{:02}-action.json", task.steps)),
            action.canonical(),
        );
        step.status = "done".into();
        step.result = Some(result_text);
        step.finished_at = Some(central_llm_core::now_stamp());
        steps.push(step.clone());
        commands::emit_step(app, chat_id, assistant_id, &step);
        final_text = description;
    }
    let _ = std::fs::write(log_dir.join("summary.txt"), &final_text);
    SessionResult {
        text: final_text,
        steps,
        cancelled: stopped && flag.load(Ordering::Relaxed),
        error: None,
    }
}

async fn fetch_props(client: &reqwest::Client, origin: &str) -> Option<String> {
    let url = format!("{}/props", origin.trim_end_matches('/'));
    let response = client.get(url).timeout(Duration::from_secs(5)).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.text().await.ok()
}

fn screenshot_request(
    request: &central_llm_core::CompletionRequest,
    goal: &str,
    history: &str,
    shot: &CapturedScreen,
) -> central_llm_core::CompletionRequest {
    let mut turn = request.clone();
    turn.tools.clear();
    turn.settings.max_tokens = 384;
    let prompt = format!(
        "Request: {goal}\n\nActions so far:\n{history}\nScreenshot size: {w} by {h} pixels. Reply with one JSON action.",
        w = shot.geometry.shot_width,
        h = shot.geometry.shot_height,
    );
    let mut user = OutgoingMessage::text("user", prompt);
    user.images = vec![ImagePart {
        mime: "image/png".into(),
        data_base64: base64::engine::general_purpose::STANDARD.encode(&shot.png),
    }];
    turn.messages = vec![OutgoingMessage::text("system", desktop_instructions()), user];
    turn
}

async fn ask_model(
    client: &reqwest::Client,
    request: &central_llm_core::CompletionRequest,
    key: &str,
    flag: &AtomicBool,
) -> Result<String, String> {
    let halt = AtomicBool::new(false);
    let mut text = String::new();
    let outcome = commands::stream_until_loaded(client, request, key, flag, &halt, |piece| {
        if let StreamPiece::Text(chunk) = piece {
            text.push_str(chunk);
            if central_llm_core::is_repetition_loop(&text) {
                halt.store(true, Ordering::Relaxed);
            }
        }
    })
    .await
    .map_err(|error| error.to_string())?;
    if flag.load(Ordering::Relaxed) {
        return Err("stopped".into());
    }
    if let Some(error) = outcome.error {
        if text.trim().is_empty() {
            return Err(error);
        }
    }
    Ok(text)
}

struct CapturedScreen {
    png: Vec<u8>,
    geometry: CaptureGeometry,
    #[cfg(windows)]
    image: image::RgbaImage,
}

fn session_dir(data_dir: &Path) -> PathBuf {
    let stamp = central_llm_core::now_stamp().replace(':', "-");
    data_dir.join("desktop-log").join(stamp)
}

fn log_line(dir: &Path, action: &DesktopAction, result: &str) {
    let line = format!("{}\t{}\t{}\n", central_llm_core::now_stamp(), action.canonical(), result.replace('\n', " "));
    let path = dir.join("actions.log");
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        use std::io::Write;
        let _ = file.write_all(line.as_bytes());
    }
}

fn own_window(app: &AppHandle) -> Option<WindowRect> {
    let window = app.get_webview_window("main")?;
    let pos = window.outer_position().ok()?;
    let size = window.outer_size().ok()?;
    Some(WindowRect {
        x: pos.x,
        y: pos.y,
        width: size.width as i32,
        height: size.height as i32,
    })
}

fn set_main_visible(app: &AppHandle, visible: bool) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if visible {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    } else {
        let _ = window.hide();
    }
}

fn show_banner(app: &AppHandle) {
    let _ = app.emit("desktop-session", serde_json::json!({ "active": true }));
    if let Some(window) = app.get_webview_window("desktop-banner") {
        let _ = window.show();
        let _ = window.set_always_on_top(true);
        return;
    }
    let built = tauri::WebviewWindowBuilder::new(
        app,
        "desktop-banner",
        tauri::WebviewUrl::App("index.html".into()),
    )
    .title("Desktop control")
    .inner_size(440.0, 56.0)
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .focused(false)
    .initialization_script("window.__desktopBanner = true;")
    .build();
    if let Ok(window) = built {
        if let Ok(Some(monitor)) = window.primary_monitor() {
            let width = monitor.size().width as f64;
            let x = ((width - 440.0) / 2.0).max(8.0);
            let _ = window.set_position(tauri::PhysicalPosition::new(x, 12.0));
        }
    }
}

fn hide_banner(app: &AppHandle) {
    let _ = app.emit("desktop-session", serde_json::json!({ "active": false }));
    if let Some(window) = app.get_webview_window("desktop-banner") {
        let _ = window.hide();
    }
}

fn data_url(png: &[u8]) -> String {
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    )
}

#[cfg(windows)]
fn marked_png(shot: &CapturedScreen, point: Option<(i32, i32)>) -> Vec<u8> {
    let mut image = shot.image.clone();
    if let Some((x, y)) = point {
        paint_mark(&mut image, x, y);
    }
    let (width, height) = central_llm_core::downscale_size(image.width().min(480), image.height());
    let thumb = if image.width() > 480 {
        let height = ((u64::from(image.height()) * 480) / u64::from(image.width())).max(1) as u32;
        image::imageops::resize(&image, 480, height, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let _ = (width, height);
    png_bytes(&thumb).unwrap_or_default()
}

#[cfg(not(windows))]
fn marked_png(_shot: &CapturedScreen, _point: Option<(i32, i32)>) -> Vec<u8> {
    Vec::new()
}

#[cfg(windows)]
fn paint_mark(image: &mut image::RgbaImage, x: i32, y: i32) {
    let radius = 18i32;
    let width = image.width() as i32;
    let height = image.height() as i32;
    let x = x.clamp(0, width.saturating_sub(1));
    let y = y.clamp(0, height.saturating_sub(1));
    for py in (y - radius - 2).max(0)..(y + radius + 3).min(height) {
        for px in (x - radius - 2).max(0)..(x + radius + 3).min(width) {
            let dx = px - x;
            let dy = py - y;
            let dist = dx * dx + dy * dy;
            let ring = (radius - 2) * (radius - 2) <= dist && dist <= (radius + 2) * (radius + 2);
            let cross = (dx.abs() <= 1 && dy.abs() <= radius) || (dy.abs() <= 1 && dx.abs() <= radius);
            if ring || cross {
                image.put_pixel(px as u32, py as u32, image::Rgba([224, 80, 70, 255]));
            }
        }
    }
}

#[cfg(windows)]
fn png_bytes(image: &image::RgbaImage) -> Result<Vec<u8>, String> {
    use std::io::Cursor;
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image.clone())
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

fn capture_primary() -> Result<CapturedScreen, String> {
    #[cfg(windows)]
    {
        capture_primary_windows()
    }
    #[cfg(not(windows))]
    {
        Err("Desktop control runs on Windows.".into())
    }
}

#[cfg(windows)]
fn capture_primary_windows() -> Result<CapturedScreen, String> {
    let monitors = xcap::Monitor::all().map_err(|error| error.to_string())?;
    let primary = monitors
        .into_iter()
        .find(|monitor| monitor.is_primary().unwrap_or(false))
        .ok_or_else(|| "No primary monitor.".to_string())?;
    let origin_x = primary.x().map_err(|error| error.to_string())?;
    let origin_y = primary.y().map_err(|error| error.to_string())?;
    let full = primary.capture_image().map_err(|error| error.to_string())?;
    let (shot_w, shot_h) = central_llm_core::downscale_size(full.width(), full.height());
    let image = if shot_w == full.width() && shot_h == full.height() {
        full.clone()
    } else {
        image::imageops::resize(&full, shot_w, shot_h, image::imageops::FilterType::Triangle)
    };
    let png = png_bytes(&image)?;
    Ok(CapturedScreen {
        png,
        geometry: CaptureGeometry {
            shot_width: image.width(),
            shot_height: image.height(),
            capture_width: full.width(),
            capture_height: full.height(),
            origin_x,
            origin_y,
        },
        image,
    })
}

fn perform_action(action: &DesktopAction, geo: &CaptureGeometry) -> Result<String, String> {
    #[cfg(windows)]
    {
        perform_windows(action, geo)
    }
    #[cfg(not(windows))]
    {
        let _ = (action, geo);
        Err("Desktop control runs on Windows.".into())
    }
}

#[cfg(windows)]
fn perform_windows(action: &DesktopAction, geo: &CaptureGeometry) -> Result<String, String> {
    use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
    match action {
        DesktopAction::Open { target } => {
            launch_target(target)?;
            std::thread::sleep(Duration::from_millis(700));
            Ok(format!("Opened {target}"))
        }
        DesktopAction::Type { text } => {
            release_modifiers();
            type_text(text)?;
            release_modifiers();
            Ok(format!("Typed {text}"))
        }
        DesktopAction::Key { keys, .. } => {
            release_modifiers();
            let parsed: Vec<Key> = keys.iter().map(|key| key_from_name(key)).collect::<Result<_, _>>()?;
            let mut enigo = Enigo::new(&Settings::default()).map_err(|error| error.to_string())?;
            for key in &parsed {
                enigo.key(*key, Direction::Press).map_err(|error| error.to_string())?;
            }
            for key in parsed.iter().rev() {
                enigo.key(*key, Direction::Release).map_err(|error| error.to_string())?;
            }
            release_modifiers();
            Ok(format!("Pressed {}", keys.join("+")))
        }
        DesktopAction::Done { summary } => Ok(summary.clone()),
        DesktopAction::Click { x, y, .. }
        | DesktopAction::DoubleClick { x, y, .. }
        | DesktopAction::RightClick { x, y, .. }
        | DesktopAction::Scroll { x, y, .. } => {
            let (screen_x, screen_y) = map_point(*x as f64, *y as f64, geo);
            let (input_x, input_y) = primary_input_point(screen_x, screen_y, geo);
            let mut enigo = Enigo::new(&Settings::default()).map_err(|error| error.to_string())?;
            enigo
                .move_mouse(input_x, input_y, Coordinate::Abs)
                .map_err(|error| error.to_string())?;
            match action {
                DesktopAction::Click { .. } => {
                    enigo
                        .button(Button::Left, Direction::Click)
                        .map_err(|error| error.to_string())?;
                }
                DesktopAction::DoubleClick { .. } => {
                    enigo
                        .button(Button::Left, Direction::Click)
                        .map_err(|error| error.to_string())?;
                    std::thread::sleep(Duration::from_millis(80));
                    enigo
                        .button(Button::Left, Direction::Click)
                        .map_err(|error| error.to_string())?;
                }
                DesktopAction::RightClick { .. } => {
                    enigo
                        .button(Button::Right, Direction::Click)
                        .map_err(|error| error.to_string())?;
                }
                DesktopAction::Scroll { dy, .. } => {
                    enigo.scroll(-dy, Axis::Vertical).map_err(|error| error.to_string())?;
                }
                _ => {}
            }
            Ok(format!("Acted at screen ({screen_x}, {screen_y})"))
        }
    }
}

#[cfg(windows)]
fn launch_target(target: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    let mut command = if target.eq_ignore_ascii_case("notepad") || target.eq_ignore_ascii_case("notepad.exe") {
        Command::new("notepad.exe")
    } else {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", "", target]);
        command.creation_flags(0x0800_0000);
        command
    };
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Could not open {target}: {error}"))
}

#[cfg(windows)]
fn type_text(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }
    // Win11 Notepad drops keystrokes from SendInput. Paste the whole string.
    paste_text(text)
}

#[cfg(windows)]
fn paste_text(text: &str) -> Result<(), String> {
    let previous = clipboard_text();
    set_clipboard(text)?;
    std::thread::sleep(Duration::from_millis(80));
    chord_ctrl_v();
    std::thread::sleep(Duration::from_millis(400));
    if let Some(saved) = previous {
        let _ = set_clipboard(&saved);
    }
    Ok(())
}

#[cfg(windows)]
fn release_modifiers() {
    for vk in [0x10u16, 0x11, 0x12, 0x5B, 0x5C, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5] {
        release_vk(vk);
    }
}

#[cfg(windows)]
fn tap_vk(vk: u16) {
    send_inputs(&[key_event(vk, 0, false), key_event(vk, 0, true)]);
}

#[cfg(windows)]
fn release_vk(vk: u16) {
    send_inputs(&[key_event(vk, 0, true)]);
}

#[cfg(windows)]
fn chord_ctrl_v() {
    let ctrl = 0x11u16;
    let key_v = u16::from(b'V');
    send_inputs(&[key_event(ctrl, 0, false)]);
    std::thread::sleep(Duration::from_millis(30));
    send_inputs(&[key_event(key_v, 0, false)]);
    std::thread::sleep(Duration::from_millis(30));
    send_inputs(&[key_event(key_v, 0, true)]);
    std::thread::sleep(Duration::from_millis(30));
    send_inputs(&[key_event(ctrl, 0, true)]);
}

#[cfg(windows)]
fn key_event(vk: u16, scan: u16, up: bool) -> windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    };
    let flags = if scan == 0 {
        if up { KEYEVENTF_KEYUP } else { 0 }
    } else if up {
        KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
    } else {
        KEYEVENTF_UNICODE
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

#[cfg(windows)]
fn send_inputs(inputs: &[windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT]) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::SendInput;
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT>() as i32,
        );
    }
}

#[cfg(windows)]
fn set_clipboard(text: &str) -> Result<(), String> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock};
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("Could not open the clipboard.".into());
        }
        EmptyClipboard();
        let memory = GlobalAlloc(0x0002, bytes);
        if memory.is_null() {
            CloseClipboard();
            return Err("Could not allocate clipboard text.".into());
        }
        let ptr = GlobalLock(memory) as *mut u16;
        if ptr.is_null() {
            CloseClipboard();
            return Err("Could not lock clipboard text.".into());
        }
        ptr.copy_from_nonoverlapping(wide.as_ptr(), wide.len());
        GlobalUnlock(memory);
        if SetClipboardData(13, memory).is_null() {
            CloseClipboard();
            return Err("Could not put text on the clipboard.".into());
        }
        CloseClipboard();
    }
    Ok(())
}

#[cfg(windows)]
pub fn click_window(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{mouse_event, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, SetCursorPos};
    unsafe {
        let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return;
        }
        let x = (rect.left + rect.right) / 2;
        let y = rect.top + ((rect.bottom - rect.top) * 2 / 3);
        SetCursorPos(x, y);
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
    }
}

#[cfg(windows)]
fn key_from_name(name: &str) -> Result<enigo::Key, String> {
    use enigo::Key;
    let name = name.trim().to_ascii_lowercase();
    Ok(match name.as_str() {
        "ctrl" | "control" => Key::Control,
        "alt" => Key::Alt,
        "shift" => Key::Shift,
        "win" | "meta" | "super" | "windows" => Key::Meta,
        "enter" | "return" => Key::Return,
        "esc" | "escape" => Key::Escape,
        "tab" => Key::Tab,
        "space" => Key::Space,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "up" => Key::UpArrow,
        "down" => Key::DownArrow,
        "left" => Key::LeftArrow,
        "right" => Key::RightArrow,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "f1" => Key::F1,
        "f2" => Key::F2,
        "f3" => Key::F3,
        "f4" => Key::F4,
        "f5" => Key::F5,
        "f6" => Key::F6,
        "f7" => Key::F7,
        "f8" => Key::F8,
        "f9" => Key::F9,
        "f10" => Key::F10,
        "f11" => Key::F11,
        "f12" => Key::F12,
        other => {
            let mut chars = other.chars();
            let Some(ch) = chars.next() else {
                return Err(format!("Unknown key {other}"));
            };
            if chars.next().is_some() {
                return Err(format!("Unknown key {other}"));
            }
            Key::Unicode(ch)
        }
    })
}

#[cfg(windows)]
fn hotkey_thread() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_ESCAPE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};
    unsafe {
        let ok = RegisterHotKey(
            std::ptr::null_mut(),
            1,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            VK_ESCAPE as u32,
        );
        if ok == 0 {
            return;
        }
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            if message.message == WM_HOTKEY {
                if let Some(app) = DESKTOP_APP.get() {
                    request_stop(app);
                }
            }
        }
    }
}

#[cfg(windows)]
pub fn focus_window(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::System::Threading::AttachThreadInput;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    };
    unsafe {
        let foreground = GetForegroundWindow();
        let foreground_thread = GetWindowThreadProcessId(foreground, std::ptr::null_mut());
        let target_thread = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
        if foreground_thread != 0 && target_thread != 0 {
            AttachThreadInput(foreground_thread, target_thread, 1);
        }
        SetForegroundWindow(hwnd);
        if foreground_thread != 0 && target_thread != 0 {
            AttachThreadInput(foreground_thread, target_thread, 0);
        }
    }
}

#[cfg(windows)]
fn find_notepad() -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
    let class = wide("Notepad");
    unsafe {
        let hwnd = FindWindowW(class.as_ptr(), std::ptr::null());
        if hwnd.is_null() {
            None
        } else {
            Some(hwnd)
        }
    }
}

#[cfg(windows)]
fn notepad_text(hwnd: windows_sys::Win32::Foundation::HWND) -> Option<String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowExW, SendMessageW, WM_GETTEXT, WM_GETTEXTLENGTH};
    let class = wide("Edit");
    unsafe {
        let edit = FindWindowExW(hwnd, std::ptr::null_mut(), class.as_ptr(), std::ptr::null());
        if edit.is_null() {
            return None;
        }
        let len = SendMessageW(edit, WM_GETTEXTLENGTH, 0, 0);
        if len < 0 {
            return None;
        }
        let mut buffer = vec![0u16; (len as usize) + 1];
        SendMessageW(edit, WM_GETTEXT, buffer.len(), buffer.as_mut_ptr() as isize);
        let end = buffer.iter().position(|unit| *unit == 0).unwrap_or(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..end]))
    }
}

#[cfg(windows)]
fn clipboard_text() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(13);
        if handle.is_null() {
            CloseClipboard();
            return None;
        }
        let ptr = GlobalLock(handle) as *const u16;
        if ptr.is_null() {
            CloseClipboard();
            return None;
        }
        let mut len = 0usize;
        while *ptr.add(len) != 0 && len < 4096 {
            len += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
        GlobalUnlock(handle);
        CloseClipboard();
        Some(text)
    }
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(all(windows, test))]
mod e2e {
    use std::path::PathBuf;
    use std::time::Duration;

    use central_llm_core::{
        parse_desktop_action, ApprovalChoice, CaptureGeometry, DesktopAction, DesktopTask, StepPermit,
        SHOT_WIDTH,
    };

    use super::{
        capture_primary, click_window, clipboard_text, find_notepad, focus_window, notepad_text, perform_action,
    };

    #[test]
    fn notepad_hello_uses_the_real_input_path() {
        if std::env::var("DESKTOP_E2E").ok().as_deref() != Some("1") {
            return;
        }
        let dir = std::env::var_os("DESKTOP_E2E_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/desktop-e2e"));
        std::fs::create_dir_all(&dir).expect("e2e folder");
        let geo = CaptureGeometry {
            shot_width: SHOT_WIDTH,
            shot_height: 720,
            capture_width: SHOT_WIDTH,
            capture_height: 720,
            origin_x: 0,
            origin_y: 0,
        };
        let eggs = "Eggs";
        let list = "Shopping list:\n1. Eggs\n2. Butter, milk & bread\n3. Salmon $12.99";
        let mut task = DesktopTask::new(25);
        let open = parse_desktop_action(r#"{"action":"open","target":"notepad"}"#).unwrap();
        let short = DesktopAction::Type { text: eggs.to_string() };
        let typed = DesktopAction::Type { text: list.to_string() };
        let done = parse_desktop_action(r#"{"action":"done","summary":"List written"}"#).unwrap();
        let mut rows = 0u32;
        for action in [&open, &short, &typed, &done] {
            if let central_llm_core::ActionOutcome::Finish { .. } =
                central_llm_core::on_model_action(rows, action)
            {
                assert_eq!(rows, 3, "done must stop after open and the two paste actions");
                break;
            }
            assert_eq!(task.gate(), StepPermit::NeedsApproval);
            assert!(task.apply(ApprovalChoice::Allow));
            if rows == 2 {
                let hwnd = find_notepad().expect("notepad window");
                focus_window(hwnd);
                click_window(hwnd);
                std::thread::sleep(Duration::from_millis(150));
                let select_all = parse_desktop_action(r#"{"action":"key","keys":["ctrl","a"]}"#).unwrap();
                perform_action(&select_all, &geo).expect("select eggs");
                std::thread::sleep(Duration::from_millis(100));
            }
            perform_action(action, &geo).expect("action");
            task.record_executed();
            rows += 1;
            if matches!(action, DesktopAction::Open { .. }) {
                let hwnd = wait_notepad();
                focus_window(hwnd);
                click_window(hwnd);
                std::thread::sleep(Duration::from_millis(400));
            }
            if rows == 2 {
                let shot = capture_primary().expect("eggs screenshot");
                std::fs::write(dir.join("notepad-eggs.png"), &shot.png).expect("write eggs shot");
                let got = read_notepad(&geo);
                assert_eq!(got.trim(), eggs, "short paste was {got:?}");
            }
        }
        assert_eq!(rows, 3);
        let got = read_notepad(&geo);
        let shot = capture_primary().expect("screenshot");
        let file = dir.join("notepad-hello.png");
        std::fs::write(&file, &shot.png).expect("write screenshot");
        assert_eq!(
            got.trim(),
            list,
            "notepad text was {got:?}; screenshot {}",
            file.display()
        );
    }

    fn read_notepad(geo: &CaptureGeometry) -> String {
        let hwnd = find_notepad().expect("notepad window");
        focus_window(hwnd);
        click_window(hwnd);
        std::thread::sleep(Duration::from_millis(150));
        let select_all = parse_desktop_action(r#"{"action":"key","keys":["ctrl","a"]}"#).unwrap();
        let copy = parse_desktop_action(r#"{"action":"key","keys":["ctrl","c"]}"#).unwrap();
        perform_action(&select_all, geo).expect("select");
        std::thread::sleep(Duration::from_millis(80));
        perform_action(&copy, geo).expect("copy");
        std::thread::sleep(Duration::from_millis(200));
        let copied = clipboard_text().unwrap_or_default().replace("\r\n", "\n");
        let direct = notepad_text(hwnd).unwrap_or_default().replace("\r\n", "\n");
        if copied.trim().is_empty() { direct } else { copied }
    }

    fn wait_notepad() -> windows_sys::Win32::Foundation::HWND {
        for _ in 0..40 {
            if let Some(hwnd) = find_notepad() {
                return hwnd;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        panic!("Notepad did not open");
    }
}
