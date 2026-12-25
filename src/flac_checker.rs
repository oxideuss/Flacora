//! Local FLAC integrity and source checks.

use md5::{Digest, Md5};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use rusty_flac::{FrameDecoder, StreamInfo};
use std::{
    collections::BTreeSet,
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc::{Receiver, TryRecvError, channel}},
    thread,
};
use symphonia_bundle_flac::FlacReader;
use symphonia_core::{formats::FormatReader, io::MediaSourceStream, units::Timestamp};

pub const EXTENSIONS: &[&str] = &["flac"];

pub fn verify_complete(path: &Path) -> Result<Report, String> {
    let fft = FftPlanner::new().plan_fft_forward(WINDOW);
    check(path, fft, None, &AtomicBool::new(false))
}

impl Report {
    pub fn summary(&self)->String{
        let mut notes=vec![if self.md5_verified {"Audio Checksum Verified".to_owned()}else{"Decoded Successfully · No Stored MD5".to_owned()}];
        if let Some(bits)=self.padded_from {notes.push(format!("Samples Use {bits} Bits or Fewer"));}
        if let Some(hz)=self.cutoff_hz {notes.push(format!("Sharp Cutoff Near {:.1} kHz",f64::from(hz)/1000.));}
        if self.padded_from.is_some() || self.cutoff_hz.is_some(){notes.push("Source Clues Are Inconclusive".into());}
        notes.join(" · ")
    }
}
mod spectrogram;
use spectrogram::Capture;
pub use spectrogram::{Analysis, HIGHEST_DB, LOWEST_DB, Look, Palette, Preferences, SPECTROGRAM_BANDS, Spectrogram, WINDOW_SIZES, WindowFunction};

#[derive(Clone, Debug)]
pub struct Report {
    pub sample_rate: u32,
    pub bits: u32,
    pub channels: usize,
    pub md5_verified: bool,
    pub padded_from: Option<u32>,
    pub cutoff_hz: Option<u32>,
    pub spectrogram: Option<Arc<Spectrogram>>,
}

pub struct Entry {
    pub path: PathBuf,
    pub result: Option<Result<Report, String>>,
}

#[derive(Default)]
pub struct Checker {
    pub entries: Vec<Entry>,
    pub detail: Option<Detail>,
    /// How spectrograms are computed and coloured, for every file. Kept in the app's settings.
    pub analysis: Analysis,
    pub look: Look,
    pub options_open: bool,
    /// The spectrogram of a single file being computed again with other settings.
    redraw: Option<Worker<Result<Report, String>>>,
    batch: Option<Worker<(usize, Result<Report, String>)>>,
}

pub struct Detail {
    pub index: usize,
    pub report: Option<Result<Report, String>>,
    worker: Option<Worker<Result<Report, String>>>,
}

