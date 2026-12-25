//! Optional naming and folder organization for completed downloads.

use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempDir};
pub mod template;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Layout {
    pub filename: Filename,
    pub folders: Folders,
    pub template: String,
    /// Put the tracks of an album with several discs into `CD1`, `CD2`… below its folder.
    pub disc_folders: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Filename {
    #[default]
    ExtensionDefault,
    ArtistTitle,
    TitleArtist,
    Title,
    NumberedArtistTitle,
    Custom,
}

impl Filename {
    pub const ALL: [Self; 6] = [
        Self::ExtensionDefault,
        Self::ArtistTitle,
        Self::TitleArtist,
        Self::Title,
        Self::NumberedArtistTitle,
        Self::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ExtensionDefault => "Keep Original",
            Self::ArtistTitle => "Artist - Title",
            Self::TitleArtist => "Title - Artist",
            Self::Title => "Title Only",
            Self::NumberedArtistTitle => "01.Artist - Title",
            Self::Custom => "Custom Template",
        }
    }

    pub fn stem(self, original: &str, artist: &str, title: &str, track: Option<u32>) -> String {
        match (self, track) {
            (Self::NumberedArtistTitle, Some(track)) => format!("{track:02}.{artist} - {title}"),
            (Self::NumberedArtistTitle | Self::ArtistTitle, _) => format!("{artist} - {title}"),
            (Self::ExtensionDefault | Self::Custom, _) => original.to_owned(),
            (Self::TitleArtist, _) => format!("{title} - {artist}"),
            (Self::Title, _) => title.to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Folders {
    #[default]
    Single,
    Artist,
    ArtistAlbum,
    TrackArtistAlbum,
}

impl Folders {
    pub const ALL: [Self; 4] = [
        Self::Single,
        Self::Artist,
        Self::ArtistAlbum,
        Self::TrackArtistAlbum,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Single => "Single Folder",
            Self::Artist => "By Artist",
            Self::ArtistAlbum => "Album Artist / Album",
            Self::TrackArtistAlbum => "Track Artist / Album",
        }
    }
}

#[derive(Default)]
pub struct TrackNames {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

/// The folder of a track's disc, for albums with more than one.
pub fn disc_folder(disc: Option<u32>, total: Option<u32>) -> Option<String> {
    let disc = disc.filter(|disc| *disc > 0)?;
    (disc > 1 || total.is_some_and(|total| total > 1)).then(|| format!("CD{disc}"))
}

impl Layout {
    /// The folder names a download gets, as patterns; the last one with `{album}` is the album's.
    fn folder_patterns(&self) -> Vec<&str> {
        if self.filename == Filename::Custom {
            let mut parts: Vec<&str> = self.template.split(['/', '\\']).collect();
            parts.pop();
            return parts;
        }
        match self.folders {
            Folders::Single => vec![],
            Folders::Artist => vec!["{artist}"],
            Folders::ArtistAlbum => vec!["{album_artist}", "{album}"],
            Folders::TrackArtistAlbum => vec!["{artist}", "{album}"],
        }
    }

    /// Whether every album gets a folder of its own.
    pub fn has_album_folder(&self) -> bool {
        self.folder_patterns().iter().any(|part| part.contains("{album}"))
    }

    /// The album's folder for a download placed at `file`, above any disc folders.
    pub fn album_folder(&self, output: &Path, file: &Path) -> Option<PathBuf> {
        let depth = self.folder_patterns().iter().rposition(|part| part.contains("{album}"))? + 1;
        let output = std::path::absolute(output).ok()?;
        let folders: Vec<_> = file.parent()?.strip_prefix(&output).ok()?.components().collect();
        (folders.len() >= depth).then(|| output.join(folders[..depth].iter().collect::<PathBuf>()))
    }

    pub fn staging(&self, output: &Path) -> io::Result<Option<TempDir>> {
        let output = std::path::absolute(output)?;
        fs::create_dir_all(&output)?;
        tempfile::Builder::new()
            .prefix(".flacora-")
            .tempdir_in(output)
            .map(Some)
    }

    pub fn recover_place(self, staging: &Path, source_output: &Path, output: &Path, files: &[String], names: TrackNames) -> Result<Vec<String>, String> {
        let staging = staging.canonicalize().map_err(|error| error.to_string())?;
        let base = source_output.canonicalize().map_err(|error| error.to_string())?;
        if staging.parent() != Some(base.as_path()) || !staging.file_name().is_some_and(|name| name.to_string_lossy().starts_with(".flacora-")) {
            return Err("The recovery folder is not an owned download staging folder".into());
        }
        fs::create_dir_all(output).map_err(|error| error.to_string())?;
        let files = self.publish(&staging, output, files, names).map_err(|error| error.to_string())?;
        // The canonical parent and owned prefix were checked before recursive cleanup.
        let _ = fs::remove_dir_all(&staging);
        Ok(files.into_iter().map(|path| crate::runner::strip_win_verbatim(&path).to_string_lossy().into_owned()).collect())
    }

    #[cfg(test)]
    pub fn place(
        &self,
        staging: TempDir,
        output: &Path,
        files: &[String],
        names: TrackNames,
    ) -> Result<Vec<String>, String> {
        match self.publish(staging.path(), output, files, names) {
            Ok(paths) => Ok(paths
                .into_iter()
                .map(|path| crate::runner::strip_win_verbatim(&path).to_string_lossy().into_owned())
                .collect()),
            Err(error) => Err(format!(
                "Could not organize the download: {error}. Files kept in {}",
                staging.keep().display()
            )),
        }
    }

    fn publish(
        &self,
        staging: &Path,
        output: &Path,
        files: &[String],
        names: TrackNames,
    ) -> io::Result<Vec<PathBuf>> {
        let staging = staging.canonicalize()?;
        let mut sources = Vec::new();
        for file in files {
            let path = Path::new(file);
            let source = if path.is_absolute() {
                path.canonicalize()?
            } else {
                staging.join(path).canonicalize()?
            };
            if !source.starts_with(&staging) || !source.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "The extension reported a file outside its download folder",
                ));
            }
            if !crate::runner::is_safe_open_file(&source) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "The extension reported an unsupported file type",
                ));
            }
            if !sources.contains(&source) {
                sources.push(source);
            }
        }
        let main = sources
            .iter()
            .find(|path| {
                path.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("flac"))
            })
            .or_else(|| {
                sources
                    .iter()
                    .find(|path| crate::library::is_audio_file(&path.to_string_lossy()))
            })
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "The extension did not report a saved audio file",
                )
            })?;
        let original = main
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or("Track");
        let is_flac = main
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("flac"));
        let tags = is_flac.then(|| metaflac::Tag::read_from_path(main).ok()).flatten();
        let tag = |key| {
            tags.as_ref()?
                .get_vorbis(key)?
                .find(|value| !value.trim().is_empty())
        };
        let artist = tag("ARTIST")
            .or(names.artist.as_deref())
            .unwrap_or("Unknown Artist");
        let album_artist = tag("ALBUMARTIST").unwrap_or(artist);
        let title = tag("TITLE").or(names.title.as_deref()).unwrap_or(original);
        let album = tag("ALBUM")
            .or(names.album.as_deref())
            .unwrap_or("Unknown Album");
        let track = tag("TRACKNUMBER").and_then(|value| {
            value.split('/').next()?.trim().parse::<u32>().ok().filter(|number| *number > 0)
        });
        let number = |value: &str| value.trim().parse::<u32>().ok();
        let disc = tag("DISCNUMBER").and_then(|value| number(value.split('/').next()?));
        let discs = tag("DISCTOTAL").or_else(|| tag("TOTALDISCS")).and_then(number)
            .or_else(|| tag("DISCNUMBER").and_then(|value| number(value.split_once('/')?.1)));
        let mut stem = self.filename.stem(original, artist, title, track);

        let (folder_cap, file_cap) = match self.folders {
            Folders::Single => (160, 160),
            Folders::Artist => (110, 140),
            Folders::ArtistAlbum | Folders::TrackArtistAlbum => (70, 100),
        };
        let mut directory = std::path::absolute(output)?;
        let base = directory.canonicalize()?;
        if self.filename == Filename::Custom {
            let mut parts = template::expand(&self.template, template::Fields {
                artist, album_artist, title, album, original, track,
                year: &tag("DATE").unwrap_or("Unknown").chars().take(4).collect::<String>(),
                disc,
            }).map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
            stem = parts.pop().expect("template has a filename");
            for name in parts { directory = subfolder(&directory, &name, &base)?; }
        } else if self.folders != Folders::Single {
            let folder_artist = if self.folders == Folders::ArtistAlbum {
                album_artist
            } else {
                artist
            };
            directory = subfolder(
                &directory,
                &component_capped(folder_artist, "Unknown Artist", folder_cap),
                &base,
            )?;
        }
        if self.filename != Filename::Custom && matches!(self.folders, Folders::ArtistAlbum | Folders::TrackArtistAlbum) {
            directory = subfolder(
                &directory,
                &component_capped(album, "Unknown Album", folder_cap),
                &base,
            )?;
        }
        if self.disc_folders && self.has_album_folder() && let Some(name) = disc_folder(disc, discs) {
            directory = subfolder(&directory, &name, &base)?;
        }

        let main_stem = main.file_stem().and_then(|s| s.to_str());
        let same_track = |path: &Path| {
            if path.parent() != main.parent() {
                return false;
            }
            if path.file_stem() == main.file_stem() {
                return true;
            }
            let (Some(ms), Some(name)) = (main_stem, path.file_name().and_then(|n| n.to_str())) else {
                return false;
            };
            sidecar_suffix_for_stem(name, ms).is_some()
        };
        let bundle = sources
            .iter()
            .map(PathBuf::as_path)
            .filter(|path| same_track(path))
            .collect::<Vec<_>>();
        let clean_stem = component_capped(&stem, "Track", file_cap);
        for attempt in 0..8 {
            let bundle_stem = available_stem(&directory, &clean_stem, &bundle, main_stem, true)?;
            let mut published = Vec::new();
            let result: io::Result<()> = (|| {
                for source in &sources {
                    let is_bundle = same_track(source);
                    let path = if is_bundle {
                        target_path(&directory, &bundle_stem, source, main_stem)
                    } else {
                        let orig = source.file_stem().unwrap_or_default().to_string_lossy();
                        let other_stem = available_stem(
                            &directory,
                            &component_capped(&orig, "File", file_cap),
                            &[source],
                            None,
                            false,
                        )?;
                        target_path(&directory, &other_stem, source, None)
                    };
                    copy_file(source, &path)?;
                    published.push(path);
                }
                Ok(())
            })();
            match result {
                Ok(()) => return Ok(published),
                Err(error) => {
                    for path in &published {
                        let _ = fs::remove_file(path);
                    }
                    if error.kind() == io::ErrorKind::AlreadyExists && attempt < 7 {
                        continue;
                    }
                    return Err(error);
                }
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "No free filename for the download",
        ))
    }
}

