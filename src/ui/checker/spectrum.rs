//! The spectrogram of the Verifier: its picture with axes, the settings it is drawn with, and
//! the same picture saved as a PNG.

use super::super::kit::{self, pal};
use super::super::icons;
use super::format_report;
use crate::flac_checker::{Analysis, HIGHEST_DB, LOWEST_DB, Look, Palette, Preferences, Report, SPECTROGRAM_BANDS, Spectrogram, WINDOW_SIZES, WindowFunction};
use cpui::{Bitmap, Sizing, Ui};
use std::path::Path;
use std::sync::LazyLock;

/// Width of the frequency labels, and the gap between them and the plot.
const LABELS: f32 = 60.0;
const LABEL_HEIGHT: f32 = 14.0;
/// Size of a saved picture.
const PICTURE: (f32, f32) = (1600.0, 900.0);

/// The settings a spectrogram is shown with.
#[derive(Clone, Copy)]
pub struct View {
    pub analysis: Analysis,
    pub look: Look,
    /// Whether the settings are open.
    pub open: bool,
    /// Whether another spectrogram is on its way.
    pub redrawing: bool,
}

pub enum Change {
    Analysis(Analysis),
    Look(Look),
    Restore,
    Options,
    Save,
}

/// The spectrogram with its buttons and settings, its plot `height` tall.
pub fn show(ui: &mut Ui<'_>, report: &Report, spectrum: &Spectrogram, view: View, height: f32) -> Option<Change> {
    let mut change = None;
    ui.key("flac-spectrum", |ui| {
        ui.column().w_fill().gap(10).children(|ui| {
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    kit::section_label(ui, "Spectrogram");
                    if view.redrawing {
                        ui.spinner().size(12);
                    }
                });
                legend(ui, view.look);
                let changed = Preferences { analysis: view.analysis, look: view.look } != Preferences::default();
                if kit::icon_button_if(ui, "flac-restore", icons::ROTATE_CCW, "Restore Default Settings", pal().text_muted, changed).clicked() {
                    change = Some(Change::Restore);
                }
                if kit::icon_button(ui, "flac-spectrum-options", icons::SETTINGS, "Spectrogram Settings").clicked() {
                    change = Some(Change::Options);
                }
                if kit::icon_button(ui, "flac-save-image", icons::IMAGE_DOWN, "Save as Image").clicked() {
                    change = Some(Change::Save);
                }
            });
            if view.open {
                change = options(ui, report.channels, view).or(change.take());
            }
            chart(ui, spectrum, report.sample_rate, view.look, height);
        });
    });
    change
}

/// Room the open settings take in a window `width` wide.
pub fn options_height(view: View, width: f32) -> f32 {
    match view.open {
        false => 0.0,
        true if width < 1000.0 => 170.0,
        true => 114.0,
    }
}

fn options(ui: &mut Ui<'_>, channels: usize, view: View) -> Option<Change> {
    let (mut analysis, mut look) = (view.analysis, view.look);
    let mut channel = analysis.channel_of(channels);
    let (mut computed, mut coloured) = (false, false);
    ui.key("flac-spectrum-settings", |ui| {
        ui.row().w_fill().gap_x(20).gap_y(10).flex_wrap().children(|ui| {
            if channels > 1 {
                let names: Vec<String> = match channels {
                    2 => vec!["Left".into(), "Right".into()],
                    _ => (1..=channels).map(|channel| channel.to_string()).collect(),
                };
                let mut items = vec![(None, "All")];
                items.extend(names.iter().enumerate().map(|(index, name)| (Some(index), name.as_str())));
                // A file without the chosen channel leaves the choice as it is.
                if option(ui, "Channel", "flac-channel", &mut channel, &items) {
                    analysis.channel = channel;
                    computed = true;
                }
            }
            let sizes = WINDOW_SIZES.map(|size| size.to_string());
            let items: Vec<_> = WINDOW_SIZES.iter().zip(&sizes).map(|(&size, name)| (size, name.as_str())).collect();
            computed |= option(ui, "Window Size", "flac-window", &mut analysis.window, &items);
            let functions = [WindowFunction::Hann, WindowFunction::Hamming, WindowFunction::BlackmanHarris].map(|f| (f, function_name(f)));
            computed |= option(ui, "Window", "flac-function", &mut analysis.function, &functions);
            coloured |= option(ui, "Lowest dBFS", "flac-low", &mut look.low, &levels(&LOWEST_DB.map(|db| (db, db.to_string()))));
            coloured |= option(ui, "Highest dBFS", "flac-high", &mut look.high, &levels(&HIGHEST_DB.map(|db| (db, db.to_string()))));
            let palettes = [(Palette::Spectrum, "Spectrum"), (Palette::Heat, "Heat"), (Palette::Mono, "Mono")];
            coloured |= option(ui, "Colors", "flac-palette", &mut look.palette, &palettes);
        });
    });
    if computed {
        Some(Change::Analysis(analysis))
    } else {
        coloured.then_some(Change::Look(look))
    }
}

