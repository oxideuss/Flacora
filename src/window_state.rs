//! The window's size, kept in `window.json` in the data folder: the next launch opens at the
//! size the user left it, maximized or not. Until the user resizes it, nothing is kept and the
//! window opens at [`DEFAULT`].

use crate::store::Paths;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// The size of a first launch, in logical pixels.
pub const DEFAULT: (f32, f32) = (1024.0, 600.0);
const FILE: &str = "window.json";
/// How long a size has to stay before it is saved, so a resize is written once.
const SETTLE: Duration = Duration::from_millis(800);
/// Larger than any screen; a bigger saved size is taken as damaged.
const MOST: f32 = 16384.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    /// The size when not maximized, in logical pixels.
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
}

impl WindowState {
    /// The kept state, if there is a valid one.
    pub fn load(paths: &Paths) -> Option<WindowState> {
        let text = std::fs::read_to_string(paths.root.join(FILE)).ok()?;
        serde_json::from_str::<WindowState>(&text).ok().filter(WindowState::valid)
    }

    fn valid(&self) -> bool {
        let fits = |v: f32, least: f32| v.is_finite() && (least..=MOST).contains(&v);
        fits(self.width, crate::ui::theme::MIN_WINDOW.0) && fits(self.height, crate::ui::theme::MIN_WINDOW.1)
    }

    fn save(&self, paths: &Paths) -> std::io::Result<()> {
        std::fs::create_dir_all(&paths.root)?;
        let file = paths.root.join(FILE);
        let temp = file.with_extension("json.tmp");
        std::fs::write(&temp, serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(temp, file)
    }
}

/// Follows the window's size frame by frame and keeps it once it settles.
pub struct Memory {
    /// What is on disk, or `None` before the user first resizes.
    kept: Option<WindowState>,
    /// The latest state, and when it last changed.
    seen: WindowState,
    changed: Option<Instant>,
}

impl Memory {
    pub fn new(kept: Option<WindowState>) -> Memory {
        let (width, height) = DEFAULT;
        Memory { kept, seen: kept.unwrap_or(WindowState { width, height, maximized: false }), changed: None }
    }

    /// Notes the window's `size` and whether it is `maximized` at `now`, and keeps the state
    /// once it has settled. Returns how long to wait for that, while a change is settling.
    pub fn track(&mut self, paths: &Paths, size: (f32, f32), maximized: bool, now: Instant) -> Option<Duration> {
        let mut state = WindowState { maximized, ..self.seen };
        // A maximized window keeps the size it returns to; a minimized one reports no size.
        if !maximized && size.0 >= 1.0 && size.1 >= 1.0 {
            (state.width, state.height) = size;
        }
        if state != self.seen {
            self.seen = state;
            self.changed = Some(now);
        }
        let since = self.changed?;
        let wait = SETTLE.saturating_sub(now.duration_since(since));
        if wait.is_zero() {
            self.flush(paths);
            None
        } else {
            Some(wait)
        }
    }

    /// Keeps the latest state now, if it changed.
    pub fn flush(&mut self, paths: &Paths) {
        if self.changed.take().is_some()
            && self.kept != Some(self.seen) && self.seen.valid() && self.seen.save(paths).is_ok() {
            self.kept = Some(self.seen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths { root: dir.path().to_path_buf() };
        (dir, paths)
    }

    #[test]
    fn an_unchanged_first_window_keeps_nothing() {
        let (_dir, paths) = paths();
        let mut memory = Memory::new(WindowState::load(&paths));
        let start = Instant::now();
        assert_eq!(memory.track(&paths, DEFAULT, false, start), None);
        assert_eq!(memory.track(&paths, DEFAULT, false, start + SETTLE * 2), None);
        memory.flush(&paths);
        assert_eq!(WindowState::load(&paths), None);
    }

    #[test]
    fn a_resize_is_kept_once_it_settles() {
        let (_dir, paths) = paths();
        let mut memory = Memory::new(None);
        let start = Instant::now();
        assert!(memory.track(&paths, (1300.0, 800.0), false, start).is_some());
        assert_eq!(WindowState::load(&paths), None, "not while it settles");
        assert_eq!(memory.track(&paths, (1300.0, 800.0), false, start + SETTLE), None);
        assert_eq!(WindowState::load(&paths), Some(WindowState { width: 1300.0, height: 800.0, maximized: false }));
    }

    #[test]
    fn maximizing_keeps_the_size_to_return_to() {
        let (_dir, paths) = paths();
        let kept = WindowState { width: 1200.0, height: 700.0, maximized: false };
        let mut memory = Memory::new(Some(kept));
        memory.track(&paths, (2560.0, 1400.0), true, Instant::now());
        memory.flush(&paths);
        assert_eq!(WindowState::load(&paths), Some(WindowState { maximized: true, ..kept }));
    }

    #[test]
    fn a_damaged_file_is_ignored() {
        let (_dir, paths) = paths();
        std::fs::write(paths.root.join(FILE), r#"{"width": 20, "height": 1e9}"#).unwrap();
        assert_eq!(WindowState::load(&paths), None);
    }
}
