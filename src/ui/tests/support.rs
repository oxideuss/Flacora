//! What the interface tests share: a headless app, its keyed widgets and texts, file dialogs and
//! opened links.

use crate::app::App;
use crate::ui::{answer_file_dialog, file_dialog_open, keymap, kit};
use cpui::Rect;
use cpui_test::{Harness, Role, Setup};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The app showing `scene` with its own font in a window of 1180 × 760.
pub fn harness(scene: fn(&mut App)) -> Harness<App> {
    harness_at(scene, (1180.0, 760.0))
}

/// [`harness`] with a window of `size`, which can be as small as [`MIN_WINDOW`](crate::ui::theme::MIN_WINDOW).
pub fn harness_at(scene: fn(&mut App), size: (f32, f32)) -> Harness<App> {
    // Scenes never touch the user's data folder or the network.
    crate::HEADLESS.store(true, Ordering::Relaxed);
    let mut app = App::default();
    scene(&mut app);
    let mut harness = Harness::with(Setup::new().size(size.0, size.1).fonts(crate::fonts()), app);
    harness.ctx.set_keymap(keymap());
    harness.frame();
    harness
}

/// Draws a frame and returns its keyed widgets. Disabled ones have no key.
pub fn keys(harness: &mut Harness<App>) -> Vec<(String, Rect)> {
    kit::record_keys();
    kit::take_keys();
    harness.frame();
    kit::take_keys()
}

pub fn has_key(harness: &mut Harness<App>, key: &str) -> bool {
    keys(harness).iter().any(|(k, _)| k == key)
}

/// Draws a frame and returns the rectangle of the widget keyed `key`.
pub fn key_rect(harness: &mut Harness<App>, key: &str) -> Rect {
    let keys = keys(harness);
    keys.iter().rev().find(|(k, _)| k == key).unwrap_or_else(|| panic!("no widget keyed {key}")).1
}

/// Draws a frame and returns where the widget keyed `key` is.
pub fn key_center(harness: &mut Harness<App>, key: &str) -> (f32, f32) {
    let rect = key_rect(harness, key);
    (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)
}

pub fn click_key(harness: &mut Harness<App>, key: &str) {
    let at = key_center(harness, key);
    harness.click_at(at);
    harness.advance(Duration::from_millis(500));
}

/// Whether the last frame has a text that contains `text`, those only for screen readers aside:
/// [`kit::say`] puts them far outside the window.
pub fn shows(harness: &Harness<App>, text: &str) -> bool {
    let near = |label: &cpui_test::Element| label.node.bounds().is_none_or(|bounds| bounds.y0 < 5.0e4);
    harness.all(Role::Label).iter().any(|label| near(label) && label.name().is_some_and(|name| name.contains(text)))
}

/// Answers the open file dialog with `paths`, or cancels it with none.
pub fn answer_dialog(harness: &mut Harness<App>, paths: &[PathBuf]) {
    assert!(file_dialog_open(&harness.app), "no file dialog is open");
    answer_file_dialog((!paths.is_empty()).then(|| paths.to_vec()));
    harness.frame();
    harness.frame();
}

/// The links, files and folders opened since the last call. Tests never really open them.
pub fn opened() -> Vec<String> {
    crate::compat::OPENED.with(|opened| std::mem::take(&mut *opened.borrow_mut()))
}

/// The green channel of the pixel at `at`.
pub fn pixel(harness: &Harness<App>, at: (f32, f32)) -> u32 {
    let shot = harness.snapshot();
    shot.pixels[at.1 as usize * shot.width as usize + at.0 as usize] >> 8 & 0xFF
}

/// Polls the Verifier until it is idle.
pub fn finish_check(harness: &mut Harness<App>) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while harness.app.flac_checker.running() || harness.app.flac_checker.redrawing() {
        assert!(std::time::Instant::now() < deadline, "the check never ended");
        harness.app.flac_checker.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    harness.frame();
}

/// Whether Back and Next can be used, which their buttons follow.
pub fn steps(harness: &mut Harness<App>) -> (bool, bool) {
    use crate::app::Step;
    harness.frame();
    (harness.app.can_step(Step::Back), harness.app.can_step(Step::Next))
}

/// The rectangle of the text that contains `text`.
pub fn text_rect(harness: &Harness<App>, text: &str) -> Rect {
    let labels = harness.all(Role::Label);
    labels.iter().find(|label| label.name().is_some_and(|name| name.contains(text))).unwrap_or_else(|| panic!("no text with {text}")).rect()
}
