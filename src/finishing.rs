//! Last touches on a downloaded FLAC, once tag and lyrics lookups are done writing it:
//! ReplayGain tags, a `cover.jpg` in the album's folder and a smaller embedded cover.
//! Album gain waits for the whole batch, and is only written for albums that are complete.

use crate::{
    app::{App, Msg},
    flac_checker,
    jobs::{Job, Status},
    library::{editor, tags},
};
use ebur128::EbuR128;
use metaflac::{Tag, block::PictureType};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Gain {
    #[default]
    Off,
    Track,
    Album,
}

impl Gain {
    pub const ALL: [(Self, &str); 3] = [(Self::Off, "Off"), (Self::Track, "Track"), (Self::Album, "Track & Album")];
}

/// Longest sides to choose from for the embedded cover, in pixels; `None` keeps it as it came.
pub const COVER_SIDES: [(Option<u32>, &str); 4] = [(None, "Keep Original"), (Some(1200), "1200 px"), (Some(800), "800 px"), (Some(500), "500 px")];

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Preferences {
    pub gain: Gain,
    pub cover_file: bool,
    pub cover_side: Option<u32>,
}

/// A track's measured loudness, with what its album is told by.
pub struct Meter {
    loudness: EbuR128,
    peak: f64,
    /// Album artist and album, lowercase; `None` without an album.
    album: Option<(String, String)>,
    /// Disc and track number.
    place: (u32, u32),
    /// Tracks the album has, or 0 when the tags don't tell.
    total: usize,
}

pub type Gains = BTreeMap<&'static str, String>;

