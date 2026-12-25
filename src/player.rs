//! Local FLAC playback through the system's default audio output.
use crate::app::App;
use crate::compat::Tx;
use std::{fs::File, io::BufReader, path::Path, time::Duration};

/// An open audio output playing one file.
pub struct Audio {
    // Dropping the stream stops the sound, so it lives as long as the sink.
    _stream: rodio::OutputStream,
    sink: rodio::Sink,
    duration: Option<f64>,
    file: String,
}

impl Audio {
    fn open(file: &str) -> Result<Audio, String> {
        let stream = rodio::OutputStreamBuilder::open_default_stream().map_err(|e| e.to_string())?;
        let decoder = Self::decoder(file)?;
        let duration = rodio::Source::total_duration(&decoder).map(|d| d.as_secs_f64());
        let sink = rodio::Sink::connect_new(stream.mixer());
        sink.append(decoder);
        Ok(Audio { _stream: stream, sink, duration, file: file.to_owned() })
    }
    /// A decoder that knows the file's length, so it can seek backwards as well as forwards.
    fn decoder(file: &str) -> Result<rodio::Decoder<BufReader<File>>, String> {
        rodio::Decoder::try_from(File::open(file).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }
    fn play(&self) {
        self.sink.play();
    }
    fn pause(&self) {
        self.sink.pause();
    }
    fn seek(&self, seconds: f64) {
        let at = Duration::from_secs_f64(seconds.max(0.0));
        if self.sink.try_seek(at).is_ok() {
            return;
        }
        // A decoder that cannot go back starts the file again and seeks forward from its start.
        let paused = self.sink.is_paused();
        let Ok(decoder) = Self::decoder(&self.file) else { return };
        self.sink.clear();
        self.sink.append(decoder);
        let _ = self.sink.try_seek(at);
        if !paused {
            self.sink.play();
        }
    }
    fn set_volume(&self, volume: f32) {
        self.sink.set_volume(volume);
    }
    fn time(&self) -> f64 {
        self.sink.get_pos().as_secs_f64()
    }
    fn ended(&self) -> bool {
        self.sink.empty()
    }
}

pub struct Playback {
    pub file: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
    pub position: f32,
    pub duration: f32,
    pub playing: bool,
    /// What the full player shows beside the cover.
    pub lyrics: Option<crate::lyrics::Lyrics>,
    audio: Option<Audio>,
}
impl Drop for Playback {
    fn drop(&mut self) {
        if let Some(audio) = &self.audio {
            audio.pause();
        }
    }
}

impl App {
    pub fn play_file(&mut self, file: &str) {
        if !Path::new(file)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("flac"))
        {
            self.open(file);
            return;
        }
        if self.player.as_ref().is_some_and(|p| p.file == file) {
            self.toggle_playback();
            return;
        }
        let entry = self.history.iter().find(|e| e.flac_file() == Some(file));
        let title = entry.map(|e| e.title.clone()).unwrap_or_else(|| {
            Path::new(file)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
        let mut p = Playback {
            file: file.into(),
            title,
            artist: entry.map(|e| e.artist.clone()).unwrap_or_default(),
            cover: entry.and_then(|e| e.cover.clone()),
            position: 0.,
            duration: entry.map_or(0., |e| e.audio.duration_ms as f32 / 1000.),
            playing: true,
            lyrics: crate::lyrics::for_track(Path::new(file)),
            audio: None,
        };
        if self.link.is_some() {
            match Audio::open(file) {
                Ok(audio) => {
                    audio.set_volume(self.settings.volume);
                    audio.play();
                    p.audio = Some(audio);
                }
                Err(error) => {
                    self.error(format!("Playback failed: {error}"));
                    return;
                }
            }
        }
        self.player = Some(p);
    }
    /// New lyrics for `file` show in the player at once when it is playing that track.
    pub fn reload_player_lyrics(&mut self, file: &Path) {
        let Some(player) = &mut self.player else { return };
        let same = |path: &Path| std::path::absolute(path).ok();
        if same(Path::new(&player.file)).is_some() && same(Path::new(&player.file)) == same(file) {
            player.lyrics = crate::lyrics::for_track(Path::new(&player.file));
        }
    }

    pub fn toggle_playback(&mut self) {
        if let Some(p) = self.player.as_mut() {
            p.playing = !p.playing;
            if let Some(audio) = &p.audio {
                if p.playing {
                    audio.play()
                } else {
                    audio.pause()
                }
            }
        }
    }
    pub fn seek_audio(&mut self, value: f32) {
        if let Some(p) = &mut self.player {
            p.position = value.clamp(0., p.duration);
            if let Some(audio) = &p.audio {
                audio.seek(f64::from(p.position));
            }
        }
    }
    pub fn change_volume(&mut self, value: f32) {
        self.settings.volume = value.clamp(0., 1.);
        self.volume_unsaved = true;
        if let Some(audio) = self.player.as_ref().and_then(|p| p.audio.as_ref()) {
            audio.set_volume(self.settings.volume);
        }
    }
    /// The tracks the player steps through: the Library as it is listed, without missing files.
    pub fn playback_queue(&self) -> Vec<&crate::library::Entry> {
        self.filtered_history()
            .into_iter()
            .filter(|(_, e)| !self.entry_is_missing(e) && e.flac_file().is_some())
            .map(|(_, e)| e)
            .collect()
    }
    pub fn playback_neighbor(&self, step: isize) -> Option<String> {
        let active = &self.player.as_ref()?.file;
        let files: Vec<_> = self.playback_queue().into_iter().filter_map(|e| e.flac_file()).collect();
        let index = files
            .iter()
            .position(|p| *p == active)?
            .checked_add_signed(step)?;
        files.get(index).map(|p| p.to_string())
    }
    /// A track played to its end: the next one in the queue starts, or the player stops there.
    pub fn track_ended(&mut self) {
        let Some(p) = &mut self.player else { return };
        p.playing = false;
        p.position = p.duration;
        if let Some(next) = self.playback_neighbor(1) {
            self.play_file(&next);
        }
    }
    pub fn poll_player(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let Some(p) = &mut self.player else {
            return false;
        };
        let Some(audio) = &p.audio else {
            return false;
        };
        if p.playing && audio.ended() {
            self.track_ended();
            return true;
        }
        if p.playing {
            tx.wake_at(clock + 0.2);
        }
        let previous = (p.position, p.duration);
        if let Some(d) = audio.duration.filter(|d| d.is_finite() && *d > 0.) {
            p.duration = d as f32;
        }
        if p.playing {
            p.position = ((audio.time() * 5.).floor() as f32 / 5.).clamp(0., p.duration);
        }
        previous != (p.position, p.duration)
    }
}

#[cfg(test)]
mod tests {
    use super::Audio;