fn subfolder(parent: &Path, name: &str, base: &Path) -> io::Result<PathBuf> {
    let folder = parent.join(name);
    match fs::create_dir(&folder) {
        Ok(()) => Ok(folder),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if folder.is_dir() && folder.canonicalize()?.starts_with(base) {
                Ok(folder)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("Unsafe output folder {}", folder.display()),
                ))
            }
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
fn component(input: &str, fallback: &str) -> String {
    component_capped(input, fallback, 160)
}

fn component_capped(input: &str, fallback: &str, max_bytes: usize) -> String {
    let mut name: String = input
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .take(max_bytes)
        .collect();
    while name.len() > max_bytes {
        name.pop();
    }
    let name = name.trim_matches(|c: char| c.is_whitespace() || c == '.');
    if name.is_empty() {
        return fallback.to_owned();
    }
    let first = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(
        first.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        first.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    if device {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

/// Returns a multi-dot sidecar suffix (like `musicbrainz.json`) when `name` matches `<stem>.<tag>.json`.
fn sidecar_suffix_for_stem<'a>(name: &'a str, stem: &str) -> Option<&'a str> {
    let rest = name.strip_prefix(stem)?.strip_prefix('.')?;
    let (mid, ext) = rest.split_once('.')?;
    if !mid.is_empty() && !mid.contains('.') && ext.eq_ignore_ascii_case("json") {
        Some(rest)
    } else {
        None
    }
}

fn target_path(directory: &Path, stem: &str, source: &Path, main_stem: Option<&str>) -> PathBuf {
    if let (Some(ms), Some(name)) = (main_stem, source.file_name().and_then(|n| n.to_str()))
        && let Some(multi_ext) = sidecar_suffix_for_stem(name, ms)
    {
        return directory.join(format!("{stem}.{multi_ext}"));
    }
    let extension = source
        .extension()
        .map(|ext| format!(".{}", component_capped(&ext.to_string_lossy(), "file", 32)))
        .unwrap_or_default();
    directory.join(format!("{stem}{extension}"))
}

fn available_stem(
    directory: &Path,
    stem: &str,
    files: &[&Path],
    main_stem: Option<&str>,
    reserve_lookup_files: bool,
) -> io::Result<String> {
    let unused = |path: PathBuf| {
        path.symlink_metadata()
            .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    };
    (1..=1000)
        .map(|number| {
            if number == 1 {
                stem.to_owned()
            } else {
                format!("{stem} ({number})")
            }
        })
        .find(|candidate| {
            files
                .iter()
                .all(|file| unused(target_path(directory, candidate, file, main_stem)))
                && (!reserve_lookup_files
                    || [
                        "lrc",
                        "ttml",
                        "txt",
                        "musicbrainz.json",
                        "spotify.json",
                        "tidal.json",
                        "deezer.json",
                        "qobuz.json",
                        "amazon.json",
                    ]
                    .iter()
                    .all(|suffix| unused(directory.join(format!("{candidate}.{suffix}")))))
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "No free filename for the download",
            )
        })
}

