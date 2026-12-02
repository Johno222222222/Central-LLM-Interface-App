//! Desktop control decisions that do not touch the screen.
//!
//! The Windows shell captures, clicks, and types. This module parses the
//! model's one action, maps screenshot pixels onto the real monitor, and
//! keeps the approval rules: each action asks, "allow all" lasts for this
//! message only, and Stop or the step cap ends the task.

use serde_json::{json, Value};

use crate::{ProviderId, RepeatDecision, RepeatGuard};

pub const CANT_SEE_SCREEN: &str =
    "This model can't see the screen. Load a vision model (e.g. Gemma 3 with its mmproj).";
pub const STOPPED_WITHOUT_ACTING: &str = "The model stopped without doing anything";
pub const DEFAULT_STEP_CAP: u32 = 25;
pub const SHOT_WIDTH: u32 = 1280;
pub const ALREADY_ACTED: &str =
    "You already did this action. Choose a different one, or reply with done.";

#[derive(Debug, Clone, PartialEq)]
pub enum DesktopAction {
    Click { x: i32, y: i32, label: String },
    DoubleClick { x: i32, y: i32, label: String },
    RightClick { x: i32, y: i32, label: String },
    Type { text: String },
    Key { keys: Vec<String>, label: String },
    Scroll { x: i32, y: i32, dy: i32, label: String },
    Open { target: String },
    Done { summary: String },
}

impl DesktopAction {
    pub fn describe(&self) -> String {
        match self {
            Self::Click { x, y, label } => pointed("Click", label, *x, *y),
            Self::DoubleClick { x, y, label } => pointed("Double-click", label, *x, *y),
            Self::RightClick { x, y, label } => pointed("Right-click", label, *x, *y),
            Self::Type { text } => format!("Type \"{text}\""),
            Self::Key { keys, label } => {
                let combo = keys.join("+");
                if label.is_empty() {
                    format!("Press {combo}")
                } else {
                    format!("Press {combo} ({label})")
                }
            }
            Self::Scroll { x, y, label, .. } => {
                if label.is_empty() {
                    format!("Scroll at ({x}, {y})")
                } else {
                    format!("Scroll \"{label}\" at ({x}, {y})")
                }
            }
            Self::Open { target } => format!("Open {target}"),
            Self::Done { summary } => summary.clone(),
        }
    }

    /// Stable text for the repeat guard.
    pub fn canonical(&self) -> String {
        match self {
            Self::Click { x, y, label } => json!({"action":"click","x":x,"y":y,"label":label}).to_string(),
            Self::DoubleClick { x, y, label } => {
                json!({"action":"double_click","x":x,"y":y,"label":label}).to_string()
            }
            Self::RightClick { x, y, label } => {
                json!({"action":"right_click","x":x,"y":y,"label":label}).to_string()
            }
            Self::Type { text } => json!({"action":"type","text":text}).to_string(),
            Self::Key { keys, label } => json!({"action":"key","keys":keys,"label":label}).to_string(),
            Self::Scroll { x, y, dy, label } => {
                json!({"action":"scroll","x":x,"y":y,"dy":dy,"label":label}).to_string()
            }
            Self::Open { target } => json!({"action":"open","target":target}).to_string(),
            Self::Done { summary } => json!({"action":"done","summary":summary}).to_string(),
        }
    }

    pub fn point(&self) -> Option<(i32, i32)> {
        match self {
            Self::Click { x, y, .. }
            | Self::DoubleClick { x, y, .. }
            | Self::RightClick { x, y, .. }
            | Self::Scroll { x, y, .. } => Some((*x, *y)),
            _ => None,
        }
    }
}

fn pointed(kind: &str, label: &str, x: i32, y: i32) -> String {
    let name = if label.trim().is_empty() { "the target" } else { label.trim() };
    format!("{kind} \"{name}\" at ({x}, {y})")
}

/// Screenshot pixels and the monitor they came from, in the same coordinate
/// space Windows uses for input. `capture_*` is the full monitor image before
/// it was scaled down to about 1280 wide. `origin_*` is that monitor's top
/// left on the virtual screen, so a second monitor does not get primary clicks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureGeometry {
    pub shot_width: u32,
    pub shot_height: u32,
    pub capture_width: u32,
    pub capture_height: u32,
    pub origin_x: i32,
    pub origin_y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub fn downscale_size(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 || width <= SHOT_WIDTH {
        return (width.max(1), height.max(1));
    }
    let scaled = (u64::from(height) * u64::from(SHOT_WIDTH) / u64::from(width)).max(1) as u32;
    (SHOT_WIDTH, scaled)
}

