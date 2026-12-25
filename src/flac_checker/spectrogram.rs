//! Overlapping windows for display, independent of the sampled cutoff check.

use super::WindowFft;
use rustfft::{FftPlanner, num_complex::Complex32};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

pub const SPECTROGRAM_BANDS: usize = 1024;
/// The quietest level a column holds. What is shown starts at [`Look::low`].
pub const SPECTROGRAM_FLOOR_DB: f32 = -140.0;
const MAX_COLUMNS: usize = 1536;
type Column = [u8; SPECTROGRAM_BANDS];

/// Samples per window. The shortest still gives every band a frequency of its own.
pub const WINDOW_SIZES: [usize; 4] = [2048, 4096, 8192, 16384];
/// The ends to choose from for the range shown, in dBFS.
pub const LOWEST_DB: [i32; 4] = [-140, -120, -100, -80];
pub const HIGHEST_DB: [i32; 3] = [-40, -20, 0];

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowFunction {
    #[default]
    Hann,
    Hamming,
    BlackmanHarris,
}

impl WindowFunction {
    /// The weight at `at`, from 0 to 1 across the window.
    pub(super) fn weight(self, at: f32) -> f32 {
        let turn = std::f32::consts::TAU * at;
        match self {
            Self::Hann => 0.5 - 0.5 * turn.cos(),
            Self::Hamming => 0.54 - 0.46 * turn.cos(),
            Self::BlackmanHarris => 0.35875 - 0.48829 * turn.cos() + 0.14128 * (2.0 * turn).cos() - 0.01168 * (3.0 * turn).cos(),
        }
    }

    /// The mean weight: how much of a steady tone's level the window keeps.
    fn mean(self) -> f32 {
        match self {
            Self::Hann => 0.5,
            Self::Hamming => 0.54,
            Self::BlackmanHarris => 0.35875,
        }
    }
}

/// What a spectrogram is computed from. A change needs the file again.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct Analysis {
    /// One channel, or the louder of all at each point.
    pub channel: Option<usize>,
    pub window: usize,
    pub function: WindowFunction,
}

impl Default for Analysis {
    fn default() -> Self {
        Self { channel: None, window: super::WINDOW, function: WindowFunction::Hann }
    }
}

impl Analysis {
    /// The channel used for a file with `channels`: all when it lacks the chosen one.
    pub fn channel_of(&self, channels: usize) -> Option<usize> {
        self.channel.filter(|&channel| channel < channels)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Palette {
    #[default]
    Spectrum,
    Heat,
    Mono,
}

/// How levels turn into colours: the range shown in dBFS and the palette.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct Look {
    pub low: i32,
    pub high: i32,
    pub palette: Palette,
}

impl Default for Look {
    fn default() -> Self {
        Self { low: -120, high: 0, palette: Palette::Spectrum }
    }
}

impl Look {
    /// Where a stored level falls in the range shown, from 0 to 255.
    pub fn shade(&self, level: u8) -> u8 {
        let db = SPECTROGRAM_FLOOR_DB * (1.0 - f32::from(level) / 255.0);
        (255.0 * ((db - self.low as f32) / (self.high - self.low) as f32).clamp(0.0, 1.0)).round() as u8
    }
}

/// The Verifier's settings as kept between runs.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct Preferences {
    pub analysis: Analysis,
    pub look: Look,
}

impl Preferences {
    /// Reads saved settings; a part with a value that cannot be chosen gets its defaults.
    pub fn from_json(json: &serde_json::Value) -> Self {
        let analysis = Analysis::deserialize(&json["analysis"]).ok().filter(|analysis| WINDOW_SIZES.contains(&analysis.window));
        let look = Look::deserialize(&json["look"]).ok().filter(|look| LOWEST_DB.contains(&look.low) && HIGHEST_DB.contains(&look.high));
        Self { analysis: analysis.unwrap_or_default(), look: look.unwrap_or_default() }
    }
}

#[derive(Debug)]
pub struct Spectrogram {
    pub duration_seconds: f64,
    pub columns: Vec<Column>,
    /// The picture last drawn and the look it has.
    pub(crate) picture: Mutex<Option<(Look, cpui::Bitmap)>>,
}

impl Spectrogram {
    pub fn new(duration_seconds: f64, columns: Vec<Column>) -> Self {
        Self { duration_seconds, columns, picture: Mutex::new(None) }
    }
}