struct Worker<T> {
    results: Receiver<T>,
    cancelled: Arc<AtomicBool>,
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Checker {
    /// Leaves a check running that never reports, for a scene.
    pub fn hold_batch(&mut self) {
        let (send, results) = std::sync::mpsc::channel();
        std::mem::forget(send);
        if let Some(last) = self.entries.last_mut() {
            last.result = None;
        }
        self.batch = Some(Worker { results, cancelled: Arc::default() });
    }

    pub fn running(&self) -> bool {
        self.batch.is_some()
    }

    pub fn start(&mut self, paths: Vec<PathBuf>, waker: Option<crate::compat::Waker>) -> Result<(), String> {
        if self.running() {
            return Err("Finish or cancel the current check before choosing new files.".into());
        }
        let mut unique = BTreeSet::new();
        let entries: Vec<_> = paths.into_iter()
            .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("flac")))
            .filter(|path| unique.insert(path.clone()))
            .map(|path| Entry { path, result: None })
            .collect();
        if entries.is_empty() {
            return Err("Choose one or more FLAC files.".into());
        }
        let paths: Vec<_> = entries.iter().map(|entry| entry.path.clone()).collect();
        let draw = (entries.len() == 1).then_some(self.analysis);
        let (send, results) = channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = cancelled.clone();
        thread::Builder::new().name("flac-checker".into()).spawn(move || {
            let wake = || { if let Some(waker) = &waker { waker(); } };
            let fft = FftPlanner::new().plan_fft_forward(WINDOW);
            for (index, path) in paths.iter().enumerate() {
                if worker_cancelled.load(Ordering::Relaxed) {
                    break;
                }
                let result = check(path, fft.clone(), draw, &worker_cancelled);
                if send.send((index, result)).is_err() {
                    break;
                }
                wake();
            }
            drop(send);
            wake();
        }).map_err(|error| format!("Could not start Verifier: {error}"))?;
        self.entries = entries;
        self.detail = None;
        self.redraw = None;
        self.batch = Some(Worker { results, cancelled });
        Ok(())
    }

    pub fn open_detail(&mut self, index: usize, waker: Option<crate::compat::Waker>) {
        let Some(entry) = self.entries.get(index) else { return };
        let Some(result) = &entry.result else { return };
        let mut detail = Detail { index, report: None, worker: None };
        match result {
            Ok(report) if report.spectrogram.is_none() => detail.start(entry.path.clone(), self.analysis, waker),
            result => detail.report = Some(result.clone()),
        }
        self.detail = Some(detail);
    }

    /// Computes the spectrogram on screen with other settings. The old one stays until the new
    /// one is ready.
    pub fn set_analysis(&mut self, analysis: Analysis, waker: Option<crate::compat::Waker>) {
        if self.analysis == analysis {
            return;
        }
        self.analysis = analysis;
        if let Some(detail) = &mut self.detail {
            if let Some(entry) = self.entries.get(detail.index) {
                detail.start(entry.path.clone(), analysis, waker);
            }
        } else if let [Entry { path, result: Some(Ok(_)) }] = self.entries.as_mut_slice() {
            match spawn_spectrogram(path.clone(), analysis, waker) {
                Ok(worker) => self.redraw = Some(worker),
                Err(error) => self.entries[0].result = Some(Err(error)),
            }
        }
    }

    /// Whether the spectrogram on screen is about to be replaced.
    pub fn redrawing(&self) -> bool {
        self.redraw.is_some() || self.detail.as_ref().is_some_and(|detail| detail.worker.is_some())
    }

    pub fn cancel(&mut self) {
        self.poll();
        self.batch = None;
    }

    pub fn clear(&mut self) {
        self.batch = None;
        self.redraw = None;
        self.entries.clear();
        self.detail = None;
    }

    pub fn poll(&mut self) -> bool {
        let batch_changed = self.poll_batch();
        let detail_changed = self.detail.as_mut().is_some_and(Detail::poll);
        let redrawn = finished(&mut self.redraw);
        let redraw_changed = redrawn.is_some();
        if let (Some(result), Some(entry)) = (redrawn, self.entries.first_mut()) {
            entry.result = Some(result);
        }
        batch_changed || detail_changed || redraw_changed
    }

    fn poll_batch(&mut self) -> bool {
        let Some(batch) = &self.batch else { return false };
        let mut changed = false;
        loop {
            match batch.results.try_recv() {
                Ok((index, result)) => {
                    self.entries[index].result = Some(result);
                    changed = true;
                }
                Err(TryRecvError::Empty) => return changed,
                Err(TryRecvError::Disconnected) => {
                    self.batch = None;
                    return true;
                }
            }
        }
    }
}

impl Detail {
    fn start(&mut self, path: PathBuf, analysis: Analysis, waker: Option<crate::compat::Waker>) {
        match spawn_spectrogram(path, analysis, waker) {
            Ok(worker) => self.worker = Some(worker),
            Err(error) => self.report = Some(Err(error)),
        }
    }

