//! Local FLAC playback. The system player is still available for other formats.
use crate::app::App;
use rune::{ByteStream, MediaSource, MediaStream, Player, PlayerState, Tx};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    sync::{Arc, Mutex},
};

/// Metadata size above which a FLAC is played without its cover art and other blocks.
/// Windows Media Foundation refuses FLAC files with several MB of metadata in front of
/// the audio (large embedded artwork) as an unsupported format.
const MAX_PLAYBACK_METADATA: u64 = 1 << 20;

/// A FLAC file seen as STREAMINFO and SEEKTABLE followed by its audio frames.
/// Seek points are relative to the first frame, so they stay valid.
struct TrimmedFlac {
    header: Vec<u8>,
    file: Mutex<File>,
    audio_start: u64,
    audio_len: u64,
}

impl TrimmedFlac {
    /// `None` when the file's metadata is small enough to play the file directly.
    fn open(path: &Path) -> io::Result<Option<TrimmedFlac>> {
        let mut file = File::open(path)?;
        let mut magic = [0u8; 10];
        file.read_exact(&mut magic[..4])?;
        let mut start = 0;
        if &magic[..3] == b"ID3" {
            file.read_exact(&mut magic[4..])?;
            let size = magic[6..10].iter().fold(0u64, |n, b| (n << 7) | u64::from(b & 0x7f));
            start = 10 + size;
            file.seek(SeekFrom::Start(start))?;
            file.read_exact(&mut magic[..4])?;
        }
        if &magic[..4] != b"fLaC" {
            return Ok(None);
        }
        let mut kept = Vec::new();
        loop {
            let mut head = [0u8; 4];
            file.read_exact(&mut head)?;
            let kind = head[0] & 0x7f;
            let size = u64::from(u32::from_be_bytes([0, head[1], head[2], head[3]]));
            if matches!(kind, 0 | 3) {
                let mut body = vec![0; size as usize];
                file.read_exact(&mut body)?;
                kept.push((kind, body));
            } else {
                file.seek(SeekFrom::Current(size as i64))?;
            }
            if head[0] & 0x80 != 0 {
                break;
            }
        }
        let audio_start = file.stream_position()?;
        if audio_start - start <= MAX_PLAYBACK_METADATA || kept.first().is_none_or(|(kind, _)| *kind != 0) {
            return Ok(None);
        }
        let mut header = b"fLaC".to_vec();
        let last = kept.len() - 1;
        for (i, (kind, body)) in kept.into_iter().enumerate() {
            header.push(kind | if i == last { 0x80 } else { 0 });
            header.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
            header.extend_from_slice(&body);
        }
        let audio_len = file.metadata()?.len().saturating_sub(audio_start);
        Ok(Some(TrimmedFlac { header, file: Mutex::new(file), audio_start, audio_len }))
    }
}

impl ByteStream for TrimmedFlac {
    fn len(&self) -> u64 {
        self.header.len() as u64 + self.audio_len
    }

    fn mime(&self) -> &str {
        "audio/flac"
    }

    fn ext(&self) -> &str {
        "flac"
    }

    fn read_at(&self, offset: u64, dst: &mut [u8]) -> io::Result<usize> {
        let header = self.header.len() as u64;
        if offset < header {
            let from = &self.header[offset as usize..];
            let n = from.len().min(dst.len());
            dst[..n].copy_from_slice(&from[..n]);
            return Ok(n);
        }
        let offset = offset - header;
        if offset >= self.audio_len {
            return Ok(0);
        }
        let n = dst.len().min((self.audio_len - offset) as usize);
        let mut file = self.file.lock().map_err(|_| io::Error::other("FLAC reader lock poisoned"))?;
        file.seek(SeekFrom::Start(self.audio_start + offset))?;
        file.read(&mut dst[..n])
    }
}

fn playback_source(file: &str) -> MediaSource {
    match TrimmedFlac::open(Path::new(file)) {
        Ok(Some(trimmed)) => MediaSource::Stream(MediaStream::new(Arc::new(trimmed))),
        _ => MediaSource::File(file.into()),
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
            let audio = Player::audio(playback_source(file));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn block(kind: u8, last: bool, body: &[u8]) -> Vec<u8> {
        let mut out = vec![kind | if last { 0x80 } else { 0 }];
        out.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        out.extend_from_slice(body);
        out
    }

    fn read_all(stream: &TrimmedFlac) -> Vec<u8> {
        let mut out = Vec::new();
        let mut buffer = [0u8; 7];
        loop {
            let n = stream.read_at(out.len() as u64, &mut buffer).unwrap();
            if n == 0 {
                return out;
            }
            out.extend_from_slice(&buffer[..n]);
        }
    }

    #[test]
    fn large_cover_art_is_left_out_of_the_played_stream() {
        let dir = tempfile::tempdir().unwrap();
        let (info, seek, audio) = ([1u8; 34], [2u8; 18], b"\xff\xf8audio frames".to_vec());
        let mut file = b"fLaC".to_vec();
        file.extend(block(0, false, &info));
        file.extend(block(3, false, &seek));
        file.extend(block(4, false, b"tags"));
        file.extend(block(6, true, &vec![9u8; (MAX_PLAYBACK_METADATA + 1) as usize]));
        file.extend(&audio);
        let big = dir.path().join("big.flac");
        std::fs::write(&big, &file).unwrap();

        let stream = TrimmedFlac::open(&big).unwrap().expect("metadata over the limit");
        let mut expected = b"fLaC".to_vec();
        expected.extend(block(0, false, &info));
        expected.extend(block(3, true, &seek));
        expected.extend(&audio);
        assert_eq!(stream.len(), expected.len() as u64);
        assert_eq!(read_all(&stream), expected);

        let mut small = b"fLaC".to_vec();
        small.extend(block(0, false, &info));
        small.extend(block(6, true, &[9u8; 1000]));
        small.extend(&audio);
        std::fs::write(dir.path().join("small.flac"), small).unwrap();
        assert!(TrimmedFlac::open(&dir.path().join("small.flac")).unwrap().is_none());
    }
}
