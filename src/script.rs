//! `--script`: drives the app without a window from a JSON array of timed events, as the Rune
//! build did, and can save the frame at a mark. Widgets are found by the keys the interface
//! records (`ui::kit::mark`).
//!
//! ```json
//! [
//!   {"t": 0.3, "type": "tap", "key": "nav-extensions"},
//!   {"t": 0.5, "drop_files": {"paths": ["squigly.fext"], "at": [600, 400]}},
//!   {"t": 5.5, "type": "tap", "key": "nav-downloads"},
//!   {"t": 6.0, "type": "tap", "key": "url"},
//!   {"t": 6.3, "type": "type", "text": "https://example.com/track/1"},
//!   {"t": 9.0, "type": "tap", "key": "download"},
//!   {"t": 60.0, "type": "mark", "name": "end"}
//! ]
//! ```
//!
//! Script time runs faster than real time (`--speed`, 4 by default) so long downloads fit.

use crate::app::App;
use crate::ui;
use cpui::{Rect, Shortcut};
use cpui_test::{Harness, Role, Setup};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Where a pointer event lands.
#[derive(Debug, Clone)]
enum Target {
    Key(String),
    /// A control's accessible name, such as a dialog's "Save and Exit" button.
    Name(String),
    Point(f32, f32),
}

#[derive(Debug, Clone)]
enum Step {
    Tap { at: Target, secondary: bool, count: u32 },
    Move(Target),
    /// `notches`: a mouse wheel, whose steps ease in, rather than a trackpad.
    Scroll { at: Target, dx: f32, dy: f32, notches: bool },
    Type(String),
    Shortcut(Shortcut),
    /// Files dragged over the window; CPUI reports only that files hover, not which.
    DragFiles { at: Target },
    LeaveFiles,
    DropFiles { paths: Vec<PathBuf>, at: Target },
    FileDialog(Option<Vec<PathBuf>>),
    Mark(String),
}

#[derive(Debug, Clone)]
struct Event {
    t: f64,
    step: Step,
    /// Seconds a tap waits for its widget to appear, pushing later events back.
    wait: f64,
}

/// What `--script` was given on the command line.
pub struct Options {
    pub script: PathBuf,
    pub snap: Option<PathBuf>,
    /// A folder that gets `<mark>.png` at every mark.
    pub marks: Option<PathBuf>,
    /// `mark:<name>`, `end`, or seconds of script time.
    pub at: Option<String>,
    pub size: (f32, f32),
    /// Replaces the theme of the scene or the settings.
    pub theme: Option<crate::store::Theme>,
    pub scale: f32,
    pub scene: Option<String>,
    pub speed: f64,
}

fn target(e: &Value) -> Result<Target, String> {
    if let Some(key) = e["key"].as_str() {
        return Ok(Target::Key(key.to_owned()));
    }
    if let Some(name) = e["name"].as_str() {
        return Ok(Target::Name(name.to_owned()));
    }
    if let (Some(x), Some(y)) = (e["x"].as_f64(), e["y"].as_f64()) {
        return Ok(Target::Point(x as f32, y as f32));
    }
    if let Some(at) = e["at"].as_array()
        && let [x, y] = at.as_slice()
        && let (Some(x), Some(y)) = (x.as_f64(), y.as_f64())
    {
        return Ok(Target::Point(x as f32, y as f32));
    }
    Err(format!("{e} needs \"key\", \"name\", \"x\" and \"y\", or \"at\": [x, y]"))
}

fn paths(spec: &Value, name: &str) -> Result<Vec<PathBuf>, String> {
    let list = spec["paths"].as_array().ok_or_else(|| format!("{name} needs \"paths\": [\"a file\", …]"))?;
    list.iter().map(|p| p.as_str().map(PathBuf::from).ok_or_else(|| format!("{name}: paths are strings"))).collect()
}

/// `cmd+v`, `ctrl-shift-s` or `Enter`: Rune's `+` and `cmd` are read as CPUI's `-` and `mod`.
fn chord(text: &str) -> Result<Shortcut, String> {
    let normal: Vec<String> = text
        .split(['+', '-'])
        .filter(|p| !p.is_empty())
        .map(|p| match p.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "primary" => "mod".to_owned(),
            "control" => "ctrl".to_owned(),
            "option" => "alt".to_owned(),
            "return" => "enter".to_owned(),
            "esc" => "escape".to_owned(),
            other => other.to_owned(),
        })
        .collect();
    Shortcut::parse(&normal.join("-")).ok_or_else(|| format!("unknown key or shortcut {text:?}"))
}

