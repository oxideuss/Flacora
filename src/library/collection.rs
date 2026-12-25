//! Local collection indexing, folder import and relinking.
use super::{Entry, Paths, cache_embedded_cover};
use crate::{
    app::{App, Msg},
    runner,
};
use metaflac::Tag;
use crate::compat::{FileDialogOptions, Tx};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Audio {
    pub isrc: String,
    pub duration_ms: u64,
    pub sample_rate: u32,
    pub bits: u8,
    pub album_artist: String,
    pub track: u32,
    pub tracks: u32,
    pub disc: u32,
    pub year: String,
    pub md5: String,
}

fn field(tag: &Tag, key: &str) -> String {
    tag.get_vorbis(key)
        .and_then(|mut v| v.find(|v| !v.trim().is_empty()))
        .unwrap_or_default()
        .trim()
        .to_owned()
}

impl Audio {
    pub fn read(tag: &Tag) -> Option<Self> {
        let info = tag.get_streaminfo()?;
        if info.sample_rate == 0 || info.bits_per_sample == 0 {
            return None;
        }
        let track = field(tag, "TRACKNUMBER");
        let number = |v: &str| {
            v.split('/')
                .next()
                .and_then(|v| v.trim().parse::<u32>().ok())
                .unwrap_or(0)
        };
        let tracks = ["TRACKTOTAL", "TOTALTRACKS"]
            .iter()
            .map(|key| number(&field(tag, key)))
            .find(|v| *v > 0)
            .or_else(|| track.split_once('/').map(|(_, n)| number(n)))
            .unwrap_or_default();
        let mut isrc = field(tag, "ISRC")
            .replace(['-', ' '], "")
            .to_ascii_uppercase();
        if isrc.len() != 12 || !isrc.bytes().all(|c| c.is_ascii_alphanumeric()) {
            isrc.clear();
        }
        Some(Self {
            isrc,
            duration_ms: info.total_samples * 1000 / u64::from(info.sample_rate),
            sample_rate: info.sample_rate,
            bits: info.bits_per_sample,
            album_artist: field(tag, "ALBUMARTIST"),
            track: number(&track),
            tracks,
            disc: number(&field(tag, "DISCNUMBER")),
            year: field(tag, "DATE").chars().take(4).collect(),
            md5: if info.md5.iter().any(|b| *b != 0) {
                info.md5.iter().map(|b| format!("{b:02x}")).collect()
            } else {
                String::new()
            },
        })
    }

    pub fn quality(&self) -> String {
        format!(
            "FLAC {}-bit / {} kHz",
            self.bits,
            self.sample_rate as f64 / 1000.
        )
    }
}

pub fn inspect(paths: &Paths, file: &Path) -> Result<Entry, String> {
    if !file
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("flac"))
        || !file.is_file()
    {
        return Err("Choose a FLAC file.".into());
    }
    let tag = Tag::read_from_path(file).map_err(|_| "Cannot read the FLAC metadata.")?;
    let audio = Audio::read(&tag).ok_or("Invalid FLAC stream information.")?;
    let mut title = field(&tag, "TITLE");
    if title.is_empty() {
        title = file
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
    let path = runner::strip_win_verbatim(file)
        .to_str()
        .ok_or("The file name is not UTF-8.")?
        .to_owned();
    Ok(Entry {
        title,
        artist: field(&tag, "ARTIST"),
        album: field(&tag, "ALBUM"),
        service: "Local".into(),
        quality: audio.quality(),
        audio,
        files: vec![path],
        cover: cache_embedded_cover(paths, &tag).map(|(p, _)| p.to_string_lossy().into_owned()),
        date: crate::jobs::now(),
        ..Default::default()
    })
}

#[derive(Default)]
pub struct Scan {
    pub entries: Vec<Entry>,
    pub skipped: usize,
    pub unreadable: usize,
}

fn scan(paths: &Paths, dir: PathBuf, known: BTreeSet<String>) -> Scan {
    let mut result = Scan::default();
    let mut dirs = vec![dir];
    while let Some(folder) = dirs.pop() {
        let Ok(files) = fs::read_dir(&folder) else {
            result.unreadable += 1;
            continue;
        };
        for item in files {
            let Ok(item) = item else {
                result.unreadable += 1;
                continue;
            };
            let Ok(kind) = item.file_type() else {
                result.unreadable += 1;
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let path = item.path();
            if kind.is_dir() {
                if !item.file_name().to_string_lossy().starts_with(".flacora-") {
                    dirs.push(path);
                }
                continue;
            }
            if !kind.is_file()
                || !path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("flac"))
            {
                continue;
            }
            if known.contains(path.to_string_lossy().as_ref()) {
                result.skipped += 1;
                continue;
            }
            match inspect(paths, &path) {
                Ok(entry) => result.entries.push(entry),
                Err(_) => result.unreadable += 1,
            }
        }
    }
    result.entries.sort_by(|a, b| {
        (&a.album, a.audio.disc, a.audio.track, &a.files).cmp(&(
            &b.album,
            b.audio.disc,
            b.audio.track,
            &b.files,
        ))
    });
    result
}