pub(super) struct Capture {
    transform: WindowFft,
    samples: Vec<Vec<f32>>,
    channel: Option<usize>,
    window: usize,
    mean_weight: f32,
    rate: u32,
    hop: usize,
    expected_windows: Option<u64>,
    columns: Vec<Column>,
    windows: u64,
    windows_per_column: u64,
}

impl Capture {
    pub fn new(rate: u32, channels: usize, expected_frames: u64, analysis: Analysis) -> Self {
        let window = analysis.window;
        let channel = analysis.channel_of(channels);
        let hop = (rate as usize / 80).clamp(window / 4, window / 2);
        let expected_windows = (expected_frames > 0).then(|| expected_frames.saturating_sub(window as u64).div_ceil(hop as u64) + 1);
        Self {
            transform: WindowFft::new(FftPlanner::new().plan_fft_forward(window), analysis.function),
            samples: (0..channel.map_or(channels, |_| 1)).map(|_| Vec::with_capacity(window)).collect(),
            channel,
            window,
            mean_weight: analysis.function.mean(),
            rate,
            hop,
            expected_windows,
            columns: Vec::with_capacity(expected_windows.map_or(0, |count| count.min(MAX_COLUMNS as u64) as usize)),
            windows: 0,
            windows_per_column: 1,
        }
    }

    pub fn add(&mut self, audio: &[Vec<i32>], frames: usize, scale: f32) {
        let audio = self.channel.map_or(audio, |channel| &audio[channel..=channel]);
        let mut offset = 0;
        while offset < frames {
            let count = (self.window - self.samples[0].len()).min(frames - offset);
            for (samples, plane) in self.samples.iter_mut().zip(audio) {
                samples.extend(plane[offset..offset + count].iter().map(|&sample| sample as f32 * scale));
            }
            offset += count;
            if self.samples[0].len() == self.window {
                self.push_window();
                for samples in &mut self.samples {
                    samples.copy_within(self.hop.., 0);
                    samples.truncate(self.window - self.hop);
                }
            }
        }
    }

    fn push_window(&mut self) {
        let count = self.samples[0].len();
        // A full-scale sine has a magnitude of half the window's coherent gain.
        let gain = if count == 1 { 1.0 } else { count as f32 * self.mean_weight / 2.0 };
        let mut band_power = [0.0f32; SPECTROGRAM_BANDS];
        for samples in &self.samples {
            if samples.iter().all(|&sample| sample == 0.0) {
                continue;
            }
            let bands = self.transform.transform(samples).chunks_exact(self.window / 2 / SPECTROGRAM_BANDS);
            for (power, bins) in band_power.iter_mut().zip(bands) {
                let peak = bins.iter().map(Complex32::norm_sqr).fold(0.0, f32::max);
                *power = power.max(peak);
            }
        }
        let column = band_power.map(|power| {
            let db = 10.0 * (power / (gain * gain)).log10();
            (255.0 * (1.0 - db / SPECTROGRAM_FLOOR_DB).clamp(0.0, 1.0)).round() as u8
        });
        self.push_column(column);
    }

    fn push_column(&mut self, column: Column) {
        let index = if let Some(expected) = self.expected_windows {
            // Spread the windows uniformly across the raster when STREAMINFO gives the length.
            let width = expected.min(MAX_COLUMNS as u64);
            (self.windows.min(expected - 1) * width / expected) as usize
        } else {
            if self.windows / self.windows_per_column == MAX_COLUMNS as u64 {
                // Streams without a known length keep the entire timeline at bounded memory.
                for index in 0..MAX_COLUMNS / 2 {
                    let [left, right] = [self.columns[index * 2], self.columns[index * 2 + 1]];
                    self.columns[index] = std::array::from_fn(|band| left[band].max(right[band]));
                }
                self.columns.truncate(MAX_COLUMNS / 2);
                self.windows_per_column *= 2;
            }
            (self.windows / self.windows_per_column) as usize
        };
        if let Some(current) = self.columns.get_mut(index) {
            for (level, peak) in current.iter_mut().zip(column) {
                *level = (*level).max(peak);
            }
        } else {
            self.columns.push(column);
        }
        self.windows += 1;
    }