/// A `key` event: `{"name": "Enter", "cmd": true, "shift": false}`.
fn key_event(e: &Value) -> Result<Shortcut, String> {
    let name = e["name"].as_str().ok_or("a \"key\" event needs a \"name\"")?;
    let mut parts: Vec<&str> = Vec::new();
    for (flag, part) in [("cmd", "mod"), ("ctrl", "ctrl"), ("alt", "alt"), ("shift", "shift")] {
        if e[flag].as_bool() == Some(true) {
            parts.push(part);
        }
    }
    parts.push(name);
    chord(&parts.join("-"))
}

fn parse(list: &Value) -> Result<Vec<Event>, String> {
    let items = match list {
        Value::Array(items) => items,
        Value::Object(map) => map.get("events").and_then(Value::as_array).ok_or("a script is an array of events or {\"events\": [...]}")?,
        _ => return Err("a script is an array of events or {\"events\": [...]}".into()),
    };
    let mut out = Vec::new();
    for e in items {
        let t = e["t"].as_f64().unwrap_or(0.0);
        let wait = e["wait"].as_f64().unwrap_or(0.0).max(0.0);
        let mut push = |step| out.push(Event { t, step, wait });
        if let Some(spec) = e.get("drop_files") {
            let at = target(spec)?;
            let paths = paths(spec, "drop_files")?;
            let hover = spec["hover"].as_f64().unwrap_or(0.0).max(0.0);
            push(Step::DragFiles { at: at.clone() });
            out.push(Event { t: t + hover, step: Step::DropFiles { paths, at }, wait });
            continue;
        }
        if let Some(spec) = e.get("drag_files") {
            if spec == "leave" {
                push(Step::LeaveFiles);
            } else {
                paths(spec, "drag_files")?;
                push(Step::DragFiles { at: target(spec)? });
            }
            continue;
        }
        if let Some(text) = e["shortcut"].as_str() {
            push(Step::Shortcut(chord(text)?));
            continue;
        }
        if let Some(paste) = e.get("paste").filter(|p| !p.is_null()) {
            let text = paste.as_str().or_else(|| paste["text"].as_str()).unwrap_or("");
            push(Step::Type(text.to_owned()));
            continue;
        }
        let ty = e["type"].as_str().unwrap_or("tap");
        let secondary = e["button"].as_str() == Some("secondary");
        match ty {
            "tap" | "click" => push(Step::Tap { at: target(e)?, secondary, count: 1 }),
            "double-click" | "double-tap" => push(Step::Tap { at: target(e)?, secondary: false, count: 2 }),
            "triple-click" => push(Step::Tap { at: target(e)?, secondary: false, count: 3 }),
            "secondary-click" => push(Step::Tap { at: target(e)?, secondary: true, count: 1 }),
            "move" | "hover" => push(Step::Move(target(e)?)),
            "scroll" | "wheel" => {
                let d = |k: &str| e[k].as_f64().unwrap_or(0.0) as f32;
                let notches = e["notches"].as_bool().unwrap_or(false);
                push(Step::Scroll { at: target(e)?, dx: d("dx"), dy: d("dy"), notches });
            }
            "type" | "paste" => push(Step::Type(e["text"].as_str().unwrap_or("").to_owned())),
            "key" => push(Step::Shortcut(key_event(e)?)),
            "shortcut" => push(Step::Shortcut(chord(e["chord"].as_str().ok_or("a \"shortcut\" event needs a \"chord\"")?)?)),
            "file-dialog" => {
                let chosen = match (e["path"].as_str(), e.get("paths")) {
                    (Some(path), _) => vec![PathBuf::from(path)],
                    (None, Some(_)) => paths(e, "file-dialog")?,
                    (None, None) => return Err("file-dialog needs a \"path\" or \"paths\" (file-dialog-cancel cancels)".into()),
                };
                push(Step::FileDialog(Some(chosen)));
            }
            "file-dialog-cancel" => push(Step::FileDialog(None)),
            "mark" => {
                let name = e["name"].as_str().filter(|n| !n.is_empty()).ok_or("a mark needs a \"name\"")?;
                push(Step::Mark(name.to_owned()));
            }
            "wait" => {}
            other => return Err(format!("unknown event type {other:?}")),
        }
    }
    out.sort_by(|a, b| a.t.total_cmp(&b.t));
    Ok(out)
}