fn levels(names: &[(i32, String)]) -> Vec<(i32, &str)> {
    names.iter().map(|(db, name)| (*db, name.as_str())).collect()
}

fn option<V: PartialEq + Clone>(ui: &mut Ui<'_>, label: &str, key: &str, value: &mut V, items: &[(V, &str)]) -> bool {
    let mut changed = false;
    ui.column().gap(5).children(|ui| {
        ui.text(label).text_size(11).text_color(pal().text_muted);
        changed = kit::tabs(ui, key, label, value, items);
    });
    changed
}

fn function_name(function: WindowFunction) -> &'static str {
    match function {
        WindowFunction::Hann => "Hann",
        WindowFunction::Hamming => "Hamming",
        WindowFunction::BlackmanHarris => "Blackman-Harris",
    }
}

fn legend(ui: &mut Ui<'_>, look: Look) {
    let p = pal();
    ui.text(format!("{} dBFS", look.low)).text_size(11).text_color(p.text_muted);
    ui.row().size(96, 10).rounded(3).overflow_hidden().children(|ui| {
        ui.image(legend_bitmap(look.palette)).size(96, 10);
    });
    ui.text(format!("{} dBFS", look.high)).text_size(11).text_color(p.text_muted);
}

/// The picture between a frequency and a time axis.
fn chart(ui: &mut Ui<'_>, spectrum: &Spectrogram, sample_rate: u32, look: Look, height: f32) {
    let p = pal();
    let nyquist = f64::from(sample_rate) / 2.0;
    let width = (ui.available_width() - LABELS).max(100.0);
    let plot = picture(spectrum, look);
    let half = LABEL_HEIGHT / 2.0;
    ui.column().w_fill().py(half).children(|ui| {
        ui.row().w_fill().children(|ui| {
            ui.column().w(LABELS).h(height).children(|ui| {
                for hz in frequency_ticks(nyquist, height) {
                    let y = height * (1.0 - (hz / nyquist) as f32);
                    ui.row().absolute().left(0).top(y - half).size(LABELS - 10.0, LABEL_HEIGHT).justify_end().items_center().children(|ui| {
                        ui.text(frequency_label(hz)).text_size(11).text_color(p.text_muted).tabular_nums(true);
                    });
                    ui.row().absolute().left(LABELS - 6.0).top((y - 0.5).clamp(0.0, height - 1.0)).size(4, 1).bg(p.text_dim).children(|_| {});
                }
            });
            ui.key("flac-spectrum-plot", |ui| {
                ui.row().w_fill().h(height).rounded(3).overflow_hidden().border(1, p.separator).children(|ui| {
                    ui.image(&plot).size(Sizing::Grow(1.0), height).alt("Audio Level in dBFS by Frequency and Time");
                });
            });
        });
        ui.row().w_fill().h(LABEL_HEIGHT + 8.0).children(|ui| {
            let duration = spectrum.duration_seconds;
            for time in time_ticks(duration, width) {
                let x = LABELS + if duration > 0.0 { width * (time / duration) as f32 } else { 0.0 };
                ui.row().absolute().left((x - 0.5).min(LABELS + width - 1.0)).top(2).size(1, 4).bg(p.text_dim).children(|_| {});
                // The last label ends with the plot.
                let left = (x - 30.0).min(LABELS + width - 60.0);
                let end = x + 30.0 > LABELS + width;
                ui.row().absolute().left(left).top(8).size(60, LABEL_HEIGHT).items_center().when(end, |c| c.justify_end()).when(!end, |c| c.justify_center()).children(|ui| {
                    ui.text(time_label(time, duration)).text_size(11).text_color(p.text_muted).tabular_nums(true);
                });
            }
        });
    });
}