    fn poll(&mut self) -> bool {
        let result = finished(&mut self.worker);
        let changed = result.is_some();
        if changed {
            self.report = result;
        }
        changed
    }
}

fn spawn_spectrogram(path: PathBuf, analysis: Analysis, waker: Option<crate::compat::Waker>) -> Result<Worker<Result<Report, String>>, String> {
    let (send, results) = channel();
    let cancelled = Arc::new(AtomicBool::new(false));
    let worker_cancelled = cancelled.clone();
    thread::Builder::new().name("flac-spectrogram".into()).spawn(move || {
        let fft = FftPlanner::new().plan_fft_forward(WINDOW);
        let result = check(&path, fft, Some(analysis), &worker_cancelled);
        if send.send(result).is_ok() && let Some(waker) = waker { waker(); }
    }).map_err(|error| format!("Could not start the spectrogram: {error}"))?;
    Ok(Worker { results, cancelled })
}

/// The result of `worker` once it is done, which also ends it.
fn finished(worker: &mut Option<Worker<Result<Report, String>>>) -> Option<Result<Report, String>> {
    let result = match worker.as_ref()?.results.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err("The spectrogram could not be generated.".into()),
    };
    *worker = None;
    Some(result)
}

fn check(path: &Path, fft: Arc<dyn Fft<f32>>, draw: Option<Analysis>, cancelled: &AtomicBool) -> Result<Report, String> {
    analyze(path, fft, draw, cancelled, None)
}

pub fn loudness(path: &Path) -> Result<ebur128::EbuR128,String> {
    let mut meter = None;
    analyze(path,FftPlanner::new().plan_fft_forward(WINDOW),None,&AtomicBool::new(false),Some(&mut meter))?;
    meter.ok_or_else(||"No audio to measure".to_owned())
}