/// When to save the frame: at a mark, or after a number of seconds of script time.
#[derive(Debug, PartialEq)]
enum When {
    Mark(String),
    Time(f64),
}

impl When {
    /// `--at mark:<name>`, `end`, or seconds. Without one: the mark `end`, else a second after
    /// the last event.
    fn parse(at: Option<&str>, events: &[Event]) -> Result<When, String> {
        let has = |name: &str| events.iter().any(|e| matches!(&e.step, Step::Mark(n) if n == name));
        match at {
            None | Some("end") if has("end") => Ok(When::Mark("end".into())),
            None | Some("end") => Ok(When::Time(events.last().map_or(0.0, |e| e.t) + 1.0)),
            Some(at) => match at.strip_prefix("mark:") {
                Some(name) if has(name) => Ok(When::Mark(name.into())),
                Some(name) => {
                    let names: Vec<&str> = events.iter().filter_map(|e| if let Step::Mark(n) = &e.step { Some(n.as_str()) } else { None }).collect();
                    Err(format!("no mark {name:?}; the script has {names:?}"))
                }
                None => at.parse::<f64>().map(When::Time).map_err(|_| format!("--at takes mark:<name>, end, or seconds, not {at:?}")),
            },
        }
    }
}

struct Run {
    harness: Harness<App>,
    /// The keyed widgets of the last frame.
    keys: BTreeMap<String, Rect>,
    size: (f32, f32),
}

impl Run {
    /// Draws one more frame and reads where its keyed widgets are.
    fn refresh(&mut self) {
        ui::kit::take_keys();
        self.harness.frame();
        self.keys = ui::kit::take_keys().into_iter().collect();
    }

    fn point(&self, at: &Target) -> Result<(f32, f32), String> {
        match at {
            Target::Point(x, y) => Ok((*x, *y)),
            Target::Name(name) => {
                const ROLES: [Role; 8] = [Role::Button, Role::Link, Role::Tab, Role::CheckBox, Role::Switch, Role::ListBoxOption, Role::MenuItem, Role::ComboBox];
                // The last match is drawn last, so it is the one on top, such as a dialog's.
                let found = ROLES.iter().flat_map(|role| self.harness.all(*role)).filter(|el| el.name() == Some(name.as_str())).last();
                found.map(|el| el.center()).ok_or_else(|| format!("{MISSING_NAME} {name:?} on screen"))
            }
            Target::Key(key) => {
                let Some(rect) = self.keys.get(key) else {
                    let shown: Vec<&str> = self.keys.keys().map(String::as_str).collect();
                    return Err(format!("{MISSING_KEY} {key:?} on screen; keys shown: {}", shown.join(", ")));
                };
                let (x, y) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
                if x < 0.0 || y < 0.0 || x > self.size.0 || y > self.size.1 {
                    return Err(format!("the widget {key:?} is outside the window at ({x:.0}, {y:.0})"));
                }
                Ok((x, y))
            }
        }
    }

    fn step(&mut self, step: &Step) -> Result<(), String> {
        // Time passed since the last event, so widgets may have moved, appeared or gone.
        self.refresh();
        match step {
            Step::Tap { at, secondary, count } => {
                let at = self.point(at)?;
                for _ in 0..*count {
                    if *secondary {
                        self.harness.secondary_click_at(at);
                    } else {
                        self.harness.click_at(at);
                    }
                }
            }
            Step::Move(at) => {
                let at = self.point(at)?;
                self.harness.move_to(at);
            }
            Step::Scroll { at, dx, dy, notches } => {
                let at = self.point(at)?;
                self.harness.ctx.input.scroll_notches = *notches;
                self.harness.scroll_at(at, *dx, *dy);
            }
            Step::Type(text) => {
                self.harness.type_text(text);
            }
            Step::Shortcut(shortcut) => {
                self.harness.shortcut(*shortcut);
            }
            Step::DragFiles { at, .. } => {
                let at = self.point(at)?;
                let input = &mut self.harness.ctx.input;
                input.pointer = Some(at);
                input.file_hover = true;
                self.harness.frame();
            }
            Step::LeaveFiles => {
                self.harness.ctx.input.file_hover = false;
                self.harness.frame();
            }
            Step::DropFiles { paths, at } => {
                let at = self.point(at)?;
                let input = &mut self.harness.ctx.input;
                input.pointer = Some(at);
                input.file_hover = false;
                input.dropped = paths.clone();
                self.harness.frame();
            }
            Step::FileDialog(answer) => {
                if !ui::file_dialog_open(&self.harness.app) {
                    return Err("file-dialog: no file dialog is open".into());
                }
                ui::answer_file_dialog(answer.clone());
                self.harness.frame();
            }
            Step::Mark(_) => {}
        }
        self.refresh();
        Ok(())
    }
}