/// SendInput absolute moves, as enigo sends them, use the primary monitor's
/// own top left as (0, 0). Virtual-screen points subtract that origin.
pub fn primary_input_point(screen_x: i32, screen_y: i32, geo: &CaptureGeometry) -> (i32, i32) {
    let max_x = geo.capture_width.saturating_sub(1) as i32;
    let max_y = geo.capture_height.saturating_sub(1) as i32;
    (
        (screen_x - geo.origin_x).clamp(0, max_x),
        (screen_y - geo.origin_y).clamp(0, max_y),
    )
}

pub fn map_point(x: f64, y: f64, geo: &CaptureGeometry) -> (i32, i32) {
    let shot_w = geo.shot_width.max(1) as f64;
    let shot_h = geo.shot_height.max(1) as f64;
    let x = x.clamp(0.0, shot_w);
    let y = y.clamp(0.0, shot_h);
    let screen_x = geo.origin_x as f64 + (x / shot_w) * geo.capture_width.max(1) as f64;
    let screen_y = geo.origin_y as f64 + (y / shot_h) * geo.capture_height.max(1) as f64;
    (screen_x.round() as i32, screen_y.round() as i32)
}

pub fn point_in_rect(x: i32, y: i32, rect: WindowRect) -> bool {
    x >= rect.x && y >= rect.y && x < rect.x.saturating_add(rect.width) && y < rect.y.saturating_add(rect.height)
}