fn analyze(path: &Path, fft: Arc<dyn Fft<f32>>, draw: Option<Analysis>, cancelled: &AtomicBool, mut loudness: Option<&mut Option<ebur128::EbuR128>>) -> Result<Report, String> {
    if std::fs::metadata(path).is_ok_and(|metadata| !metadata.is_file()) {
        return Err("Choose an audio file.".into());
    }
    let file = File::open(path).map_err(|error| format!("Could not open file: {error}"))?;
    let source = MediaSourceStream::new(Box::new(file), Default::default());
    let mut reader = FlacReader::try_new(source, Default::default()).map_err(|error| error.to_string())?;
    let track = reader.tracks().first().ok_or("No FLAC audio stream")?;
    let info = track.codec_params.as_ref().and_then(|params| params.audio())
        .and_then(|codec| codec.extra_data.as_deref()).ok_or("Missing FLAC stream parameters")?;
    let info = StreamInfo::parse(info).map_err(|error| error.to_string())?;
    let (sample_rate, bits, channels) = (info.sample_rate, info.bits_per_sample, info.channels as usize);
    if sample_rate == 0 || !(4..=32).contains(&bits) || !(1..=8).contains(&channels) {
        return Err("Invalid FLAC stream parameters.".into());
    }
    let checksum = (info.md5 != [0; 16]).then_some(info.md5);
    let expected_frames = info.total_samples;
    // Keep the streaming demuxer, and decode frames with a codec that supports 33-bit stereo side channels.
    let mut decoder = FrameDecoder::new(info).map_err(|error| error.to_string())?;
    let mut audio = vec![Vec::new(); channels];
    let mut capture = draw.map(|analysis| Capture::new(sample_rate, channels, expected_frames, analysis));
    let mut spectrum = Spectrum::new(sample_rate, channels, fft);
    let mut digest = Md5::new();
    let mut pcm = Vec::new();
    let sample_width = bits.div_ceil(8) as usize;
    let scale = 1.0 / (1u64 << (bits - 1)) as f32;
    let mut samples = Vec::new();
    if let Some(meter) = loudness.as_mut() {
        use ebur128::{EbuR128, Mode};
        **meter = Some(EbuR128::new(channels as u32, sample_rate, Mode::I | Mode::SAMPLE_PEAK).map_err(|e|e.to_string())?);
    }
    let mut frames = 0u64;
    let mut sample_bits = 0i32;
    while !cancelled.load(Ordering::Relaxed) {
        let Some(packet) = reader.next_packet().map_err(|error| error.to_string())? else { break };
        if packet.pts != Timestamp::new(frames as i64) {
            return Err("The FLAC stream has missing or out-of-order audio frames.".into());
        }
        audio.iter_mut().for_each(Vec::clear);
        let (size, bytes) = decoder.decode_frame(&packet.data, &mut audio).map_err(|error| error.to_string())?;
        if bytes != packet.data.len() {
            return Err("The FLAC packet contains unexpected data after the audio frame.".into());
        }
        if checksum.is_some() {
            // FLAC hashes the interleaved, sign-extended PCM in little-endian sample order.
            pcm.clear();
            pcm.reserve(size * channels * sample_width);
            for index in 0..size {
                for channel in &audio {
                    pcm.extend_from_slice(&channel[index].to_le_bytes()[..sample_width]);
                }
            }
            digest.update(&pcm);
        }
        if bits >= 24 {
            sample_bits |= audio.iter().flatten().fold(0, |all_bits, sample| all_bits | sample);
        }
        spectrum.add(&audio, size, scale);
        if let Some(Some(meter)) = loudness.as_deref_mut() {
            samples.clear();
            for i in 0..size {for channel in &audio {samples.push(channel[i] as f32 * scale);}}
            meter.add_frames_f32(&samples).map_err(|e|e.to_string())?;
        }
        if let Some(capture) = &mut capture {
            capture.add(&audio, size, scale);
        }
        frames += size as u64;
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err("Check cancelled.".into());
    }
    if frames == 0 || expected_frames != 0 && frames != expected_frames {
        return Err("The FLAC stream is empty or has an unexpected sample count.".into());
    }
    if checksum.is_some_and(|expected| <[u8; 16]>::from(digest.finalize()) != expected) {
        return Err("The decoded audio does not match the FLAC MD5 checksum.".into());
    }
    let used_bits = bits.saturating_sub(sample_bits.trailing_zeros());
    let padded_from = (bits >= 24 && used_bits > 0 && used_bits + 8 <= bits).then_some(used_bits);
    let cutoff_hz = spectrum.cutoff();
    Ok(Report {
        sample_rate, bits, channels, md5_verified: checksum.is_some(), padded_from, cutoff_hz,
        spectrogram: capture.map(|capture| Arc::new(capture.finish(frames))),
    })
}

const WINDOW: usize = 4096;

struct WindowFft {
    fft: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    bins: Vec<Complex32>,
    window: Vec<f32>,
}

impl WindowFft {
    /// Takes as many samples at a time as `fft` is long.
    fn new(fft: Arc<dyn Fft<f32>>, function: WindowFunction) -> Self {
        let size = fft.len();
        Self {
            scratch: vec![Complex32::default(); fft.get_inplace_scratch_len()],
            fft,
            bins: vec![Complex32::default(); size],
            window: (0..size).map(|i| function.weight(i as f32 / size as f32)).collect(),
        }
    }

    fn transform(&mut self, samples: &[f32]) -> &[Complex32] {
        let count = samples.len();
        for (index, (bin, sample)) in self.bins.iter_mut().zip(samples).enumerate() {
            let weight = if count == 1 { 1.0 } else { self.window[index * self.window.len() / count] };
            *bin = Complex32::new(sample * weight, 0.0);
        }
        self.bins[count..].fill(Complex32::default());
        self.fft.process_with_scratch(&mut self.bins, &mut self.scratch);
        &self.bins[..self.window.len() / 2]
    }
}