    /// Rune's system player refused files with this much before their audio.
    #[test]
    fn a_large_cover_changes_nothing_in_what_plays() {
        use rodio::Source;
        let folder = tempfile::tempdir().unwrap();
        let [plain, large] = ["plain.flac", "large.flac"].map(|name| folder.path().join(name));
        for file in [&plain, &large] {
            std::fs::write(file, include_bytes!("fixtures/tone-1s.flac")).unwrap();
        }
        let mut tag = metaflac::Tag::read_from_path(&large).unwrap();
        tag.add_picture("image/png", metaflac::block::PictureType::CoverFront, vec![9; 4 << 20]);
        tag.save().unwrap();
        assert!(std::fs::metadata(&large).unwrap().len() > 4 << 20);

        let open = |file: &std::path::Path| Audio::decoder(file.to_str().unwrap()).unwrap();
        let samples: Vec<f32> = open(&large).collect();
        assert!(samples.iter().any(|sample| sample.abs() > 0.01));
        assert_eq!(samples, open(&plain).collect::<Vec<f32>>());
        assert_eq!(open(&large).total_duration(), open(&plain).total_duration());
        let mut half = open(&large);
        half.try_seek(std::time::Duration::from_millis(500)).unwrap();
        let left = half.count() as f32 / samples.len() as f32;
        assert!((left - 0.5).abs() < 0.05, "{left} of the track is left after seeking to its middle");
    }

    /// Needs a sound device and a FLAC: `FLACORA_TEST_FLAC=<file> cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn seeking_back_moves_the_audio() {
        let file = std::env::var("FLACORA_TEST_FLAC").expect("FLACORA_TEST_FLAC names a FLAC file");
        let audio = Audio::open(&file).unwrap();
        audio.set_volume(0.0);
        audio.play();
        std::thread::sleep(std::time::Duration::from_millis(300));
        audio.seek(30.0);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(audio.time() > 29.0, "forward: {}", audio.time());
        audio.seek(5.0);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!((audio.time() - 5.0).abs() < 1.0, "while playing, back: {}", audio.time());
        audio.pause();
        audio.seek(12.0);
        audio.seek(2.0);
        audio.play();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!((audio.time() - 2.0).abs() < 1.0, "while paused, back: {}", audio.time());
    }
}
