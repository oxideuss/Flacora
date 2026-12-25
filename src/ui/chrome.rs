//! The window's own title bar, as Winc draws it: the system title bar is off (Windows and
//! Linux) and the top bar carries minimize, maximize (restore) and close buttons, 28 px square,
//! 2 px apart. Under the pointer a button takes the hover fill and its icon the text colour;
//! close turns the error colour with a white icon. On Linux the buttons follow GNOME's
//! `button-layout` (which end, which order); elsewhere, and when it can't be read, all three
//! sit at the right. macOS keeps its own traffic lights inside the content.

use super::icons::Lucide;
use super::{kit, theme};
use cpui::{Color, CursorIcon, Ui};
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

/// Size of a window button (Winc's `BUTTON`).
pub const BUTTON: f32 = 28.0;
/// Space between window buttons (Winc's `BUTTON_GAP`).
pub const BUTTON_GAP: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Minimize,
    Maximize,
    Close,
}

/// Which window buttons sit at each end of the top bar, left to right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub left: Vec<Control>,
    pub right: Vec<Control>,
}

impl Default for Layout {
    fn default() -> Layout {
        Layout { left: Vec::new(), right: vec![Control::Minimize, Control::Maximize, Control::Close] }
    }
}

/// The layout in a GNOME `button-layout` value such as `appmenu:minimize,maximize,close`:
/// buttons before the colon go left, after it right. Other entries (`appmenu`, `spacer`, `icon`)
/// are skipped. `None` without a colon or any known button.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub fn layout_of(text: &str) -> Option<Layout> {
    let text = text.trim().trim_matches('\'');
    let (left, right) = text.split_once(':')?;
    let mut layout = Layout { left: Vec::new(), right: Vec::new() };
    let mut seen = Vec::new();
    for (names, side) in [(left, &mut layout.left), (right, &mut layout.right)] {
        for name in names.split(',') {
            let control = match name.trim() {
                "minimize" => Control::Minimize,
                "maximize" => Control::Maximize,
                "close" => Control::Close,
                _ => continue,
            };
            if !seen.contains(&control) {
                seen.push(control);
                side.push(control);
            }
        }
    }
    (!seen.is_empty()).then_some(layout)
}

/// The desktop's button layout, read once on a background thread so the first frame does not wait.
/// Tests keep the default, whatever the machine running them has set.
pub fn layout() -> Layout {
    #[cfg(all(unix, not(target_os = "macos"), not(test)))]
    {
        use std::sync::OnceLock;
        static READ: OnceLock<std::sync::Mutex<Option<Layout>>> = OnceLock::new();
        let cell = READ.get_or_init(|| {
            std::thread::spawn(|| {
                let found = std::process::Command::new("gsettings")
                    .args(["get", "org.gnome.desktop.wm.preferences", "button-layout"])
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .and_then(|o| layout_of(&String::from_utf8_lossy(&o.stdout)));
                if let (Some(found), Some(cell)) = (found, READ.get())
                    && let Ok(mut slot) = cell.lock()
                {
                    *slot = Some(found);
                }
            });
            std::sync::Mutex::new(None)
        });
        if let Some(found) = cell.lock().ok().and_then(|l| l.clone()) {
            return found;
        }
    }
    Layout::default()
}