/// Runs `options.script`; saves the frame at `--at` to `--snap`.
pub fn run(options: Options, fonts: cpui::FontSet, keymap: cpui::Keymap, scenes: &[crate::Scene]) -> Result<(), String> {
    let text = std::fs::read_to_string(&options.script).map_err(|e| format!("{}: {e}", options.script.display()))?;
    let json: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", options.script.display()))?;
    let events = parse(&json)?;
    let at = When::parse(options.at.as_deref(), &events)?;
    let mut app = App::default();
    if let Some(scene) = &options.scene {
        let (_, setup) = scenes.iter().find(|(name, _)| name == scene).ok_or_else(|| format!("unknown scene {scene}; see --list-scenes"))?;
        setup(&mut app);
    }
    if let Some(theme) = options.theme {
        app.settings.theme = theme;
    }
    ui::kit::record_keys();
    let setup = Setup::new().size(options.size.0, options.size.1).scale(options.scale).fonts(fonts).motion(true);
    let mut harness = Harness::with(setup, app);
    harness.ctx.set_system_dark(true);
    harness.ctx.set_keymap(keymap);
    let mut run = Run { harness, keys: BTreeMap::new(), size: options.size };
    run.refresh();
    if let Some(dir) = &options.marks {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }

    let started = Instant::now();
    let speed = options.speed.max(0.01);
    let mut now = 0.0_f64;
    // How far a tap that waited for its widget pushed the events after it.
    let mut delay = 0.0_f64;
    let mut waiting_since: Option<f64> = None;
    let mut next = 0;
    let mut saved = false;
    let snap_only = options.snap.is_some() && options.marks.is_none();
    let save = |run: &mut Run, now: f64| -> Result<(), String> {
        if let Some(out) = &options.snap {
            run.refresh();
            crate::save_png(run.harness.snapshot(), out)?;
            eprintln!("saved {} at {now:.1}s", out.display());
        }
        Ok(())
    };
    loop {
        while let Some(event) = events.get(next).filter(|e| e.t + delay <= now) {
            match run.step(&event.step) {
                Ok(()) => {
                    if waiting_since.take().is_some() {
                        delay = now - event.t;
                    }
                    next += 1;
                }
                // Wait for a widget that is not shown yet, as long as the event allows.
                Err(error) if missing(&error) && event.wait > 0.0 => {
                    let since = *waiting_since.get_or_insert(now);
                    if now - since >= event.wait {
                        return Err(format!("at {:.2}s, after waiting {:.0}s: {error}", event.t, event.wait));
                    }
                    break;
                }
                Err(error) => return Err(format!("at {:.2}s: {error}", event.t)),
            }
            if let Step::Mark(name) = &event.step {
                eprintln!("mark {name} at {now:.1}s");
                if let Some(dir) = &options.marks {
                    crate::save_png(run.harness.snapshot(), &dir.join(format!("{name}.png")))?;
                }
                if !saved && matches!(&at, When::Mark(m) if m == name) {
                    saved = true;
                    save(&mut run, now)?;
                }
            }
        }
        if !saved && let When::Time(t) = at && now >= t {
            saved = true;
            save(&mut run, now)?;
        }
        let done = next >= events.len();
        if (snap_only && saved) || (done && (saved || matches!(at, When::Mark(_)))) {
            break;
        }
        // The next moment anything happens; a waiting tap looks again every quarter second.
        let mut until = events.get(next).map_or(f64::INFINITY, |e| e.t + delay);
        if waiting_since.is_some() {
            until = now + 0.25;
        }
        if let When::Time(t) = at && !saved {
            until = until.min(t);
        }
        if !until.is_finite() {
            break;
        }
        // Let script time pass in steps, keeping at most `speed` times real time.
        while now < until {
            let step = (until - now).min(0.05);
            run.harness.advance(Duration::from_secs_f64(step));
            now += step;
            let due = started + Duration::from_secs_f64(now / speed);
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
        }
    }
    if !saved {
        save(&mut run, now)?;
    }
    Ok(())
}

/// Whether `error` says a widget is not on screen, which a waiting event may outlast.
fn missing(error: &str) -> bool {
    error.starts_with(MISSING_KEY) || error.starts_with(MISSING_NAME)
}

