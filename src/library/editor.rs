//! FLAC tag, artwork and ReplayGain operations for the Library.
use super::{Entry, MAX_COVER, Paths, collection::inspect};
use crate::{
    app::{App, Msg},
    flac_checker, store,
};
use ebur128::EbuR128;
use metaflac::{
    Tag,
    block::{Picture, PictureType},
};
use rune::{FileDialogOptions, TextEdit, Tx};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};

pub const FIELDS: [(&str, &str); 10] = [
    ("TITLE", "Title"),
    ("ARTIST", "Artist"),
    ("ALBUM", "Album"),
    ("ALBUMARTIST", "Album Artist"),
    ("DATE", "Date"),
    ("GENRE", "Genre"),
    ("TRACKNUMBER", "Track"),
    ("DISCNUMBER", "Disc"),
    ("TRACKTOTAL", "Total Tracks"),
    ("ISRC", "ISRC"),
];

#[derive(Default)]
pub struct Editor {
    pub files: Vec<String>,
    pub original: Vec<String>,
    pub draft: Vec<TextEdit>,
    pub art: Option<Art>,
    pub old_cover: Option<String>,
    pub loading: bool,
    pub saving: bool,
    pub tab: usize,
    pub album_gain: bool,
}

#[derive(Clone)]
pub struct Art {
    pub key: String,
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
}

pub enum Event {
    Loaded(Result<(Vec<String>, Option<Art>), String>),
    Cover(Result<Art, String>),
    Exported(Result<PathBuf, String>),
    Written(Vec<String>, Vec<Entry>, Vec<String>),
}

impl Art {
    fn decode(bytes: Vec<u8>) -> Result<Self, String> {
        use image::ImageFormat;
        if bytes.len() as u64 > MAX_COVER {
            return Err("Cover art must be 10 MiB or smaller.".into());
        }
        let mime = match image::guess_format(&bytes) {
            Ok(ImageFormat::Jpeg) => "image/jpeg",
            Ok(ImageFormat::Png) => "image/png",
            Ok(ImageFormat::WebP) => "image/webp",
            _ => return Err("Choose a JPEG, PNG or WebP image.".into()),
        };
        let (width, height) = image::ImageReader::new(Cursor::new(&bytes))
            .with_guessed_format()
            .map_err(|e| e.to_string())?
            .into_dimensions()
            .map_err(|e| e.to_string())?;
        if u64::from(width) * u64::from(height) > 32_000_000 {
            return Err("The cover is larger than 32 megapixels.".into());
        }
        image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
        use sha2::Digest;
        Ok(Self {
            key: format!("preview-{:x}", sha2::Sha256::digest(&bytes)),
            bytes,
            mime,
            width,
            height,
        })
    }
    fn read(file: &Path) -> Result<Self, String> {
        let mut bytes = Vec::new();
        fs::File::open(file)
            .map_err(|e| e.to_string())?
            .take(MAX_COVER + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        Self::decode(bytes)
    }
    fn apply(&self, tag: &mut Tag) {
        tag.remove_picture_type(PictureType::CoverFront);
        let mut pic = Picture::new();
        pic.picture_type = PictureType::CoverFront;
        pic.mime_type = self.mime.into();
        pic.width = self.width;
        pic.height = self.height;
        pic.data = self.bytes.clone();
        tag.push_block(metaflac::Block::Picture(pic));
    }
    pub fn extension(&self) -> &'static str {
        match self.mime {
            "image/png" => "png",
            "image/webp" => "webp",
            _ => "jpg",
        }
    }
    fn export(&self, output: &Path, folder: bool) -> Result<PathBuf, String> {
        let mut bytes = Vec::new();
        if folder && self.mime != "image/jpeg" {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95)
                .encode_image(
                    &image::load_from_memory(&self.bytes)
                        .map_err(|e| e.to_string())?
                        .to_rgb8(),
                )
                .map_err(|e| e.to_string())?;
        } else {
            bytes.clone_from(&self.bytes);
        }
        if folder {
            let mut temp =
                tempfile::NamedTempFile::new_in(output.parent().ok_or("Missing folder")?)
                    .map_err(|e| e.to_string())?;
            temp.write_all(&bytes).map_err(|e| e.to_string())?;
            temp.persist_noclobber(output)
                .map_err(|e| format!("Could not create cover.jpg: {}", e.error))?;
        } else {
            if output
                .extension()
                .is_none_or(|ext| !ext.eq_ignore_ascii_case(self.extension()))
            {
                return Err(format!(
                    "Use a .{} file to extract this image.",
                    self.extension()
                ));
            }
            store::write_atomic(output, &bytes)?;
        }
        Ok(output.into())
    }
}