/// Multiples of the smallest of `steps` that keeps ticks `gap` pixels apart, and the end itself,
/// which takes the place of a tick closer to it than `room`.
fn ticks(end: f64, pixels: f32, gap: f32, room: f32, steps: &[f64]) -> Vec<f64> {
    if end <= 0.0 {
        return vec![0.0];
    }
    let scale = f64::from(pixels) / end;
    let step = steps.iter().copied().find(|step| step * scale >= f64::from(gap)).unwrap_or(end);
    let mut ticks: Vec<f64> = (0..).map(|n| f64::from(n) * step).take_while(|at| *at == 0.0 || (end - at) * scale >= f64::from(room)).collect();
    ticks.push(end);
    ticks
}

fn frequency_ticks(nyquist: f64, height: f32) -> Vec<f64> {
    ticks(nyquist, height, 30.0, LABEL_HEIGHT, &[100.0, 200.0, 500.0, 1_000.0, 2_000.0, 5_000.0, 10_000.0, 20_000.0, 50_000.0, 100_000.0])
}

fn time_ticks(duration: f64, width: f32) -> Vec<f64> {
    const LONG: [f64; 13] = [1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1_200.0, 1_800.0, 3_600.0];
    const SHORT: [f64; 12] = [0.0001, 0.0002, 0.0005, 0.001, 0.002, 0.005, 0.01, 0.02, 0.1, 0.2, 0.5, 1.0];
    ticks(duration, width, 64.0, 45.0, if duration < 10.0 { &SHORT } else { &LONG })
}

fn frequency_label(hz: f64) -> String {
    if hz == 0.0 {
        return "0 Hz".into();
    }
    let khz = format!("{:.1}", hz / 1_000.0);
    format!("{} kHz", khz.strip_suffix(".0").unwrap_or(&khz))
}

fn time_label(time: f64, duration: f64) -> String {
    if duration < 0.1 {
        format!("{:.1} ms", time * 1000.0)
    } else if duration < 10.0 {
        format!("{time:.1} s")
    } else {
        let seconds = time.round() as u64;
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

static PALETTES: LazyLock<[[[u8; 4]; 256]; 3]> = LazyLock::new(|| {
    let spectrum: [(usize, [u8; 3]); 9] = [
        (0, [9, 11, 34]),
        (42, [22, 25, 108]),
        (82, [24, 67, 200]),
        (119, [0, 151, 235]),
        (153, [0, 208, 194]),
        (181, [116, 226, 72]),
        (211, [255, 221, 44]),
        (238, [252, 112, 31]),
        (255, [220, 31, 34]),
    ];
    let heat: [(usize, [u8; 3]); 6] =
        [(0, [0, 0, 0]), (60, [48, 12, 84]), (120, [150, 28, 92]), (180, [236, 88, 40]), (225, [255, 196, 60]), (255, [255, 255, 236])];
    let mono: [(usize, [u8; 3]); 2] = [(0, [0, 0, 0]), (255, [255, 255, 255])];
    [blend(&spectrum), blend(&heat), blend(&mono)]
});

/// A palette of 256 colours through `stops`.
fn blend(stops: &[(usize, [u8; 3])]) -> [[u8; 4]; 256] {
    let mut palette = [[0, 0, 0, 255]; 256];
    for [(start, a), (end, b)] in stops.array_windows::<2>().copied() {
        for (offset, rgba) in palette[start..=end].iter_mut().enumerate() {
            let fraction = offset as f32 / (end - start) as f32;
            for (index, value) in rgba[..3].iter_mut().enumerate() {
                *value = (f32::from(a[index]) * (1.0 - fraction) + f32::from(b[index]) * fraction).round() as u8;
            }
        }
    }
    palette
}

fn legend_bitmap(palette: Palette) -> &'static Bitmap {
    static BARS: LazyLock<Vec<Bitmap>> = LazyLock::new(|| {
        PALETTES.iter().map(|palette| Bitmap::from_rgba(256, 1, palette.iter().flatten().copied().collect::<Vec<u8>>()).expect("legend size")).collect()
    });
    &BARS[palette as usize]
}

/// The spectrogram as a bitmap, highest band on top; built again only for another look.
fn picture(spectrum: &Spectrogram, look: Look) -> Bitmap {
    let mut kept = spectrum.picture.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((_, bitmap)) = kept.as_ref().filter(|(drawn, _)| *drawn == look) {
        return bitmap.clone();
    }
    let palette = &PALETTES[look.palette as usize];
    let colors: [[u8; 4]; 256] = std::array::from_fn(|level| palette[usize::from(look.shade(level as u8))]);
    let width = spectrum.columns.len().max(1);
    let mut rgba = Vec::with_capacity(width * SPECTROGRAM_BANDS * 4);
    for band in (0..SPECTROGRAM_BANDS).rev() {
        if spectrum.columns.is_empty() {
            rgba.extend_from_slice(&colors[0]);
        }
        for column in &spectrum.columns {
            rgba.extend_from_slice(&colors[usize::from(column[band])]);
        }
    }
    let bitmap = Bitmap::from_rgba(width as u32, SPECTROGRAM_BANDS as u32, rgba).expect("spectrogram size");
    *kept = Some((look, bitmap.clone()));
    bitmap
}

/// A saved picture: the file's name and findings above its spectrogram.
struct Sheet {
    name: String,
    report: Report,
    spectrum: std::sync::Arc<Spectrogram>,
    view: View,
}

impl cpui::App for Sheet {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let p = pal();
        let analysis = self.view.analysis;
        let channel = match (analysis.channel_of(self.report.channels), self.report.channels) {
            (None, _) => String::new(),
            (Some(channel), 2) => format!("  ·  {} Channel", ["Left", "Right"][channel]),
            (Some(channel), _) => format!("  ·  Channel {}", channel + 1),
        };
        let detail = format!("{}  ·  {} {}{channel}", format_report(&self.report), analysis.window, function_name(analysis.function));
        ui.column().fill().p(24).gap(12).bg(p.card).children(|ui| {
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.column().w_fill().min_w(0).gap(3).children(|ui| {
                    ui.text(&self.name).text_size(18).font_semibold().text_color(p.text).truncate();
                    ui.text(&detail).text_color(p.text_muted).truncate();
                });
                legend(ui, self.view.look);
            });
            chart(ui, &self.spectrum, self.report.sample_rate, self.view.look, PICTURE.1 - 48.0 - 12.0 - 48.0 - 36.0);
        });
    }
}