pub fn action_hits_own_window(action: &DesktopAction, geo: &CaptureGeometry, own: WindowRect) -> bool {
    let Some((x, y)) = action.point() else {
        return false;
    };
    let (screen_x, screen_y) = map_point(x as f64, y as f64, geo);
    point_in_rect(screen_x, screen_y, own)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalReply {
    Allow,
    Deny,
    AllowAll,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalChoice {
    Allow,
    AllowAll,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepPermit {
    NeedsApproval,
    Auto,
    CapReached,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopTask {
    pub allow_all: bool,
    pub stopped: bool,
    pub steps: u32,
    pub cap: u32,
}

impl DesktopTask {
    pub fn new(cap: u32) -> Self {
        Self {
            allow_all: false,
            stopped: false,
            steps: 0,
            cap: cap.clamp(1, 100),
        }
    }

    /// The next user message starts a new task. Allow-all does not carry over.
    pub fn reset_for_new_message(&mut self) {
        self.allow_all = false;
        self.stopped = false;
        self.steps = 0;
    }

    pub fn gate(&self) -> StepPermit {
        if self.stopped {
            StepPermit::Stopped
        } else if self.steps >= self.cap {
            StepPermit::CapReached
        } else if self.allow_all {
            StepPermit::Auto
        } else {
            StepPermit::NeedsApproval
        }
    }

    /// Returns whether the action may run.
    pub fn apply(&mut self, choice: ApprovalChoice) -> bool {
        match choice {
            ApprovalChoice::Allow => true,
            ApprovalChoice::AllowAll => {
                self.allow_all = true;
                true
            }
            ApprovalChoice::Stop => {
                self.stopped = true;
                false
            }
        }
    }

    pub fn record_executed(&mut self) {
        self.steps = self.steps.saturating_add(1);
    }
}

pub fn parse_desktop_action(text: &str) -> Result<DesktopAction, String> {
    let raw = first_json_object(text).ok_or_else(|| {
        "Reply with one JSON action, such as {\"action\":\"click\",\"x\":0,\"y\":0,\"label\":\"Save\"}.".to_string()
    })?;
    let value: Value = serde_json::from_str(raw).map_err(|_| "That action was not valid JSON.".to_string())?;
    let kind = value
        .get("action")
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
        .replace('-', "_");
    match kind.as_str() {
        "click" | "left_click" => Ok(DesktopAction::Click {
            x: coord(&value, "x")?,
            y: coord(&value, "y")?,
            label: label_of(&value),
        }),
        "double_click" | "doubleclick" => Ok(DesktopAction::DoubleClick {
            x: coord(&value, "x")?,
            y: coord(&value, "y")?,
            label: label_of(&value),
        }),
        "right_click" | "rightclick" | "context_click" => Ok(DesktopAction::RightClick {
            x: coord(&value, "x")?,
            y: coord(&value, "y")?,
            label: label_of(&value),
        }),
        "type" | "write" => {
            let text = value
                .get("text")
                .and_then(|item| item.as_str())
                .unwrap_or("")
                .to_string();
            if text.is_empty() {
                return Err("A type action needs text.".into());
            }
            Ok(DesktopAction::Type { text })
        }
        "key" | "hotkey" | "press" => {
            let keys = keys_of(&value)?;
            Ok(DesktopAction::Key {
                label: label_of(&value),
                keys,
            })
        }
        "scroll" => Ok(DesktopAction::Scroll {
            x: coord(&value, "x").unwrap_or(0),
            y: coord(&value, "y").unwrap_or(0),
            dy: value
                .get("dy")
                .or_else(|| value.get("amount"))
                .and_then(json_i32)
                .unwrap_or(-3),
            label: label_of(&value),
        }),
        "open" | "launch" => {
            let target = value
                .get("target")
                .or_else(|| value.get("app"))
                .or_else(|| value.get("path"))
                .and_then(|item| item.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if target.is_empty() {
                return Err("An open action needs a target.".into());
            }
            Ok(DesktopAction::Open { target })
        }
        "done" | "finish" | "stop" => Ok(DesktopAction::Done {
            summary: value
                .get("summary")
                .or_else(|| value.get("text"))
                .and_then(|item| item.as_str())
                .unwrap_or("Done")
                .trim()
                .to_string(),
        }),
        _ => Err("Use click, double_click, right_click, type, key, scroll, open, or done.".into()),
    }
}

pub fn consider_repeat(guard: &mut RepeatGuard, action: &DesktopAction) -> RepeatDecision {
    if matches!(action, DesktopAction::Done { .. }) {
        return RepeatDecision::Run;
    }
    guard.decide("desktop", &action.canonical())
}

/// What the desktop loop should do with one parsed action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionOutcome {
    /// Run it after approval. A `done` action never reaches this.
    Execute,
    /// End the task now. No further model turns, and no row when nothing ran.
    Finish { message: String },
}

pub fn on_model_action(executed: u32, action: &DesktopAction) -> ActionOutcome {
    match action {
        DesktopAction::Done { .. } => ActionOutcome::Finish {
            message: if executed == 0 {
                STOPPED_WITHOUT_ACTING.to_string()
            } else {
                action.describe()
            },
        },
        _ => ActionOutcome::Execute,
    }
}

/// `props` is the body of llama-server `GET /props`, when the server answered.
/// A running server that reports no vision is refused even if an mmproj file
/// sits next to the GGUF, because that file is not the model that is loaded.
pub fn local_can_drive_desktop(props: Option<&str>, has_mmproj: bool) -> Result<(), String> {
    if let Some(body) = props {
        if let Some(sees) = props_accept_images(body) {
            return if sees {
                Ok(())
            } else {
                Err(CANT_SEE_SCREEN.into())
            };
        }
    }
    if has_mmproj {
        Ok(())
    } else {
        Err(CANT_SEE_SCREEN.into())
    }
}

pub fn props_accept_images(body: &str) -> Option<bool> {
    let value: Value = serde_json::from_str(body).ok()?;
    let modalities = value.get("modalities")?;
    if let Some(flag) = modalities.get("vision").and_then(|item| item.as_bool()) {
        return Some(flag);
    }
    let list = modalities.as_array()?;
    Some(list.iter().filter_map(|item| item.as_str()).any(|item| {
        let lower = item.to_ascii_lowercase();
        lower == "image" || lower == "vision" || lower.contains("image")
    }))
}

pub fn desktop_can_see(provider: ProviderId, model_name: &str, has_mmproj: bool) -> Result<(), String> {
    match provider {
        ProviderId::Local => local_can_drive_desktop(None, has_mmproj),
        ProviderId::Ollama => {
            let normalized = model_name.replace(':', "-");
            if crate::looks_like_vision(model_name) || crate::looks_like_vision(&normalized) {
                Ok(())
            } else {
                Err("This Ollama model can't see the screen. Pick a vision model, or a cloud model that accepts images.".into())
            }
        }
        _ => Ok(()),
    }
}

pub fn desktop_instructions() -> &'static str {
    "Desktop control is on. You see one screenshot of the primary monitor. Reply with exactly one JSON object and no other text. Coordinates are pixels in that screenshot, origin at the top left. Take one action, then wait for the next screenshot. Say done when the request is finished. Actions: {\"action\":\"click\",\"x\":0,\"y\":0,\"label\":\"Save\"} {\"action\":\"double_click\",\"x\":0,\"y\":0,\"label\":\"icon\"} {\"action\":\"right_click\",\"x\":0,\"y\":0,\"label\":\"menu\"} {\"action\":\"type\",\"text\":\"hello\"} {\"action\":\"key\",\"keys\":[\"ctrl\",\"s\"],\"label\":\"Save\"} {\"action\":\"scroll\",\"x\":0,\"y\":0,\"dy\":-3} {\"action\":\"open\",\"target\":\"notepad\"} {\"action\":\"done\",\"summary\":\"what you finished\"}. Positive dy scrolls up."
}

fn first_json_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let tail = &text[start..];
    let end = matching_brace(tail)?;
    Some(&tail[..=end])
}

fn matching_brace(text: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escape = false;
    for (index, ch) in text.char_indices() {
        if in_string {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn coord(value: &Value, key: &str) -> Result<i32, String> {
    value
        .get(key)
        .and_then(json_i32)
        .ok_or_else(|| format!("The action needs a {key} coordinate."))
}

fn json_i32(value: &Value) -> Option<i32> {
    value
        .as_i64()
        .or_else(|| value.as_f64().map(|number| number.round() as i64))
        .and_then(|number| i32::try_from(number).ok())
}

fn label_of(value: &Value) -> String {
    value
        .get("label")
        .or_else(|| value.get("name"))
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn keys_of(value: &Value) -> Result<Vec<String>, String> {
    if let Some(list) = value.get("keys").and_then(|item| item.as_array()) {
        let keys: Vec<String> = list
            .iter()
            .filter_map(|item| item.as_str())
            .map(|item| item.trim().to_ascii_lowercase())
            .filter(|item| !item.is_empty())
            .collect();
        if keys.is_empty() {
            return Err("A key action needs keys.".into());
        }
        return Ok(keys);
    }
    if let Some(text) = value.get("keys").or_else(|| value.get("key")).and_then(|item| item.as_str()) {
        let keys: Vec<String> = text
            .split('+')
            .map(|item| item.trim().to_ascii_lowercase())
            .filter(|item| !item.is_empty())
            .collect();
        if !keys.is_empty() {
            return Ok(keys);
        }
    }
    Err("A key action needs keys, such as [\"ctrl\",\"s\"].".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn primary() -> CaptureGeometry {
        CaptureGeometry {
            shot_width: 1280,
            shot_height: 720,
            capture_width: 1920,
            capture_height: 1080,
            origin_x: 0,
            origin_y: 0,
        }
    }

    #[test]
    fn screenshot_point_maps_onto_the_primary_monitor() {
        let (x, y) = map_point(812.0, 440.0, &primary());
        assert_eq!((x, y), (1218, 660));
        let (edge_x, edge_y) = map_point(1280.0, 720.0, &primary());
        assert_eq!((edge_x, edge_y), (1920, 1080));
    }

    #[test]
    fn a_second_monitor_keeps_its_origin_and_points_stay_inside_the_shot() {
        let geo = CaptureGeometry {
            shot_width: 1280,
            shot_height: 720,
            capture_width: 2560,
            capture_height: 1440,
            origin_x: 1920,
            origin_y: 0,
        };
        let (screen_x, screen_y) = map_point(640.0, 360.0, &geo);
        assert_eq!((screen_x, screen_y), (3200, 720));
        assert_eq!(primary_input_point(screen_x, screen_y, &geo), (1280, 720));
        assert_eq!(map_point(-40.0, 900.0, &geo), (1920, 1440));
        assert_eq!(downscale_size(2560, 1440), (1280, 720));
        assert_eq!(downscale_size(800, 600), (800, 600));
    }

    #[test]
    fn a_click_on_this_app_is_detected_before_it_is_sent() {
        let own = WindowRect { x: 1000, y: 400, width: 400, height: 300 };
        let click = parse_desktop_action(r#"{"action":"click","x":812,"y":440,"label":"Save"}"#).unwrap();
        assert!(action_hits_own_window(&click, &primary(), own));
        let outside = parse_desktop_action(r#"{"action":"click","x":10,"y":10,"label":"Start"}"#).unwrap();
        assert!(!action_hits_own_window(&outside, &primary(), own));
        let typed = parse_desktop_action(r#"{"action":"type","text":"hello"}"#).unwrap();
        assert!(!action_hits_own_window(&typed, &primary(), own));
    }

    #[test]
    fn each_workflow_action_parses_from_a_fenced_reply() {
        let click = parse_desktop_action(
            "I will click Save.\n```json\n{\"action\":\"click\",\"x\":812,\"y\":440,\"label\":\"Save\"}\n```",
        )
        .unwrap();
        assert_eq!(click.describe(), "Click \"Save\" at (812, 440)");
        assert_eq!(
            parse_desktop_action(r#"{"action":"double_click","x":12,"y":40,"label":"Notepad"}"#)
                .unwrap()
                .describe(),
            "Double-click \"Notepad\" at (12, 40)"
        );
        assert_eq!(
            parse_desktop_action(r#"{"action":"right_click","x":4,"y":9,"name":"menu"}"#)
                .unwrap()
                .describe(),
            "Right-click \"menu\" at (4, 9)"
        );
        assert_eq!(
            parse_desktop_action(r#"{"action":"type","text":"hello"}"#).unwrap().describe(),
            "Type \"hello\""
        );
        assert_eq!(
            parse_desktop_action(r#"{"action":"key","keys":"ctrl+s","label":"Save"}"#)
                .unwrap()
                .describe(),
            "Press ctrl+s (Save)"
        );
        assert!(matches!(
            parse_desktop_action(r#"{"action":"scroll","x":20,"y":30,"dy":-3}"#).unwrap(),
            DesktopAction::Scroll { dy: -3, .. }
        ));
        assert_eq!(
            parse_desktop_action(r#"{"action":"open","target":"notepad"}"#).unwrap().describe(),
            "Open notepad"
        );
        assert_eq!(
            parse_desktop_action(r#"{"action":"done","summary":"Typed hello in Notepad"}"#)
                .unwrap()
                .describe(),
            "Typed hello in Notepad"
        );
        assert!(parse_desktop_action("no action here").is_err());
    }

    #[test]
    fn allow_all_lasts_for_this_task_only_and_stop_ends_it() {
        let mut task = DesktopTask::new(25);
        assert_eq!(task.gate(), StepPermit::NeedsApproval);
        assert!(task.apply(ApprovalChoice::Allow));
        assert!(!task.allow_all);
        task.record_executed();
        assert!(task.apply(ApprovalChoice::AllowAll));
        assert_eq!(task.gate(), StepPermit::Auto);
        task.record_executed();
        task.reset_for_new_message();
        assert!(!task.allow_all);
        assert_eq!(task.steps, 0);
        assert_eq!(task.gate(), StepPermit::NeedsApproval);
        assert!(!task.apply(ApprovalChoice::Stop));
        assert_eq!(task.gate(), StepPermit::Stopped);
    }

    #[test]
    fn the_step_cap_stops_the_task_at_the_configured_limit() {
        let mut task = DesktopTask::new(25);
        for _ in 0..25 {
            assert_ne!(task.gate(), StepPermit::CapReached);
            task.record_executed();
        }
        assert_eq!(task.steps, 25);
        assert_eq!(task.gate(), StepPermit::CapReached);
        assert_eq!(DesktopTask::new(0).cap, 1);
        assert_eq!(DesktopTask::new(500).cap, 100);
    }

    #[test]
    fn a_repeated_action_is_refused_and_the_third_repeat_stops() {
        let click = parse_desktop_action(r#"{"action":"click","x":812,"y":440,"label":"Save"}"#).unwrap();
        let mut guard = RepeatGuard::default();
        assert_eq!(consider_repeat(&mut guard, &click), RepeatDecision::Run);
        assert_eq!(consider_repeat(&mut guard, &click), RepeatDecision::AlreadySeen);
        assert_eq!(consider_repeat(&mut guard, &click), RepeatDecision::AlreadySeen);
        assert_eq!(consider_repeat(&mut guard, &click), RepeatDecision::StopTools);
    }

    #[test]
    fn a_scripted_notepad_task_runs_open_then_type_then_done() {
        let script = [
            r#"{"action":"open","target":"notepad"}"#,
            r#"{"action":"type","text":"hello"}"#,
            r#"{"action":"done","summary":"Typed hello in Notepad"}"#,
        ];
        let mut task = DesktopTask::new(25);
        let mut guard = RepeatGuard::default();
        let mut ran = Vec::new();
        for raw in script {
            let action = parse_desktop_action(raw).unwrap();
            if matches!(action, DesktopAction::Done { .. }) {
                ran.push(action.describe());
                break;
            }
            assert_eq!(task.gate(), StepPermit::NeedsApproval);
            assert_eq!(consider_repeat(&mut guard, &action), RepeatDecision::Run);
            assert!(task.apply(ApprovalChoice::Allow));
            task.record_executed();
            ran.push(action.describe());
        }
        assert_eq!(ran, vec!["Open notepad".to_string(), "Type \"hello\"".to_string(), "Typed hello in Notepad".to_string()]);
        assert_eq!(task.steps, 2);
        assert_eq!(task.gate(), StepPermit::NeedsApproval);
    }

    #[test]
    fn local_text_models_cannot_start_desktop_control() {
        let err = desktop_can_see(ProviderId::Local, "llama-3-8b.Q4_K_M.gguf", false).unwrap_err();
        assert!(err.contains("can't see the screen"));
        assert!(desktop_can_see(ProviderId::Local, "gemma-4-12B.Q4_K_M.gguf", true).is_ok());
        assert!(desktop_can_see(ProviderId::Ollama, "llava:7b", false).is_ok());
        assert!(desktop_can_see(ProviderId::Ollama, "gemma4:12b", false).is_err());
        assert!(desktop_can_see(ProviderId::Openai, "gpt-4o", false).is_ok());
        let blind = r#"{"modalities":{"vision":false}}"#;
        let seeing = r#"{"modalities":{"vision":true}}"#;
        assert!(local_can_drive_desktop(Some(blind), true).unwrap_err().contains("Gemma 3"));
        assert!(local_can_drive_desktop(Some(seeing), false).is_ok());
        assert!(local_can_drive_desktop(None, false).is_err());
        assert!(props_accept_images(r#"{"modalities":["text","image"]}"#) == Some(true));
    }

    #[test]
    fn a_done_action_ends_the_task_and_the_first_one_is_not_a_row() {
        let done = parse_desktop_action(r#"{"action":"done","summary":"List written"}"#).unwrap();
        match on_model_action(0, &done) {
            ActionOutcome::Finish { message } => assert_eq!(message, STOPPED_WITHOUT_ACTING),
            ActionOutcome::Execute => panic!("done must not run"),
        }
        let typed = parse_desktop_action(r#"{"action":"type","text":"eggs"}"#).unwrap();
        assert_eq!(typed.describe(), "Type \"eggs\"");
        assert!(matches!(on_model_action(0, &typed), ActionOutcome::Execute));
        match on_model_action(1, &done) {
            ActionOutcome::Finish { message } => assert_eq!(message, "List written"),
            ActionOutcome::Execute => panic!("done must stop"),
        }
    }

    #[test]
    fn a_gemma3_vl_file_pairs_with_its_mmproj_and_gemma4_does_not() {
        let model = "gemma-3-12b-it-vl-Deepseek-v3.1-Heretic-Uncensored-Thinking-Q4_K_M.gguf".to_string();
        let projector = "gemma-3-12b-it-vl-Deepseek-v3.1-Heretic-Uncensored-Thinking.mmproj-Q8_0.gguf".to_string();
        let gemma4 = "gemma-4-12B-agentic-fable5-composer2.5-v2-3.5x-tau2.Q4_K_M.gguf".to_string();
        assert_eq!(
            crate::pair_mmproj(&model, &[projector.clone()]).as_deref(),
            Some(projector.as_str())
        );
        let wrong = crate::pair_mmproj(&gemma4, &[projector.clone()]);
        assert!(wrong.is_none(), "gemma 4 paired with {wrong:?}");
    }
}