fn read_fields(files: &[String]) -> Result<(Vec<String>, Option<Art>), String> {
    let mut common: Option<Vec<String>> = None;
    let mut artwork = None;
    for file in files {
        let tag = Tag::read_from_path(file).map_err(|e| e.to_string())?;
        let values: Vec<_> = FIELDS
            .iter()
            .map(|(k, _)| {
                tag.get_vorbis(k)
                    .map(|v| v.collect::<Vec<_>>().join("; "))
                    .unwrap_or_default()
            })
            .collect();
        if let Some(old) = &mut common {
            for (prev, next) in old.iter_mut().zip(values) {
                if *prev != next {
                    prev.clear();
                }
            }
        } else {
            if let Some(pic) = tag
                .pictures()
                .find(|pic| pic.picture_type == PictureType::CoverFront)
                .or_else(|| tag.pictures().next())
            {
                artwork = Art::decode(pic.data.clone()).ok();
            }
            common = Some(values);
        }
    }
    Ok((common.ok_or("No selected files")?, artwork))
}

type Changes = BTreeMap<&'static str, String>;

fn gains(files: &[String], album: bool) -> Result<Vec<Changes>, String> {
    let mut groups = BTreeMap::<(String, String), Vec<usize>>::new();
    let mut meters = Vec::new();
    let mut peaks = Vec::new();
    let mut changes = Vec::new();
    for (i, file) in files.iter().enumerate() {
        let meter = flac_checker::loudness(Path::new(file))?;
        let loudness = meter.loudness_global().map_err(|e| e.to_string())?;
        if !loudness.is_finite() {
            return Err("A silent or very short track cannot be measured.".into());
        }
        let mut peak = 0_f64;
        for c in 0..meter.channels() {
            peak = peak.max(meter.sample_peak(c).map_err(|e| e.to_string())?);
        }
        let mut values = Changes::new();
        values.insert(
            "REPLAYGAIN_TRACK_GAIN",
            format!("{:+.2} dB", -18. - loudness),
        );
        values.insert("REPLAYGAIN_TRACK_PEAK", format!("{peak:.8}"));
        if album {
            let tag = Tag::read_from_path(file).map_err(|e| e.to_string())?;
            let field = |k| {
                tag.get_vorbis(k)
                    .and_then(|mut v| v.next())
                    .unwrap_or_default()
                    .trim()
                    .to_lowercase()
            };
            let mut artist = field("ALBUMARTIST");
            if artist.is_empty() {
                artist = field("ARTIST");
            }
            let name = field("ALBUM");
            if name.is_empty() {
                return Err("Album Gain needs an Album tag on every selected track.".into());
            }
            groups.entry((artist, name)).or_default().push(i);
        }
        peaks.push(peak);
        meters.push(meter);
        changes.push(values);
    }
    for indices in groups.values() {
        let loudness = EbuR128::loudness_global_multiple(indices.iter().map(|i| &meters[*i]))
            .map_err(|e| e.to_string())?;
        let peak = indices.iter().map(|i| peaks[*i]).fold(0_f64, f64::max);
        for &i in indices {
            changes[i].insert(
                "REPLAYGAIN_ALBUM_GAIN",
                format!("{:+.2} dB", -18. - loudness),
            );
            changes[i].insert("REPLAYGAIN_ALBUM_PEAK", format!("{peak:.8}"));
        }
    }
    Ok(changes)
}

fn write(
    paths: &Paths,
    files: Vec<String>,
    values: Changes,
    art: Option<Art>,
    gain: Option<bool>,
) -> Event {
    let updates = match gain {
        Some(album) => match gains(&files, album) {
            Ok(updates) => updates,
            Err(e) => return Event::Written(files, vec![], vec![e]),
        },
        None => vec![values; files.len()],
    };
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    for (file, changes) in files.iter().zip(updates) {
        let path = Path::new(file);
        let result = super::tags::update_tag(path, None, |tag| {
            for (key, value) in changes {
                if value.is_empty() {
                    tag.remove_vorbis(key);
                } else {
                    tag.set_vorbis(key, vec![value]);
                }
            }
            if let Some(cover) = &art {
                cover.apply(tag);
            }
            Ok(true)
        })
        .map_err(|e| e.to_string())
        .and_then(|_| inspect(paths, path));
        match result {
            Ok(entry) => entries.push(entry),
            Err(e) => errors.push(format!(
                "{}: {e}",
                path.file_name().unwrap_or_default().to_string_lossy()
            )),
        }
    }
    Event::Written(files, entries, errors)
}