const MISSING_KEY: &str = "no enabled widget with key";
const MISSING_NAME: &str = "no control named";

/// Prints the keys a scene shows, for writing scripts.
pub fn list_keys(app: App, size: (f32, f32), fonts: cpui::FontSet, keymap: cpui::Keymap) {
    ui::kit::record_keys();
    let mut harness = Harness::with(Setup::new().size(size.0, size.1).fonts(fonts), app);
    harness.ctx.set_keymap(keymap);
    harness.frame();
    ui::kit::take_keys();
    harness.frame();
    let keys: BTreeMap<String, Rect> = ui::kit::take_keys().into_iter().collect();
    for (key, rect) in keys {
        println!("{key}\t{:.0},{:.0} {:.0}x{:.0}", rect.x, rect.y, rect.w, rect.h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rune_scripts() {
        let json = serde_json::json!([
            {"t": 0.5, "drop_files": {"paths": ["a.fext"], "at": [600, 400], "hover": 0.2}},
            {"t": 6.0, "type": "tap", "key": "url"},
            {"t": 6.3, "type": "type", "text": "https://example.com/1"},
            {"t": 7.0, "shortcut": "cmd+v"},
            {"t": 7.5, "type": "key", "name": "Enter"},
            {"t": 8.0, "type": "file-dialog", "path": "b.fext"},
            {"t": 9.0, "type": "mark", "name": "end"}
        ]);
        let events = parse(&json).unwrap();
        assert_eq!(events.len(), 8);
        assert!(matches!(events[1].step, Step::DropFiles { .. }));
        assert!((events[1].t - 0.7).abs() < 1e-9);
        assert!(matches!(&events[2].step, Step::Tap { at: Target::Key(k), .. } if k == "url"));
        assert_eq!(When::parse(Some("mark:end"), &events).unwrap(), When::Mark("end".into()));
        assert_eq!(When::parse(None, &events).unwrap(), When::Mark("end".into()));
        assert_eq!(When::parse(Some("2.5"), &events).unwrap(), When::Time(2.5));
        assert!(When::parse(Some("mark:missing"), &events).is_err());
    }

    #[test]
    fn a_script_drives_the_app() {
        crate::HEADLESS.store(true, std::sync::atomic::Ordering::Relaxed);
        crate::SCRIPTED.store(true, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("flacora-script-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("script.json");
        let json = r#"[
            {"t": 0.2, "type": "tap", "key": "url"},
            {"t": 0.4, "type": "type", "text": "https://tidal.com/track/1"},
            {"t": 0.8, "type": "tap", "key": "nav-settings"},
            {"t": 1.0, "type": "tap", "key": "settings-nav-about"},
            {"t": 1.5, "type": "tap", "name": "Check for Updates"},
            {"t": 2.0, "type": "mark", "name": "end"}
        ]"#;
        std::fs::write(&script, json).unwrap();
        let out = dir.join("end.png");
        let options = Options { script, snap: Some(out.clone()), marks: None, at: None, size: (1180.0, 760.0), scale: 1.0, theme: None, scene: Some("home".into()), speed: 1000.0 };
        run(options, crate::fonts(), ui::keymap(), crate::SCENES).unwrap();
        assert!(out.exists());
        let missing = dir.join("missing.json");
        std::fs::write(&missing, r#"[{"t": 0.1, "type": "tap", "key": "no-such-key"}]"#).unwrap();
        let options = Options { script: missing, snap: None, marks: None, at: None, size: (1180.0, 760.0), scale: 1.0, theme: None, scene: Some("home".into()), speed: 1000.0 };
        assert!(run(options, crate::fonts(), ui::keymap(), crate::SCENES).unwrap_err().contains("no-such-key"));
        let waiting = dir.join("waiting.json");
        std::fs::write(&waiting, r#"[{"t": 0.1, "type": "tap", "key": "no-such-key", "wait": 0.5}]"#).unwrap();
        let options = Options { script: waiting, snap: None, marks: None, at: None, size: (1180.0, 760.0), scale: 1.0, theme: None, scene: Some("home".into()), speed: 1000.0 };
        assert!(run(options, crate::fonts(), ui::keymap(), crate::SCENES).unwrap_err().contains("after waiting"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unknown_events_fail() {
        assert!(parse(&serde_json::json!([{"type": "teleport"}])).is_err());
        assert!(chord("hyper+x").is_err());
    }
}