/// Saves the spectrogram of `report` as a PNG at `out`.
pub fn save(name: &str, report: &Report, view: View, out: &Path) -> Result<(), String> {
    let spectrum = report.spectrogram.clone().ok_or("There is no spectrogram to save.")?;
    let mut target = cpui::Offscreen::with_fonts(PICTURE.0, PICTURE.1, 1.0, &crate::fonts()).map_err(|error| error.to_string())?;
    let mut ctx = cpui::Context::new(pal().theme());
    let mut sheet = Sheet { name: name.to_owned(), report: report.clone(), spectrum, view };
    // The second frame knows the sizes measured by the first.
    ctx.frame(&mut target, &mut sheet);
    target.invalidate();
    ctx.frame(&mut target, &mut sheet);
    crate::save_png(target.snapshot(), out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_palette_starts_dark_and_shows_louder_levels_lighter_than_silence() {
        let lightness = |[r, g, b, _]: [u8; 4]| 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        for palette in PALETTES.iter() {
            let silence = lightness(palette[0]);
            assert!(silence < 16.0 && lightness(palette[255]) > silence + 40.0, "{:?} to {:?}", palette[0], palette[255]);
            assert!(palette[1..].iter().all(|color| color[3] == 255 && lightness(*color) >= silence));
        }
    }

    #[test]
    fn axes_have_round_steps_and_end_where_the_audio_does() {
        assert_eq!(frequency_ticks(22_050.0, 220.0), [0.0, 5_000.0, 10_000.0, 15_000.0, 20_000.0, 22_050.0]);
        assert_eq!(frequency_ticks(96_000.0, 220.0).last(), Some(&96_000.0));
        assert_eq!(time_ticks(198.0, 600.0).iter().map(|t| time_label(*t, 198.0)).collect::<Vec<_>>(), [
            "0:00", "0:30", "1:00", "1:30", "2:00", "2:30", "3:00", "3:18"
        ]);
        assert_eq!(time_ticks(0.0, 600.0), [0.0]);
        assert_eq!(frequency_label(22_050.0), "22.1 kHz");
        assert_eq!(frequency_label(500.0), "0.5 kHz");
    }
}