impl App {
    fn edit_work(&mut self, work: impl FnOnce() -> Event + Send + 'static) {
        if self.link.is_some() {
            self.background(move || Msg::Editor(Box::new(work())))
        } else {
            self.on_edit_event(work());
        }
    }
    pub fn edit_tracks(&mut self, index: Option<usize>) {
        let files: Vec<_> = self
            .history
            .iter()
            .enumerate()
            .filter(|(i, e)| {
                index.map_or_else(
                    || self.library_selected.contains(&App::entry_selection_key(e)),
                    |idx| idx == *i,
                ) && !self.entry_is_missing(e)
            })
            .filter_map(|(_, e)| e.flac_file().map(str::to_owned))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if files.is_empty() {
            self.warn("Select one or more available FLAC files.");
            return;
        }
        self.editor = Editor {
            files: files.clone(),
            loading: true,
            ..Default::default()
        };
        self.edit_work(move || Event::Loaded(read_fields(&files)));
    }
    pub fn pick_art(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: "Choose Cover Art".into(),
            ..Default::default()
        }
        .filter("Cover Art", &["jpg", "jpeg", "png", "webp"]);
        tx.open_file(options, |s: &mut App, result, _| match result {
            Ok(Some(path)) => {
                s.editor.loading = true;
                s.edit_work(move || Event::Cover(Art::read(&path)));
            }
            Err(e) => s.error(e.to_string()),
            _ => {}
        });
    }
    pub fn extract_art(&mut self, tx: &mut Tx) {
        let Some(art) = self.editor.art.as_ref() else {
            return;
        };
        let ext = art.extension();
        let options = FileDialogOptions {
            title: "Extract Cover Art".into(),
            file_name: Some(format!("cover.{ext}")),
            ..Default::default()
        }
        .filter("Cover Art", &[ext]);
        tx.save_file(options, |s: &mut App, result, _| match result {
            Ok(Some(path)) => s.export_art(Some(path)),
            Err(e) => s.error(e.to_string()),
            _ => {}
        });
    }
    pub fn export_art(&mut self, path: Option<PathBuf>) {
        let Some(art) = self.editor.art.clone() else {
            return;
        };
        let folder = path.is_none();
        let Some(dest) = path.or_else(|| {
            Some(
                Path::new(self.editor.files.first()?)
                    .parent()?
                    .join("cover.jpg"),
            )
        }) else {
            return;
        };
        self.edit_work(move || Event::Exported(art.export(&dest, folder)));
    }
    pub fn apply_edits(&mut self) {
        if self.editor.saving || self.editor.loading {
            return;
        }
        let files = self.editor.files.clone();
        let mut fields = Changes::new();
        for ((key, _), (original, draft)) in FIELDS
            .iter()
            .zip(self.editor.original.iter().zip(&self.editor.draft))
        {
            if original != &draft.text {
                let value = draft.text.trim();
                if value.len() > 8192 || value.contains('\0') {
                    self.warn("Invalid or oversized tag value.");
                    return;
                }
                if files.len() == 1 || !value.is_empty() {
                    fields.insert(*key, value.to_owned());
                }
            }
        }
        let gain = (self.editor.tab == 2).then_some(self.editor.album_gain);
        let art = self
            .editor
            .art
            .as_ref()
            .filter(|art| Some(&art.key) != self.editor.old_cover.as_ref())
            .cloned();
        if gain.is_none() && fields.is_empty() && art.is_none() {
            self.warn("No changes to save.");
            return;
        }
        if files.iter().any(|file| {
            self.pending_writes.contains(Path::new(file))
                || self
                    .jobs
                    .iter()
                    .any(|j| j.is_running() && j.lookup_file.as_deref() == Some(Path::new(file)))
        }) {
            self.warn("A selected file is being updated. Try again when it finishes.");
            return;
        }
        self.pending_writes.extend(files.iter().map(PathBuf::from));
        self.editor.saving = true;
        let paths = self.paths.clone();
        self.edit_work(move || write(&paths, files, fields, art, gain));
    }

    pub fn on_edit_event(&mut self, event: Event) {
        match event {
            Event::Loaded(result) => {
                self.editor.loading = false;
                match result {
                    Ok((values, art)) => {
                        self.editor.draft = values.iter().map(TextEdit::new).collect();
                        self.editor.original = values;
                        self.editor.old_cover = art.as_ref().map(|a| a.key.clone());
                        if let Some(art) = art {
                            self.on_edit_event(Event::Cover(Ok(art)));
                        }
                    }
                    Err(e) => {
                        self.editor = Default::default();
                        self.error(format!("Could not open tags: {e}"));
                    }
                }
            }
            Event::Cover(result) => {
                self.editor.loading = false;
                match result {
                    Ok(art) => {
                        self.load_image(art.key.clone(), art.bytes.clone());
                        self.editor.art = Some(art);
                    }
                    Err(e) => self.error(e),
                }
            }
            Event::Exported(result) => match result {
                Ok(p) => self.success(format!("Exported {}", p.display())),
                Err(e) => self.error(e),
            },
            Event::Written(files, entries, errors) => {
                for file in files {
                    self.pending_writes.remove(Path::new(&file));
                    self.refresh_track_specs(file);
                }
                let count = entries.len();
                let mut by_path: BTreeMap<_, _> = entries
                    .into_iter()
                    .map(|e| (e.files[0].clone(), e))
                    .collect();
                for old in &mut self.history {
                    if let Some(update) = old.flac_file().and_then(|p| by_path.remove(p)) {
                        old.title = update.title;
                        old.artist = update.artist;
                        old.album = update.album;
                        old.audio = update.audio;
                        old.quality = update.quality;
                        old.cover = update.cover;
                    }
                }
                self.editor.saving = false;
                if count > 0 {
                    self.save_history();
                    self.load_history_covers();
                    self.refresh_library_files();
                    self.editor = Default::default();
                    self.success(format!(
                        "Updated {count} FLAC file{}.",
                        if count == 1 { "" } else { "s" }
                    ));
                }
                if let Some(error) = errors.first() {
                    self.error(format!("Could not update all tracks: {error}"));
                }
                self.pump();
            }
        }
    }
}