impl App {
    pub fn pick_scan_folder(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: "Scan Folder for FLAC Files".into(),
            directory: Some(self.settings.output.clone()),
            ..Default::default()
        };
        tx.open_folder(options, |s: &mut App, result, _| match result {
            Ok(Some(folder)) if !s.scanning => {
                s.scanning = true;
                let known = s
                    .history
                    .iter()
                    .filter_map(|e| e.main_file().map(str::to_owned))
                    .collect();
                let paths = s.paths.clone();
                let work = move || Msg::ScanFinished(scan(&paths, folder, known));
                if s.link.is_some() {
                    s.background(work)
                } else {
                    s.apply(work())
                }
            }
            Err(e) => s.error(e.to_string()),
            _ => {}
        })
    }

    pub fn finish_scan(&mut self, mut scan: Scan) {
        self.scanning = false;
        let mut known: BTreeSet<_> = self
            .history
            .iter()
            .filter_map(|e| e.main_file().map(str::to_owned))
            .collect();
        let before = scan.entries.len();
        scan.entries
            .retain(|e| e.main_file().is_some_and(|p| known.insert(p.to_owned())));
        let added = scan.entries.len();
        if added > 0 {
            self.history.splice(..0, scan.entries);
            self.save_history();
            self.load_history_covers();
        }
        self.refresh_library_files();
        let skipped = scan.skipped + before - added;
        let summary = format!("Added {added} Track{} · {skipped} Already in Library", if added == 1 { "" } else { "s" });
        if scan.unreadable > 0 {
            self.warn(format!("{summary} · {} unreadable", scan.unreadable));
        } else {
            self.success(summary);
        }
    }

    pub fn relocate(&mut self, key: (u64, String), tx: &mut Tx) {
        let options = FileDialogOptions {
            title: "Locate Missing FLAC".into(),
            directory: Some(self.settings.output.clone()),
            ..Default::default()
        }
        .filter("FLAC Audio", &["flac"]);
        tx.open_file(options, move |s: &mut App, result, _| match result {
            Ok(Some(file)) => {
                let paths = s.paths.clone();
                let key = key.clone();
                let work = move || Msg::Relocated(key, inspect(&paths, &file).map(Box::new));
                if s.link.is_some() {
                    s.background(work)
                } else {
                    s.apply(work())
                }
            }
            Err(e) => s.error(e.to_string()),
            _ => {}
        })
    }

    pub fn finish_relocation(&mut self, key: (u64, String), result: Result<Box<Entry>, String>) {
        let mut new = match result {
            Ok(e) => *e,
            Err(e) => {
                self.error(e);
                return;
            }
        };
        let Some(index) = self
            .history
            .iter()
            .position(|e| Self::entry_selection_key(e) == key)
        else {
            return;
        };
        if self
            .history
            .iter()
            .any(|e| e.main_file() == new.main_file())
        {
            self.warn("That file is already in the Library.");
            return;
        }
        let old = &self.history[index];
        if !old.audio.isrc.is_empty()
            && !new.audio.isrc.is_empty()
            && old.audio.isrc != new.audio.isrc
        {
            self.warn("This file has a different ISRC. Choose the matching recording.");
            return;
        }
        new.date = old.date;
        new.url.clone_from(&old.url);
        new.source_url.clone_from(&old.source_url);
        new.service.clone_from(&old.service);
        new.extension.clone_from(&old.extension);
        new.favorite = old.favorite;
        if self.library_selected.remove(&key) {
            self.library_selected
                .insert(Self::entry_selection_key(&new));
        }
        self.track_specs.remove(&key.1);
        self.history[index] = new;
        self.save_history();
        self.refresh_library_files();
        self.success("Track location updated.");
    }

    pub fn index_audio(&mut self) {
        let files: Vec<_> = self
            .history
            .iter()
            .filter(|e| e.audio.bits == 0)
            .filter_map(|e| e.flac_file())
            .filter(|p| self.indexing.insert((*p).to_owned()))
            .map(str::to_owned)
            .collect();
        if files.is_empty() {
            return;
        }
        self.background(move || {
            Msg::AudioIndexed(
                files
                    .into_iter()
                    .map(|file| {
                        let audio = Tag::read_from_path(&file)
                            .ok()
                            .and_then(|tag| Audio::read(&tag))
                            .unwrap_or_default();
                        (file, audio)
                    })
                    .collect(),
            )
        });
    }

    pub fn apply_audio_index(&mut self, rows: Vec<(String, Audio)>) {
        let mut changed = false;
        let index: BTreeMap<_, _> = rows.into_iter().collect();
        for entry in &mut self.history {
            if let Some(file) = entry.flac_file()
                && let Some(audio) = index.get(file)
                && audio.bits > 0
                && entry.audio.bits == 0
            {
                entry.audio = audio.clone();
                if entry.quality.is_empty() {
                    entry.quality = audio.quality();
                }
                changed = true;
            }
        }
        if changed {
            self.save_history();
        }
    }
}
