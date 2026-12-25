//! Small types that the application logic uses for UI effects: text fields, deferred window
//! effects (file dialogs, focus, wake-ups), a waker for background threads and decoded images.
//! The interface in `ui/` turns them into CPUI calls; the logic stays free of the toolkit.

use cpui::Bitmap;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
};

use crate::app::App;

/// Wakes the interface from a background thread so it applies what arrived.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Turns a CPUI waker into the callable the logic shares with its threads.
pub fn waker(waker: cpui::Waker) -> Waker {
    Arc::new(move || waker.wake())
}

/// The text of a field and whether it has keyboard focus.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextEdit {
    pub text: String,
    pub focused: bool,
}

impl TextEdit {
    pub fn new(text: impl AsRef<str>) -> TextEdit {
        TextEdit { text: text.as_ref().to_owned(), focused: false }
    }

    pub fn clear(&mut self) {
        self.text.clear();
    }
}

impl std::fmt::Display for TextEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

/// What a file dialog asks for.
#[derive(Clone, Debug, Default)]
pub struct FileDialogOptions {
    pub title: String,
    pub directory: Option<PathBuf>,
    pub file_name: Option<String>,
    pub filters: Vec<(String, Vec<String>)>,
}

impl FileDialogOptions {
    pub fn filter(mut self, name: impl Into<String>, extensions: &[&str]) -> Self {
        self.filters.push((name.into(), extensions.iter().map(|e| (*e).to_owned()).collect()));
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKind {
    OpenFile,
    OpenFiles,
    OpenFolder,
    SaveFile,
}

pub type DialogResult = Result<Option<PathBuf>, String>;
pub type DialogCallback = Box<dyn FnOnce(&mut App, DialogResult, &mut Tx)>;
pub type FilesCallback = Box<dyn FnOnce(&mut App, Vec<PathBuf>)>;

pub enum Effect {
    Dialog(DialogKind, FileDialogOptions, DialogCallback),
    Files(FileDialogOptions, FilesCallback),
    Focus(String),
    CloseWindow,
}

/// Effects asked for during one frame, applied by the interface once the frame's actions ran.
pub struct Tx {
    pub effects: Vec<Effect>,
    /// The earliest clock time at which the interface should run again.
    pub wake: Option<f64>,
}

impl Tx {
    pub fn new() -> Tx {
        Tx { effects: Vec::new(), wake: None }
    }

    pub fn open_file(&mut self, options: FileDialogOptions, done: impl FnOnce(&mut App, DialogResult, &mut Tx) + 'static) {
        self.effects.push(Effect::Dialog(DialogKind::OpenFile, options, Box::new(done)));
    }

    pub fn open_files(&mut self, options: FileDialogOptions, done: impl FnOnce(&mut App, Vec<PathBuf>) + 'static) {
        self.effects.push(Effect::Files(options, Box::new(done)));
    }

    pub fn open_folder(&mut self, options: FileDialogOptions, done: impl FnOnce(&mut App, DialogResult, &mut Tx) + 'static) {
        self.effects.push(Effect::Dialog(DialogKind::OpenFolder, options, Box::new(done)));
    }

    pub fn save_file(&mut self, options: FileDialogOptions, done: impl FnOnce(&mut App, DialogResult, &mut Tx) + 'static) {
        self.effects.push(Effect::Dialog(DialogKind::SaveFile, options, Box::new(done)));
    }

    /// Opens a web page or file with the system's handler.
    pub fn open_url(&mut self, url: &str) -> Result<(), String> {
        open_external(url)
    }

    pub fn wake_at(&mut self, at: f64) {
        self.wake = Some(self.wake.map_or(at, |w| w.min(at)));
    }

    /// Rune distinguished animated and instant updates; CPUI animates by itself.
    pub fn animated(&mut self) {}

    pub fn instant(&mut self) {}

    pub fn focus_when_shown(&mut self, key: impl Into<String>, _select: bool) {
        self.effects.push(Effect::Focus(key.into()));
    }

    pub fn close_window(&mut self) {
        self.effects.push(Effect::CloseWindow);
    }
}

#[cfg(test)]
thread_local! {
    /// What a test would have opened.
    pub static OPENED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Tests open nothing.
#[cfg(test)]
use open as _;

#[cfg(test)]
pub fn open_external(target: &str) -> Result<(), String> {
    OPENED.with(|opened| opened.borrow_mut().push(target.to_owned()));
    Ok(())
}

/// Opens a URL, file or folder with the system's default program.
#[cfg(not(test))]
pub fn open_external(target: &str) -> Result<(), String> {
    if std::env::var_os("FLACORA_NO_OPEN").is_some() {
        return Ok(());
    }
    open::that_detached(target).map_err(|e| e.to_string())
}

enum Slot {
    Loading,
    Ready(Bitmap),
    Failed(String),
}

struct Shared {
    slot: Mutex<Slot>,
}

/// An image decoded on a background thread.
#[derive(Clone)]
pub struct Image(Arc<Shared>);

impl Image {
    fn pending() -> Image {
        Image(Arc::new(Shared { slot: Mutex::new(Slot::Loading) }))
    }

    fn finish(&self, result: Result<Bitmap, String>) {
        if let Ok(mut slot) = self.0.slot.lock() {
            *slot = match result {
                Ok(bitmap) => Slot::Ready(bitmap),
                Err(error) => Slot::Failed(error),
            };
        }
    }

    pub fn bitmap(&self) -> Option<Bitmap> {
        match &*self.0.slot.lock().ok()? {
            Slot::Ready(bitmap) => Some(bitmap.clone()),
            _ => None,
        }
    }

    pub fn error(&self) -> Option<String> {
        match &*self.0.slot.lock().ok()? {
            Slot::Failed(error) => Some(error.clone()),
            _ => None,
        }
    }
}

/// Largest side kept for covers and artwork; enough for the largest cover at 2× scale.
const MAX_SIDE: u32 = 640;

/// Decodes images off the interface thread and wakes it when one is ready.
#[derive(Clone)]
pub struct ImageCache {
    waker: Option<Waker>,
}

impl ImageCache {
    pub fn new(waker: Waker) -> ImageCache {
        // Scenes are drawn in one go, so they decode before the first frame.
        ImageCache { waker: (!crate::headless()).then_some(waker) }
    }

    fn spawn(&self, work: impl FnOnce() -> Result<Bitmap, String> + Send + 'static) -> Image {
        let image = Image::pending();
        match &self.waker {
            Some(waker) => {
                let (out, waker) = (image.clone(), waker.clone());
                thread::spawn(move || {
                    out.finish(work());
                    waker();
                });
            }
            None => image.finish(work()),
        }
        image
    }

    pub fn load(&self, bytes: impl Into<Vec<u8>>) -> Image {
        let bytes = bytes.into();
        self.spawn(move || decode(&bytes))
    }

    /// Renders an SVG at `size` logical pixels and `scale` physical pixels each.
    pub fn svg(&self, bytes: &'static [u8], size: f32, scale: f32) -> Image {
        self.spawn(move || render_svg(bytes, (size * scale).round() as u32))
    }
}

pub fn decode(bytes: &[u8]) -> Result<Bitmap, String> {
    let image = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let image = if image.width().max(image.height()) > MAX_SIDE {
        image.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let rgba = image.into_rgba8();
    let (w, h) = rgba.dimensions();
    Bitmap::from_rgba(w, h, rgba.into_raw()).ok_or_else(|| "invalid image size".to_owned())
}

/// Renders an SVG document into a square bitmap `side` pixels wide.
pub fn render_svg(bytes: &[u8], side: u32) -> Result<Bitmap, String> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default()).map_err(|e| e.to_string())?;
    let side = side.max(1);
    let mut pixmap = tiny_skia::Pixmap::new(side, side).ok_or("invalid SVG size")?;
    let size = tree.size();
    let scale = side as f32 / size.width().max(size.height());
    let (dx, dy) = ((side as f32 - size.width() * scale) / 2.0, (side as f32 - size.height() * scale) / 2.0);
    resvg::render(&tree, tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, dx, dy), &mut pixmap.as_mut());
    Bitmap::from_rgba(side, side, unpremultiply(pixmap.take())).ok_or_else(|| "invalid SVG size".to_owned())
}

/// tiny-skia keeps premultiplied pixels; CPUI bitmaps are straight RGBA.
pub fn unpremultiply(mut rgba: Vec<u8>) -> Vec<u8> {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((u16::from(*c) * 255 + u16::from(a) / 2) / u16::from(a)).min(255) as u8;
            }
        }
    }
    rgba
}