fn copy_file(source: &Path, target: &Path) -> io::Result<()> {
    match fs::hard_link(source, target) {
        Ok(()) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(error),
        Err(_) => {}
    }
    let mut input = fs::File::open(source)?;
    let mut temp = NamedTempFile::new_in(target.parent().expect("target is in the output folder"))?;
    io::copy(&mut input, &mut temp)?;
    temp.persist_noclobber(target)
        .map(|_| ())
        .map_err(|error| error.error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_tracks_use_the_flac_track_artist_and_keep_their_sidecars() {
        let layout = Layout {
            filename: Filename::NumberedArtistTitle,
            folders: Folders::TrackArtistAlbum,
            ..Layout::default()
        };
        let cases = [
            (Some("1/12"), "01."),
            (Some("101"), "101."),
            (Some("0"), ""),
            (Some("unknown"), ""),
            (None, ""),
        ];
        for (track, prefix) in cases {
            let root = tempfile::tempdir().unwrap();
            let stage = layout.staging(root.path()).unwrap().unwrap();
            let mut tags = metaflac::Tag::new();
            tags.push_block(metaflac::Block::StreamInfo(metaflac::block::StreamInfo {
                sample_rate: 44_100,
                num_channels: 1,
                bits_per_sample: 16,
                md5: vec![0; 16],
                ..Default::default()
            }));
            tags.set_vorbis("ARTIST", vec!["The Kid LAROI"]);
            tags.set_vorbis("ALBUMARTIST", vec!["Various Artists"]);
            tags.set_vorbis("ALBUM", vec!["HOT GIRL PROBLEMS"]);
            tags.set_vorbis("TITLE", vec!["HOT GIRL PROBLEMS"]);
            if let Some(track) = track {
                tags.set_vorbis("TRACKNUMBER", vec![track]);
            }
            let mut file = fs::File::create(stage.path().join("track.flac")).unwrap();
            tags.write_to(&mut file).unwrap();
            drop(file);
            fs::write(stage.path().join("track.lrc"), b"lyrics").unwrap();

            let saved = layout.place(
                stage,
                root.path(),
                &["track.flac".into(), "track.lrc".into()],
                TrackNames::default(),
            ).unwrap();
            let folder = root.path().join("The Kid LAROI").join("HOT GIRL PROBLEMS");
            let name = format!("{prefix}The Kid LAROI - HOT GIRL PROBLEMS");
            assert_eq!(Path::new(&saved[0]), folder.join(format!("{name}.flac")));
            assert_eq!(Path::new(&saved[1]), folder.join(format!("{name}.lrc")));
            let saved_tag = metaflac::Tag::read_from_path(&saved[0]).unwrap();
            assert_eq!(saved_tag.get_vorbis("TRACKNUMBER").and_then(|mut numbers| numbers.next()), track);
        }
    }

    #[test]
    fn organizes_downloads_and_matching_sidecars_without_overwriting() {
        let root = tempfile::tempdir().unwrap();
        let layout = Layout {
            filename: Filename::Title,
            folders: Folders::ArtistAlbum,
            ..Layout::default()
        };
        let destination = root.path().join("HUNTR_X").join("Soundtrack");
        fs::create_dir_all(&destination).unwrap();
        fs::write(destination.join("Golden.flac"), b"original").unwrap();
        fs::write(destination.join("Golden (2).lrc"), b"existing lyrics").unwrap();
        let stage = layout.staging(root.path()).unwrap().unwrap();
        fs::write(stage.path().join("track.flac"), b"new FLAC").unwrap();
        fs::write(stage.path().join("track.lrc"), b"new lyrics").unwrap();
        let names = TrackNames {
            title: Some("Golden".into()),
            artist: Some("HUNTR/X".into()),
            album: Some("Soundtrack".into()),
        };
        let saved = layout
            .place(
                stage,
                root.path(),
                &["track.flac".into(), "track.lrc".into()],
                names,
            )
            .unwrap();
        assert_eq!(Path::new(&saved[0]), destination.join("Golden (3).flac"));
        assert_eq!(Path::new(&saved[1]), destination.join("Golden (3).lrc"));
        assert_eq!(fs::read(&saved[0]).unwrap(), b"new FLAC");
        assert_eq!(fs::read(&saved[1]).unwrap(), b"new lyrics");
        assert_eq!(
            fs::read(destination.join("Golden.flac")).unwrap(),
            b"original"
        );
        assert_eq!(
            fs::read(destination.join("Golden (2).lrc")).unwrap(),
            b"existing lyrics"
        );
    }

    #[test]
    fn rejects_files_outside_staging_and_retains_the_download() {
        let root = tempfile::tempdir().unwrap();
        let layout = Layout {
            filename: Filename::Title,
            ..Layout::default()
        };
        let stage = layout.staging(root.path()).unwrap().unwrap();
        let retained = stage.path().join("actual.flac");
        fs::write(&retained, b"keep").unwrap();
        let unrelated = root.path().join("existing.flac");
        fs::write(&unrelated, b"existing").unwrap();
        let error = layout
            .place(
                stage,
                root.path(),
                &[unrelated.to_string_lossy().into_owned()],
                TrackNames::default(),
            )
            .unwrap_err();
        assert!(error.contains("outside its download folder"));
        assert_eq!(fs::read(retained).unwrap(), b"keep");
        assert_eq!(fs::read(unrelated).unwrap(), b"existing");
    }

    #[test]
    fn names_cannot_create_paths_or_windows_device_files() {
        assert_eq!(component("../A:B?", "Track"), "_A_B_");
        assert_eq!(component("  nul.backup. ", "Track"), "_nul.backup");
        assert_eq!(component("...  ", "Track"), "Track");
        assert!(component(&"é".repeat(200), "Track").len() <= 160);
    }

    #[test]
    fn preserves_multi_dot_metadata_sidecars_and_rejects_executables() {
        let root = tempfile::tempdir().unwrap();
        let layout = Layout {
            filename: Filename::Title,
            folders: Folders::Single,
            ..Layout::default()
        };
        let stage = layout.staging(root.path()).unwrap().unwrap();
        fs::write(stage.path().join("track.flac"), b"fLaC").unwrap();
        fs::write(stage.path().join("track.musicbrainz.json"), b"{}").unwrap();
        let names = TrackNames {
            title: Some("Golden".into()),
            ..TrackNames::default()
        };
        let saved = layout
            .place(
                stage,
                root.path(),
                &["track.flac".into(), "track.musicbrainz.json".into()],
                names,
            )
            .unwrap();
        assert_eq!(Path::new(&saved[0]).file_name().unwrap(), "Golden.flac");
        assert_eq!(Path::new(&saved[1]).file_name().unwrap(), "Golden.musicbrainz.json");

        let stage2 = layout.staging(root.path()).unwrap().unwrap();
        fs::write(stage2.path().join("track.flac"), b"fLaC").unwrap();
        fs::write(stage2.path().join("evil.hta"), b"<script>").unwrap();
        let err = layout
            .place(
                stage2,
                root.path(),
                &["track.flac".into(), "evil.hta".into()],
                TrackNames::default(),
            )
            .unwrap_err();
        assert!(err.contains("unsupported file type"), "{err}");
    }

    /// Saves a FLAC with these tags through `layout` and returns its folders below the output.
    fn placed(layout: &Layout, tags: &[(&str, &str)]) -> (Vec<String>, Option<PathBuf>) {
        let root = tempfile::tempdir().unwrap();
        let stage = layout.staging(root.path()).unwrap().unwrap();
        let mut tag = metaflac::Tag::new();
        tag.push_block(metaflac::Block::StreamInfo(metaflac::block::StreamInfo { sample_rate: 44_100, num_channels: 1, bits_per_sample: 16, md5: vec![0; 16], ..Default::default() }));
        for (key, value) in [("ARTIST", "A"), ("ALBUM", "B"), ("TITLE", "T")].iter().chain(tags) {
            tag.set_vorbis(*key, vec![*value]);
        }
        tag.write_to(&mut fs::File::create(stage.path().join("track.flac")).unwrap()).unwrap();
        let saved = layout.place(stage, root.path(), &["track.flac".into()], TrackNames::default()).unwrap();
        let folder = |path: &Path| path.strip_prefix(root.path()).unwrap().iter().map(|part| part.to_string_lossy().into_owned()).collect();
        let file = Path::new(&saved[0]);
        let album = layout.album_folder(root.path(), file).map(|path| path.strip_prefix(root.path()).unwrap().to_owned());
        (folder(file.parent().unwrap()), album)
    }

    #[test]
    fn only_albums_with_several_discs_get_disc_folders() {
        let layout = Layout { folders: Folders::ArtistAlbum, disc_folders: true, ..Layout::default() };
        let album = Some(Path::new("A").join("B"));
        for (tags, folders) in [
            (&[("DISCNUMBER", "1"), ("DISCTOTAL", "2")][..], &["A", "B", "CD1"][..]),
            (&[("DISCNUMBER", "1/2")], &["A", "B", "CD1"]),
            (&[("DISCNUMBER", "2")], &["A", "B", "CD2"]),
            (&[("DISCNUMBER", "1"), ("DISCTOTAL", "1")], &["A", "B"]),
            (&[("DISCNUMBER", "1")], &["A", "B"]),
            (&[], &["A", "B"]),
        ] {
            let (placed, found) = placed(&layout, tags);
            assert_eq!(placed, folders, "{tags:?}");
            assert_eq!(found, album, "cover art belongs above the disc folder");
        }
        let two = &[("DISCNUMBER", "1"), ("DISCTOTAL", "2")];
        assert_eq!(placed(&Layout { disc_folders: false, ..layout.clone() }, two).0, ["A", "B"]);
        // Albums share a folder here, so their discs would mix.
        assert_eq!(placed(&Layout { folders: Folders::Artist, ..layout.clone() }, two), (vec!["A".into()], None));
        let custom = Layout { filename: Filename::Custom, template: "{artist}/{album}/Files/{title}".into(), ..layout };
        assert_eq!(placed(&custom, two), (["A", "B", "Files", "CD1"].map(String::from).into(), album));
    }
}