struct Spectrum {
    transform: WindowFft,
    peaks: Vec<f32>,
    samples: Vec<Vec<f32>>,
    sample_rate: u32,
    skip: usize,
    active_windows: usize,
}

impl Spectrum {
    fn new(sample_rate: u32, channels: usize, fft: Arc<dyn Fft<f32>>) -> Self {
        Self {
            transform: WindowFft::new(fft, WindowFunction::Hann),
            peaks: vec![0.0; WINDOW / 2],
            samples: (0..channels).map(|_| Vec::with_capacity(WINDOW)).collect(),
            sample_rate,
            skip: 0,
            active_windows: 0,
        }
    }

    fn add(&mut self, audio: &[Vec<i32>], frames: usize, scale: f32) {
        let mut offset = 0;
        while offset < frames {
            let skipped = self.skip.min(frames - offset);
            self.skip -= skipped;
            offset += skipped;
            let count = (WINDOW - self.samples[0].len()).min(frames - offset);
            for (samples, plane) in self.samples.iter_mut().zip(audio) {
                samples.extend(plane[offset..offset + count].iter().map(|&sample| sample as f32 * scale));
            }
            offset += count;
            if self.samples[0].len() == WINDOW {
                self.add_window();
                self.skip = (self.sample_rate as usize / 4).saturating_sub(WINDOW);
            }
        }
    }

    fn add_window(&mut self) {
        let mut active = false;
        for samples in &mut self.samples {
            let mean_square = samples.iter().map(|sample| sample * sample).sum::<f32>() / WINDOW as f32;
            if mean_square >= 1e-6 {
                active = true;
                // Normalize to window energy so louder passages do not mask real high frequencies.
                let power = mean_square * (WINDOW as f32).powi(2);
                for (peak, bin) in self.peaks.iter_mut().zip(self.transform.transform(samples)) {
                    *peak = peak.max(bin.norm_sqr() / power);
                }
            }
            samples.clear();
        }
        self.active_windows += usize::from(active);
    }

    fn cutoff(&self) -> Option<u32> {
        if self.active_windows < 6 {
            return None;
        }
        let hz_per_bin = self.sample_rate as f32 / WINDOW as f32;
        let bins = |hz: f32| (hz / hz_per_bin).round() as usize;
        let guard = bins(140.0).max(2);
        let band = bins(540.0).max(guard + 3);
        let mut upper_peaks = self.peaks.clone();
        let mut peak = 0.0f32;
        for bin in upper_peaks.iter_mut().rev() {
            peak = peak.max(*bin);
            *bin = peak;
        }
        let start = bins(12_000.0);
        let end = bins(25_000.0).min(self.peaks.len().saturating_sub(bins(1_100.0).max(guard + 1)));
        (start..end)
            .filter_map(|bin| {
                let below = &self.peaks[bin - band..bin - guard];
                let mean = below.iter().sum::<f32>() / below.len() as f32;
                let populated = below.iter().filter(|power| **power >= mean / 8.0).count();
                let above = upper_peaks[bin + guard];
                (mean >= 1e-6 && populated * 2 >= below.len() && above <= mean * 0.003)
                    .then_some((mean / above.max(1e-14), bin))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, bin)| (bin as f32 * hz_per_bin).round() as u32)
    }
}

#[cfg(test)]
#[test]
fn a_cutoff_requires_energy_below_it_and_stays_unflagged_if_high_band_is_present() {
    let mut spectrum = Spectrum::new(48_000, 1, FftPlanner::new().plan_fft_forward(WINDOW));
    spectrum.active_windows = 8;
    let edge = 16_000 * WINDOW / 48_000;
    spectrum.peaks[..edge].fill(0.001);
    assert!(spectrum.cutoff().is_some_and(|hz| hz.abs_diff(16_000) < 250));
    spectrum.peaks[edge + 100] = 0.0001;
    assert_eq!(spectrum.cutoff(), None);
}