// Winc's window icons: lines 1.25 px wide, minimize 10 px long, maximize a 10 px square, close
// 9 px across. Drawn at 16 px, where a view-box unit is 2/3 px.
const MINIMIZE: Lucide = Lucide::new("window-minimize", r#"<path stroke-width="1.875" d="M4.5 12h15"/>"#);
const MAXIMIZE: Lucide = Lucide::new("window-maximize", r#"<path stroke-width="1.875" stroke-linecap="square" stroke-linejoin="miter" d="M4.5 4.5h15v15h-15z"/>"#);
const RESTORE: Lucide = Lucide::new(
    "window-restore",
    r#"<path stroke-width="1.875" stroke-linecap="square" stroke-linejoin="miter" d="M4.5 7.5h12v12h-12z"/><path stroke-width="1.875" stroke-linecap="square" stroke-linejoin="miter" d="M7.5 7.5v-3h12v12h-3"/>"#,
);
const CLOSE: Lucide = Lucide::new("window-close", r#"<path stroke-width="1.875" d="M5.25 5.25l13.5 13.5M18.75 5.25l-13.5 13.5"/>"#);
const ICON: f32 = 16.0;

thread_local! {
    /// The buttons under the pointer at the last frame, which colour their icons.
    static HOVERED: RefCell<Vec<Control>> = const { RefCell::new(Vec::new()) };
    /// Where a minimize stands, to repaint the window once it returns.
    static MINIMIZING: Cell<Minimizing> = const { Cell::new(Minimizing::Idle) };
    /// Whether this thread listens for its windows' minimizes.
    static WATCHING: Cell<bool> = const { Cell::new(false) };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Minimizing {
    Idle,
    /// Asked for at this time; a frame can still draw before the window goes, and a window
    /// restored at once can return before any frame sees it minimized.
    Asked(Instant),
    /// Seen minimized. No frame draws until the window returns.
    Gone,
}

/// Draws one end's window buttons and acts on their clicks.
pub fn buttons(ui: &mut Ui<'_>, controls: &[Control]) {
    if !WATCHING.replace(true) {
        watch_minimizes();
    }
    match MINIMIZING.get() {
        Minimizing::Idle => {}
        _ if window_minimized() => MINIMIZING.set(Minimizing::Gone),
        Minimizing::Gone => {
            repaint_whole_window();
            MINIMIZING.set(Minimizing::Idle);
        }
        Minimizing::Asked(at) => {
            // Until a frame sees the window minimized, draw every frame whole; give up after a
            // second, as by then a minimize that happened has been seen.
            repaint_whole_window();
            if at.elapsed() > Duration::from_secs(1) {
                MINIMIZING.set(Minimizing::Idle);
            }
        }
    }
    if controls.is_empty() {
        return;
    }
    ui.row().gap(BUTTON_GAP).items_center().children(|ui| {
        for &control in controls {
            button(ui, control);
        }
    });
}

fn button(ui: &mut Ui<'_>, control: Control) {
    let p = kit::pal();
    let maximized = ui.window_maximized();
    let (key, glyph, label) = match control {
        Control::Minimize => ("window-minimize", MINIMIZE, "Minimize"),
        Control::Maximize if maximized => ("window-maximize", RESTORE, "Restore"),
        Control::Maximize => ("window-maximize", MAXIMIZE, "Maximize"),
        Control::Close => ("window-close", CLOSE, "Close"),
    };
    let close = control == Control::Close;
    let hovered = HOVERED.with(|h| h.borrow().contains(&control));
    let color = match (close, hovered) {
        (true, true) => Color::hex(0xFFFFFF),
        (_, true) => p.text,
        _ => p.text_muted,
    };
    let bitmap = super::icons::sized(ui, glyph, color, ICON);
    let response = kit::keyed(ui, key, |ui| {
        ui.row()
            .size(BUTTON, BUTTON)
            .rounded(theme::RADIUS_ROW)
            .center()
            .hover(|s| s.bg(if close { p.error } else { p.press }))
            .children_with_response(|ui| {
                ui.image(&bitmap).size(ICON, ICON).alt(label);
            })
            .1
    });
    let now = response.hovered();
    if now != hovered {
        HOVERED.with(|h| {
            let mut h = h.borrow_mut();
            h.retain(|c| *c != control);
            if now {
                h.push(control);
            }
        });
        ui.request_repaint();
    }
    if now {
        ui.set_cursor(CursorIcon::Default);
    }
    if response.clicked() {
        match control {
            Control::Minimize => {
                if cfg!(windows) {
                    MINIMIZING.set(Minimizing::Asked(Instant::now()));
                }
                ui.minimize_window();
            }
            Control::Maximize => ui.set_window_maximized(!maximized),
            Control::Close => ui.request_close(),
        }
    }
}

/// Calls `visit` with each visible window of the calling (UI) thread.
#[cfg(windows)]
fn each_window(mut visit: impl FnMut(windows_sys::Win32::Foundation::HWND)) {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, TRUE};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, IsWindowVisible};

    unsafe extern "system" fn next(window: HWND, visit: LPARAM) -> BOOL {
        // SAFETY: `visit` is the closure below, alive for the whole enumeration; the window
        // comes from the system's list of this thread's windows.
        unsafe {
            if IsWindowVisible(window) != 0 {
                (*(visit as *mut &mut dyn FnMut(HWND)))(window);
            }
        }
        TRUE
    }
    let mut visit: &mut dyn FnMut(HWND) = &mut visit;
    // SAFETY: the callback gets a pointer to `visit` and runs before this returns.
    unsafe {
        EnumThreadWindows(GetCurrentThreadId(), Some(next), &mut visit as *mut _ as LPARAM);
    }
}

/// Marks every minimize of this thread's windows (taskbar, Win+Down, the minimize button), so
/// the first frame after the window returns is drawn whole. Frames can miss the minimize: a
/// window restored at once never draws while minimized.
#[cfg(windows)]
fn watch_minimizes() {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
    use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EVENT_SYSTEM_MINIMIZESTART, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT};

    unsafe extern "system" fn minimized(_: HWINEVENTHOOK, _: u32, _: HWND, object: i32, _: i32, _: u32, _: u32) {
        if object == OBJID_WINDOW {
            MINIMIZING.set(Minimizing::Gone);
        }
    }
    // SAFETY: an out-of-context hook calls back on this (UI) thread from its message loop, and
    // lives as long as the thread.
    unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_MINIMIZESTART,
            EVENT_SYSTEM_MINIMIZESTART,
            std::ptr::null_mut(),
            Some(minimized),
            GetCurrentProcessId(),
            GetCurrentThreadId(),
            WINEVENT_OUTOFCONTEXT,
        );
    }
}

