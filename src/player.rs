//! Local FLAC playback. The system player is still available for other formats.
use crate::app::App;
use rune::{MediaSource, Player, PlayerState, Tx};
use std::path::Path;

pub struct Playback {
    pub file: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
    pub position: f32,
    pub duration: f32,
    pub playing: bool,
    audio: Option<Player>,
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
            audio: None,
        };
        if self.link.is_some() {
            let audio = Player::audio(MediaSource::File(file.into()));
            if let Some(waker) = self.waker.clone() {
                audio.set_waker(waker);
            }
            audio.set_volume(self.volume);
            audio.play();
            p.audio = Some(audio);
        }
        self.player = Some(p);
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
        self.volume = value.clamp(0., 1.);
        if let Some(audio) = self.player.as_ref().and_then(|p| p.audio.as_ref()) {
            audio.set_volume(self.volume);
        }
    }
    pub fn playback_neighbor(&self, step: isize) -> Option<String> {
        let active = &self.player.as_ref()?.file;
        let files: Vec<_> = self
            .filtered_history()
            .into_iter()
            .filter(|(_, e)| !self.entry_is_missing(e))
            .filter_map(|(_, e)| e.flac_file())
            .collect();
        let index = files
            .iter()
            .position(|p| *p == active)?
            .checked_add_signed(step)?;
        files.get(index).map(|p| p.to_string())
    }
    pub fn poll_player(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let Some(p) = &mut self.player else {
            return false;
        };
        let Some(audio) = &p.audio else {
            return false;
        };
        match audio.state() {
            PlayerState::Failed(reason) => {
                self.player = None;
                self.error(format!("Playback failed: {reason}"));
                return true;
            }
            PlayerState::Ended if p.playing => {
                p.playing = false;
                p.position = p.duration;
                return true;
            }
            _ => {}
        }
        if p.playing {
            tx.wake_at(clock + 0.2);
        }
        let previous = (p.position, p.duration);
        if let Some(d) = audio.duration().filter(|d| d.is_finite() && *d > 0.) {
            p.duration = d as f32;
        }
        if p.playing && !audio.is_seeking() {
            p.position = ((audio.time() * 5.).floor() as f32 / 5.).clamp(0., p.duration);
        }
        previous != (p.position, p.duration)
    }
}