pub fn measure(file: &Path) -> Result<Meter, String> {
    let loudness = flac_checker::loudness(file)?;
    if !loudness.loudness_global().map_err(|e| e.to_string())?.is_finite() {
        return Err("A silent or very short track cannot be measured.".into());
    }
    let mut peak = 0_f64;
    for channel in 0..loudness.channels() {
        peak = peak.max(loudness.sample_peak(channel).map_err(|e| e.to_string())?);
    }
    let tag = Tag::read_from_path(file).map_err(|e| e.to_string())?;
    let field = |key| tag.get_vorbis(key).and_then(|mut values| values.next()).unwrap_or_default().trim().to_lowercase();
    let first = |keys: [&'static str; 2]| keys.into_iter().map(field).find(|value| !value.is_empty()).unwrap_or_default();
    let number = |value: &str| value.trim().parse().unwrap_or_default();
    let (track, name) = (field("TRACKNUMBER"), field("ALBUM"));
    let (track, of) = track.split_once('/').unwrap_or((&track, ""));
    let total = Some(first(["TRACKTOTAL", "TOTALTRACKS"])).filter(|total| !total.is_empty()).unwrap_or_else(|| of.to_owned());
    Ok(Meter {
        peak,
        album: (!name.is_empty()).then(|| (first(["ALBUMARTIST", "ARTIST"]), name)),
        place: (number(field("DISCNUMBER").split('/').next().unwrap_or_default()), number(track)),
        total: number(&total) as usize,
        loudness,
    })
}

impl Meter {
    pub fn track_gain(&self) -> Result<Gains, String> {
        let loudness = self.loudness.loudness_global().map_err(|e| e.to_string())?;
        Ok(gains("REPLAYGAIN_TRACK_GAIN", "REPLAYGAIN_TRACK_PEAK", loudness, self.peak))
    }
}

/// Gain to ReplayGain 2's -18 LUFS.
fn gains(gain: &'static str, peak: &'static str, loudness: f64, level: f64) -> Gains {
    BTreeMap::from([(gain, format!("{:+.2} dB", -18. - loudness)), (peak, format!("{level:.8}"))])
}

/// The album gain of each meter, by its index. With `complete`, albums missing tracks are left out.
pub fn album_gains(meters: &[&Meter], complete: bool) -> Result<BTreeMap<usize, Gains>, String> {
    let mut albums = BTreeMap::<_, Vec<usize>>::new();
    for (index, meter) in meters.iter().enumerate() {
        if let Some(album) = &meter.album {
            albums.entry(album).or_default().push(index);
        }
    }
    let mut found = BTreeMap::new();
    for indices in albums.values() {
        if complete {
            let places: BTreeSet<_> = indices.iter().map(|&i| meters[i].place).collect();
            let total = indices.iter().map(|&i| meters[i].total).max().unwrap_or_default();
            if places.len() < total.max(1) || total == 0 && indices.len() < 2 {
                continue;
            }
        }
        let loudness = EbuR128::loudness_global_multiple(indices.iter().map(|&i| &meters[i].loudness)).map_err(|e| e.to_string())?;
        let peak = indices.iter().map(|&i| meters[i].peak).fold(0_f64, f64::max);
        for &index in indices {
            found.insert(index, gains("REPLAYGAIN_ALBUM_GAIN", "REPLAYGAIN_ALBUM_PEAK", loudness, peak));
        }
    }
    Ok(found)
}

fn front_cover(tag: &Tag) -> Option<editor::Art> {
    let picture = tag.pictures().find(|picture| picture.picture_type == PictureType::CoverFront).or_else(|| tag.pictures().next())?;
    editor::Art::decode(picture.data.clone()).ok()
}

/// Writes the track's own touches. Returns its meter for the album, and what went wrong.
fn finish_track(file: &Path, wanted: &Preferences, album_folder: Option<&Path>) -> (Option<Meter>, Vec<String>) {
    let mut problems = Vec::new();
    let meter = (wanted.gain != Gain::Off).then(|| measure(file)).and_then(|result| result.map_err(|e| problems.push(format!("ReplayGain: {e}"))).ok());
    let gains = meter.as_ref().and_then(|meter| meter.track_gain().ok()).unwrap_or_default();
    if let Some(folder) = album_folder.filter(|folder| wanted.cover_file && !folder.join("cover.jpg").exists()) {
        let art = Tag::read_from_path(file).ok().and_then(|tag| front_cover(&tag));
        // Another track may have saved it meanwhile; the first one stays.
        if let Some(Err(error)) = art.map(|art| art.export(&folder.join("cover.jpg"), true)) && !folder.join("cover.jpg").exists() {
            problems.push(error);
        }
    }
    let result = tags::update_tag(file, None, |tag| {
        let small = wanted.cover_side.and_then(|side| front_cover(tag)?.shrunk(side));
        for (key, value) in &gains {
            tag.set_vorbis(*key, vec![value.clone()]);
        }
        if let Some(cover) = &small {
            // A lone picture of another kind is the cover too; it is replaced, not joined.
            let kinds: Vec<_> = tag.pictures().map(|picture| picture.picture_type).collect();
            if let Some(&kind) = kinds.first().filter(|_| !kinds.contains(&PictureType::CoverFront)) {
                tag.remove_picture_type(kind);
            }
            cover.apply(tag);
        }
        Ok(!gains.is_empty() || small.is_some())
    });
    if let Err(error) = result {
        problems.push(format!("Could not update the FLAC: {error}"));
    }
    (meter, problems)
}

fn finish_albums(files: &[PathBuf], mut known: BTreeMap<PathBuf, Meter>) -> Vec<String> {
    let mut problems = Vec::new();
    let meters: Vec<(&PathBuf, Meter)> = files.iter().filter_map(|file| {
        // A track without a meter failed to measure or was saved before a restart.
        known.remove(file).map(Ok).unwrap_or_else(|| measure(file)).ok().map(|meter| (file, meter))
    }).collect();
    let gains = album_gains(&meters.iter().map(|(_, meter)| meter).collect::<Vec<_>>(), true).unwrap_or_else(|error| {
        problems.push(format!("Album gain: {error}"));
        BTreeMap::new()
    });
    for (index, gains) in gains {
        let file = meters[index].0;
        let result = tags::update_tag(file, None, |tag| {
            for (key, value) in gains {
                tag.set_vorbis(key, vec![value]);
            }
            Ok(true)
        });
        if let Err(error) = result {
            problems.push(format!("Album gain for {}: {error}", file.file_name().unwrap_or_default().to_string_lossy()));
        }
    }
    problems
}

struct Track {
    job: u64,
    batch: u64,
    file: PathBuf,
    wanted: Preferences,
    album_folder: Option<PathBuf>,
}

/// The downloads of one batch that want album gain.
#[derive(Default)]
struct Batch {
    files: BTreeMap<PathBuf, Option<Meter>>,
    done: bool,
}

#[derive(Default)]
pub struct Finishing {
    waiting: Vec<Track>,
    batches: BTreeMap<u64, Batch>,
    busy: bool,
}

pub enum Event {
    Track { job: u64, batch: u64, file: PathBuf, meter: Option<Box<Meter>>, problems: Vec<String> },
    Albums { files: Vec<PathBuf>, problems: Vec<String> },
}

impl App {
    /// Takes note of a finished download whose FLAC still wants touches.
    pub(crate) fn finish_download(&mut self, job_id: u64) {
        let Some(job) = self.jobs.iter().find(|job| job.id == job_id) else { return };
        let Some(file) = flac_of(job) else { return };
        let wanted = job.finishing.clone();
        if wanted == Preferences::default() {
            return;
        }
        let album_folder = job.layout.album_folder(&job.output, &file).filter(|_| wanted.cover_file);
        if wanted.gain == Gain::Album {
            let batch = self.finishing.batches.entry(job.batch_id).or_default();
            batch.files.insert(file.clone(), None);
            batch.done = false;
        }
        self.finishing.waiting.push(Track { job: job_id, batch: job.batch_id, file, wanted, album_folder });
    }

    /// Finds the tracks a batch saved before a restart again, for when its other tracks arrive.
    pub(crate) fn restore_finishing(&mut self) {
        let open: BTreeSet<u64> = self.downloads().filter(|job| !matches!(job.status, Status::Done | Status::Cancelled)).map(|job| job.batch_id).collect();
        let saved: Vec<_> = self.downloads()
            .filter(|job| open.contains(&job.batch_id) && job.status == Status::Done && job.finishing.gain == Gain::Album)
            .filter_map(|job| Some((job.batch_id, flac_of(job)?)))
            .collect();
        for (batch, file) in saved {
            let batch = self.finishing.batches.entry(batch).or_default();
            batch.files.insert(file, None);
            batch.done = true;
        }
    }

    fn being_written(&self, file: &Path) -> bool {
        self.pending_writes.contains(file) || self.jobs.iter().any(|job| !job.is_finished() && job.lookup_file.as_deref() == Some(file))
    }

    /// The batch whose downloads are all over and whose album gain is not written yet.
    fn batch_due(&self) -> Option<u64> {
        self.finishing.batches.iter().filter(|(_, batch)| !batch.done).map(|(id, _)| *id).find(|id| {
            !self.downloads().any(|job| job.batch_id == *id && !job.is_finished()) && !self.finishing.waiting.iter().any(|track| track.batch == *id)
        })
    }

    /// Whether a downloaded file is still to be touched.
    pub fn is_finishing(&self) -> bool {
        self.finishing.busy || !self.finishing.waiting.is_empty() || self.batch_due().is_some()
    }

    /// Starts the next touch. One runs at a time, since measuring decodes the whole track.
    pub(crate) fn poll_finishing(&mut self) {
        if self.finishing.busy {
            return;
        }
        if let Some(index) = self.finishing.waiting.iter().position(|track| !self.being_written(&track.file)) {
            let Track { job, batch, file, wanted, album_folder } = self.finishing.waiting.remove(index);
            self.pending_writes.insert(file.clone());
            self.finishing_work(move || {
                let (meter, problems) = finish_track(&file, &wanted, album_folder.as_deref());
                Event::Track { job, batch, file, meter: meter.map(Box::new), problems }
            });
        } else if let Some(id) = self.batch_due() {
            if self.finishing.batches[&id].files.keys().any(|file| self.being_written(file)) {
                return;
            }
            let batch = self.finishing.batches.get_mut(&id).expect("a due batch");
            batch.done = true;
            // The files stay noted, so a retried track completes its album later.
            let files: Vec<PathBuf> = batch.files.keys().filter(|file| file.is_file()).cloned().collect();
            let known = batch.files.iter_mut().filter_map(|(file, meter)| Some((file.clone(), meter.take()?))).collect();
            self.pending_writes.extend(files.iter().cloned());
            self.finishing_work(move || {
                let problems = finish_albums(&files, known);
                Event::Albums { files, problems }
            });
        }
    }

    fn finishing_work(&mut self, work: impl FnOnce() -> Event + Send + 'static) {
        self.finishing.busy = true;
        if self.link.is_some() {
            self.background(move || Msg::Finished(work()));
        } else {
            self.on_finished(work());
        }
    }

    pub(crate) fn on_finished(&mut self, event: Event) {
        self.finishing.busy = false;
        let (files, problems) = match event {
            Event::Track { job, batch, file, meter, problems } => {
                if let (Some(meter), Some(slot)) = (meter, self.finishing.batches.get_mut(&batch).and_then(|batch| batch.files.get_mut(&file))) {
                    *slot = Some(*meter);
                }
                if let Some(job) = self.jobs.iter_mut().find(|other| other.id == job) {
                    job.log.extend(problems.iter().cloned());
                }
                (vec![file], problems)
            }
            Event::Albums { files, problems } => (files, problems),
        };
        for file in files {
            self.pending_writes.remove(&file);
            self.refresh_track_specs(file.to_string_lossy().into_owned());
        }
        if let Some(problem) = problems.first() {
            self.warn(format!("The download is saved. {problem}"));
        }
        self.refresh_library_files();
        self.pump();
    }
}

fn flac_of(job: &Job) -> Option<PathBuf> {
    std::path::absolute(job.saved.iter().find(|file| file.to_lowercase().ends_with(".flac"))?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    const FLAC: &[u8] = include_bytes!("fixtures/tone-1s.flac");

    fn cover(side: u32) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_fn(side, side, |x, y| image::Rgb([x as u8, y as u8, (x ^ y) as u8])).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    /// A one-second tone tagged as `track` of a two-track album, with a 1000 px cover.
    fn flac(folder: &Path, track: u32) -> PathBuf {
        std::fs::create_dir_all(folder).unwrap();
        let file = folder.join(format!("{track}.flac"));
        std::fs::write(&file, FLAC).unwrap();
        tags::update_tag(&file, None, |tag| {
            for (key, value) in [("ARTIST", "A"), ("ALBUM", "B"), ("TRACKNUMBER", &track.to_string()), ("TRACKTOTAL", "2")] {
                tag.set_vorbis(key, vec![value]);
            }
            editor::Art::decode(cover(1000)).unwrap().apply(tag);
            Ok(true)
        }).unwrap();
        file
    }

    fn tag(file: &Path, key: &str) -> Option<String> {
        Tag::read_from_path(file).unwrap().get_vorbis(key)?.next().map(str::to_owned)
    }

    /// Finishes the job at `index` with `file`.
    fn save(app: &mut App, index: usize, file: &Path) {
        app.jobs[index].status = Status::Done;
        app.jobs[index].saved = vec![file.to_string_lossy().into_owned()];
        let id = app.jobs[index].id;
        app.finish_download(id);
    }

    /// Two queued downloads of one batch into `output`.
    fn app(output: &Path, wanted: &Preferences) -> App {
        let mut app = fixtures::app();
        app.history.clear();
        app.settings.output = output.to_owned();
        app.settings.finishing = wanted.clone();
        app.settings.layout.folders = crate::output::Folders::ArtistAlbum;
        for id in 1..=2 {
            let mut job = Job::queued(id, format!("https://tidal.com/track/{id}"), None, fixtures::installed("tidal-web"), Vec::new(), &app.settings);
            job.batch_id = 1;
            app.jobs.push(job);
        }
        app
    }

    #[test]
    fn album_gain_waits_for_the_whole_album_and_covers_are_saved_then_shrunk() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("A").join("B");
        let files = [flac(&folder.join("CD1"), 1), flac(&folder.join("CD2"), 2)];
        let mut app = app(root.path(), &Preferences { gain: Gain::Album, cover_file: true, cover_side: Some(500) });

        save(&mut app, 0, &files[0]);
        app.poll_finishing();
        assert!(tag(&files[0], "REPLAYGAIN_TRACK_GAIN").is_some_and(|gain| gain.ends_with(" dB")));
        let saved = image::open(folder.join("cover.jpg")).unwrap();
        assert_eq!(saved.width(), 1000, "cover.jpg keeps the full size");
        let art = front_cover(&Tag::read_from_path(&files[0]).unwrap()).unwrap();
        assert_eq!((art.width, art.height, art.mime), (500, 500, "image/jpeg"));
        app.poll_finishing();
        assert_eq!(tag(&files[0], "REPLAYGAIN_ALBUM_GAIN"), None, "the second track is still queued");

        // A failed track leaves the album incomplete until a retry saves it.
        app.jobs[1].status = Status::Failed("Test".into());
        app.poll_finishing();
        assert!(!app.is_finishing());
        assert_eq!(tag(&files[0], "REPLAYGAIN_ALBUM_GAIN"), None);
        save(&mut app, 1, &files[1]);
        app.poll_finishing();
        app.poll_finishing();
        let gains = files.each_ref().map(|file| tag(file, "REPLAYGAIN_ALBUM_GAIN"));
        assert!(gains[0].is_some() && gains[0] == gains[1], "{gains:?}");
        assert!(!app.is_finishing() && app.pending_writes.is_empty());
        for file in &files {
            assert!(flac_checker::verify_complete(file).is_ok(), "the audio is unchanged");
        }
    }

    #[test]
    fn touches_wait_for_lookups_on_the_same_file_and_are_off_by_default() {
        let root = tempfile::tempdir().unwrap();
        let file = flac(root.path(), 1);
        let before = std::fs::read(&file).unwrap();
        let mut off = app(root.path(), &Preferences::default());
        save(&mut off, 0, &file);
        assert!(!off.is_finishing());

        let mut app = app(root.path(), &Preferences { gain: Gain::Track, cover_file: true, cover_side: None });
        app.jobs[1].lookup_file = Some(file.clone());
        save(&mut app, 0, &file);
        app.poll_finishing();
        assert!(app.is_finishing());
        assert_eq!(std::fs::read(&file).unwrap(), before, "a tag lookup still has to write this file");
        app.jobs[1].status = Status::Failed("Test".into());
        app.poll_finishing();
        assert!(!app.is_finishing());
        assert!(tag(&file, "REPLAYGAIN_TRACK_GAIN").is_some());
        assert!(!root.path().join("cover.jpg").exists(), "a folder shared by albums gets no cover");
    }
}