#[cfg(not(windows))]
fn watch_minimizes() {}

/// Whether the app's window is minimized now, which CPUI only learns from a later event.
#[cfg(windows)]
fn window_minimized() -> bool {
    let mut minimized = false;
    // SAFETY: the window is a live window of this thread.
    each_window(|window| minimized |= unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsIconic(window) } != 0);
    minimized
}

#[cfg(not(windows))]
fn window_minimized() -> bool {
    false
}

/// Marks the app's windows for a full repaint. Windows drops a minimized window's pixels, but
/// CPUI (19c602d) keeps its damage tracking across the minimize, as the size does not change:
/// after a minimize, the hover fade on restore drew only the button and left the rest
/// black. CPUI's Windows presenter draws the whole frame while the system marks the window for
/// repainting, which this sets before the frame presents.
#[cfg(windows)]
fn repaint_whole_window() {
    // SAFETY: the window is a live window of this thread; a null rectangle marks all of it.
    each_window(|window| unsafe {
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(window, std::ptr::null(), 0);
    });
}

#[cfg(not(windows))]
fn repaint_whole_window() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_gnome_button_layouts() {
        use Control::*;
        assert_eq!(layout_of("'appmenu:minimize,maximize,close'\n"), Some(Layout::default()));
        assert_eq!(layout_of("close,minimize,maximize:"), Some(Layout { left: vec![Close, Minimize, Maximize], right: vec![] }));
        assert_eq!(layout_of("close:close"), Some(Layout { left: vec![Close], right: vec![] }));
        assert_eq!(layout_of("appmenu:"), None);
        assert_eq!(layout_of("minimize,close"), None);
    }
}