    pub fn finish(mut self, frames: u64) -> Spectrogram {
        let buffered = self.samples[0].len();
        if buffered > 0 && (self.windows == 0 || buffered > self.window - self.hop) {
            self.push_window();
        }
        Spectrogram::new(frames as f64 / f64::from(self.rate), self.columns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: usize = 4096;
    const BINS_PER_BAND: usize = WINDOW / 2 / SPECTROGRAM_BANDS;

    fn tone(bin: usize, frames: usize) -> Vec<i32> {
        (0..frames).map(|index| {
            (10_000.0 * (std::f32::consts::TAU * (index * bin) as f32 / WINDOW as f32).sin()).round() as i32
        }).collect()
    }

    fn peak(column: &Column) -> (usize, u8) {
        column.iter().copied().enumerate().max_by_key(|(_, level)| *level).unwrap()
    }

    #[test]
    fn the_spectrogram_places_a_tone_in_its_frequency_band_at_its_level() {
        let bin = 120;
        for window in WINDOW_SIZES {
            for function in [WindowFunction::Hann, WindowFunction::Hamming, WindowFunction::BlackmanHarris] {
                let mut capture = Capture::new(48_000, 1, 16_384, Analysis { channel: None, window, function });
                capture.add(&[tone(bin, 16_384)], 16_384, 1.0 / 32768.0);
                let spectrum = capture.finish(16_384);
                let column = spectrum.columns[0];
                let (band, level) = peak(&column);
                assert_eq!(band, bin / BINS_PER_BAND, "{window} {function:?}");
                // 10000 of 32768 is -10.3 dBFS whatever the window.
                let db = SPECTROGRAM_FLOOR_DB * (1.0 - f32::from(level) / 255.0);
                assert!((db + 10.3).abs() < 0.6, "{window} {function:?} {db}");
                assert!(column[SPECTROGRAM_BANDS - 1] < 90);
            }
        }
    }

    #[test]
    fn audio_as_long_as_one_window_makes_one_column() {
        // With its length known and unknown.
        for expected in [WINDOW as u64, 0] {
            let mut capture = Capture::new(48_000, 1, expected, Analysis::default());
            capture.add(&[tone(120, WINDOW)], WINDOW, 1.0 / 32768.0);
            assert_eq!(capture.finish(WINDOW as u64).columns.len(), 1);
        }
    }

    #[test]
    fn one_channel_can_be_shown_alone() {
        let audio = [tone(120, WINDOW), tone(400, WINDOW)];
        let shown = |channel| {
            let mut capture = Capture::new(48_000, 2, WINDOW as u64, Analysis { channel, ..Default::default() });
            capture.add(&audio, WINDOW, 1.0 / 32768.0);
            capture.finish(WINDOW as u64).columns[0]
        };
        let both = shown(None);
        assert!(both[120 / BINS_PER_BAND] > 200 && both[400 / BINS_PER_BAND] > 200);
        assert_eq!(peak(&shown(Some(0))).0, 120 / BINS_PER_BAND);
        assert_eq!(peak(&shown(Some(1))).0, 400 / BINS_PER_BAND);
        // A file without the chosen channel shows all it has.
        assert_eq!(shown(Some(5)), both);
    }

    #[test]
    fn the_range_shown_spans_the_whole_palette() {
        let look = Look { low: -100, high: -20, palette: Palette::Mono };
        let level = |db: f32| (255.0 * (1.0 - db / SPECTROGRAM_FLOOR_DB)).round() as u8;
        assert_eq!((look.shade(level(-110.0)), look.shade(level(-10.0))), (0, 255));
        assert!(look.shade(level(-60.0)).abs_diff(128) <= 2);
        assert_eq!((Look::default().shade(0), Look::default().shade(255)), (0, 255));
    }

    #[test]
    fn overlapping_windows_capture_short_bursts_between_sparse_samples() {
        let frames = 12_000;
        let mut analysis = Capture::new(48_000, 1, frames as u64, Analysis::default());
        let mut audio = vec![0; frames];
        audio[6_000..7_024].copy_from_slice(&tone(120, 1024));
        analysis.add(&[audio], frames, 1.0 / 32768.0);
        let spectrum = analysis.finish(frames as u64);
        assert_eq!(spectrum.columns.len(), 9);
        assert_eq!(spectrum.columns[0], [0; SPECTROGRAM_BANDS]);
        assert!(spectrum.columns[4][120 / BINS_PER_BAND] > 150);
        assert_eq!(spectrum.columns[8], [0; SPECTROGRAM_BANDS]);
    }
}
