//! File picker and per-file results for the local FLAC checker.

use super::{theme::{FLACORA, Kit}, widgets};
use crate::{
    app::App,
    astryx::{Button, ButtonVariant, ControlSize, Divider, Spinner, chart_frame, dialog_title, file_drop_target, modal_surface},
    flac_checker::{Detail, EXTENSIONS, Entry, Report, SPECTROGRAM_BANDS, SPECTROGRAM_FLOOR_DB, Spectrogram},
    icons,
};
use rune::{El, FileDialogOptions, GrowthSpec, Pixels, Tx, col, el, row, text};
use std::{borrow::Cow, path::PathBuf, sync::LazyLock};

pub fn page(s: &App, k: &'static Kit, overlays: &mut Vec<El>) -> El {
    let entries = &s.flac_checker.entries;
    let running = s.flac_checker.running();
    let mut actions = Vec::new();
    if running {
        actions.push(widgets::button(k, "flac-cancel", "Cancel", None, ButtonVariant::Outline, |s: &mut App| s.flac_checker.cancel()));
    } else if !entries.is_empty() {
        actions.push(widgets::button(k, "flac-clear", "Clear Results", None, ButtonVariant::GhostMuted, |s: &mut App| s.flac_checker.clear()));
        actions.push(browse_button(k));
    }
    let header = widgets::page_title(k, "Verifier", actions);
    let body = if entries.is_empty() {
        let active = s.flac_drop_over;
        let title = if active { "Drop to Check" } else { "Drop FLAC Files" };
        let zone = file_drop_target(k, title, "Drop one or more .flac files here, or click to browse.", active, false)
            .key("flac-browse").label("Browse for FLAC Files").on_press_tx(browse);
        col().key("flac-empty").w_full().grow(1.0).min_h(0.0).center().child(zone)
    } else {
        let done = entries.iter().filter(|entry| entry.result.is_some()).count();
        let progress = if running {
            format!("Checked {done} of {}", entries.len())
        } else if done == 1 {
            "1 file checked".into()
        } else {
            format!("{done} files checked")
        };
        let checking = running.then_some(done);
        let batch = entries.len() > 1;
        let rows = col().key("flac-rows").w_full().growth(GrowthSpec::default()).virtual_rows(
            entries.len(),
            66.0,
            |_: &App, index| Cow::Owned(format!("flac-result-{index}")),
            move |s: &App, index| result_row(k, &s.flac_checker.entries[index], index, checking, batch),
        );
        let single_spectrum = match entries.as_slice() {
            [Entry { result: Some(Ok(report)), .. }] => report.spectrogram.as_deref().map(|spectrum| {
                widgets::card(k, "flac-spectrum-card", spectrogram(k, spectrum, report.sample_rate))
            }),
            _ => None,
        };
        if let Some(detail) = &s.flac_checker.detail
            && let Some(entry) = entries.get(detail.index)
        {
            overlays.push(file_details(k, entry, detail));
        }
        widgets::page_scroll(k, col().key("flac-results").gap(FLACORA.spacing.row)
            .child(widgets::section(k, progress, None).role("status"))
            .child(widgets::card(k, "flac-results-card", rows))
            .children(single_spectrum)
            .child(text("Source findings are estimates based on frequency cutoffs and sample padding.").font(k.ty.small).color(k.c.text_muted).wrap()))
    };

    widgets::page("flac-checker-page").child(header).child(body)
        .accepts_drag(|_: &App, paths| !paths.iter().any(|path| path.extension()
            .is_some_and(|ext| crate::store::PACKAGE_EXTENSIONS.iter().any(|package| ext.eq_ignore_ascii_case(package)))))
        .accepts_extensions(EXTENSIONS)
        .on_drop_hover(|s: &mut App, over, _| s.flac_drop_over = over)
        .on_drop_files(|s: &mut App, files, tx| start(s, files.to_vec(), tx))
}

fn browse_button(k: &Kit) -> El {
    Button::new("Choose FLAC Files…").icon(&icons::FOLDER).variant(ButtonVariant::Submit)
        .control_size(ControlSize::Regular)
        .on_press_tx(browse)
        .action().build(k).key("flac-browse")
}

fn browse(s: &mut App, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Choose FLAC Files".into(),
        directory: s.flac_checker.entries.first().and_then(|entry| entry.path.parent()).map(std::path::Path::to_path_buf),
        ..Default::default()
    }.filter("FLAC audio", EXTENSIONS);
    tx.open_files(options, |s: &mut App, result, tx| match result {
        Ok(Some(paths)) if !paths.is_empty() => start(s, paths, tx),
        Ok(_) => {}
        Err(error) => s.error(format!("FLAC file picker: {error}")),
    });
}

fn start(s: &mut App, paths: Vec<PathBuf>, tx: &mut Tx) {
    match s.flac_checker.start(paths, s.waker.clone()) {
        Ok(()) => tx.scroll_to("flac-results", 0.0, 0.0),
        Err(error) => s.warn(error),
    }
}

fn file_name(entry: &Entry) -> String {
    entry.path.file_name().unwrap_or(entry.path.as_os_str()).to_string_lossy().into_owned()
}

fn result_row(k: &Kit, entry: &Entry, index: usize, checking: Option<usize>, batch: bool) -> El {
    let name = file_name(entry);
    let (detail, status, glyph, colors) = match &entry.result {
        Some(Ok(report)) if report.padded_from.is_some() || report.cutoff_hz.is_some() => (
            format_report(report), "Review Source", &icons::TRIANGLE_ALERT, Some(k.c.warning),
        ),
        Some(Ok(report)) if report.md5_verified => (format_report(report), "Integrity OK", &icons::CIRCLE_CHECK, Some(k.c.success)),
        Some(Ok(report)) => (format_report(report), "Decoded", &icons::CIRCLE_INFO, None),
        Some(Err(error)) => (error.clone(), "Check Failed", &icons::CIRCLE_X, Some(k.c.danger)),
        None if checking == Some(index) => ("Analyzing audio".into(), "Checking…", &icons::ACTIVITY, None),
        None if checking.is_some() => ("Waiting for analysis".into(), "Pending", &icons::CLOCK, None),
        None => ("Check cancelled".into(), "Cancelled", &icons::MINUS, None),
    };
    let path = entry.path.to_string_lossy().into_owned();
    let info = col().grow(1.0).min_w(0.0).gap(FLACORA.spacing.text)
        .child(text(name.clone()).font(k.ty.body_medium).color(k.c.text_strong).truncate().help(path))
        .child(text(detail.clone()).font(k.ty.small).color(k.c.text_muted).truncate().help_when_truncated(detail));
    let mut content = row().key(format!("flac-file-{index}")).w_full().center_y().gap(FLACORA.spacing.row)
        .px(FLACORA.spacing.small).py(FLACORA.spacing.row)
        .child(info)
        .child(widgets::status_badge(k, glyph, status, colors));
    if batch && entry.result.is_some() {
        content = content.child(widgets::button(k, &format!("flac-detail-{index}"), "Details", None, ButtonVariant::Outline,
            move |s: &mut App| s.flac_checker.open_detail(index, s.waker.clone())).label(format!("Details for {name}")));
    }
    col().children((index > 0).then(|| Divider::horizontal().build(k))).child(content)
}

fn file_details(k: &Kit, entry: &Entry, detail: &Detail) -> El {
    let name = file_name(entry);
    let close = widgets::button(k, "flac-close-detail", "Close", None, ButtonVariant::Neutral,
        |s: &mut App| s.flac_checker.detail = None).autofocus();
    let panel = modal_surface(k, "flac-detail-dialog", &format!("Details for {name}"))
        .modal(true, |s: &mut App| s.flac_checker.detail = None)
        .focus_return(format!("flac-detail-{}", detail.index))
        .w_full().max_w(FLACORA.verifier.detail_width)
        .padding(FLACORA.spacing.inset).gap(FLACORA.spacing.row)
        .child(row().w_full().center_y().gap(FLACORA.spacing.row)
            .child(dialog_title(k, name.clone()).grow(1.0).min_w(0.0).help_when_truncated(name))
            .child(close));
    let panel = match detail.report.as_ref() {
        Some(Ok(report)) => {
            panel.child(text(format_report(report)).font(k.ty.small).color(k.c.text_muted).wrap())
                .children(report.spectrogram.as_deref().map(|spectrum| spectrogram(k, spectrum, report.sample_rate)))
        }
        Some(Err(error)) => panel.child(text(error.clone()).color(k.c.danger.fg).wrap()),
        None => panel.child(row().key("flac-spectrum-loading").role("status").w_full()
            .h(FLACORA.verifier.spectrum_height).center().gap(FLACORA.spacing.inline)
            .child(Spinner::new().size(FLACORA.spinner.inline).build(k))
            .child(text("Building spectrogram…").font(k.ty.body).color(k.c.text_muted))),
    };
    el().key("flac-detail-overlay").absolute(0.0, 0.0).w_full().h_full()
        .fill(k.c.scrim).padding(FLACORA.overlay.toast_margin).center().child(panel)
}

fn spectrogram(k: &Kit, spectrum: &Spectrogram, sample_rate: u32) -> El {
    let duration = spectrum.duration_seconds;
    let nyquist = f64::from(sample_rate) / 2_000.0;
    let times = [0.0, duration * 0.25, duration * 0.5, duration * 0.75, duration].map(|time| {
        if duration < 0.1 {
            format!("{:.1} ms", time * 1000.0)
        } else if duration < 10.0 {
            format!("{time:.1} s")
        } else {
            let seconds = time.round() as u64;
            format!("{}:{:02}", seconds / 60, seconds % 60)
        }
    });
    let frequencies = [nyquist, nyquist * 0.75, nyquist * 0.5, nyquist * 0.25].map(|khz| format!("{khz:.1} kHz"));
    let [top, mid_high, middle, mid_low] = frequencies.each_ref().map(String::as_str);
    let picture = el().key("flac-spectrum-plot").role("img").label("Audio level in dBFS by frequency and time")
        .w_full().h(FLACORA.verifier.spectrum_height).pixels(spectrum_pixels(spectrum));
    col().key("flac-spectrum").w_full().gap(FLACORA.spacing.label)
        .child(row().w_full().center_y().justify_between()
            .child(widgets::section(k, "Spectrogram", None))
            .child(spectrum_legend(k)))
        .child(chart_frame(k, picture, &times.each_ref().map(String::as_str), &[top, mid_high, middle, mid_low, "0 Hz"]))
}

static SPECTRUM_PALETTE: LazyLock<[[u8; 4]; 256]> = LazyLock::new(|| {
    const STOPS: [(usize, [u8; 3]); 9] = [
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
    let mut palette = [[0, 0, 0, 255]; 256];
    for [(start, a), (end, b)] in STOPS.array_windows::<2>().copied() {
        for (offset, rgba) in palette[start..=end].iter_mut().enumerate() {
            let fraction = offset as f32 / (end - start) as f32;
            for (index, value) in rgba[..3].iter_mut().enumerate() {
                *value = (f32::from(a[index]) * (1.0 - fraction) + f32::from(b[index]) * fraction).round() as u8;
            }
        }
    }
    palette
});

fn spectrum_legend(k: &Kit) -> El {
    static BAR: LazyLock<Pixels> = LazyLock::new(|| {
        let bar = Pixels::new();
        bar.set(256, 1, SPECTRUM_PALETTE.iter().flatten().copied().collect());
        bar
    });
    let label = |value: String| text(value).font(k.ty.small).color(k.c.text_muted);
    row().gap(FLACORA.spacing.inline).center_y()
        .child(label(format!("{SPECTROGRAM_FLOOR_DB:.0} dBFS")))
        .child(el().size(96.0, 10.0).radius(k.radius.xs).pixels(&BAR).a11y_hidden())
        .child(label("0 dBFS".into()))
}

fn spectrum_pixels(spectrum: &Spectrogram) -> &Pixels {
    spectrum.pixels.get_or_init(|| {
        let width = spectrum.columns.len();
        let mut rgba = Vec::with_capacity(width * SPECTROGRAM_BANDS * 4);
        for band in (0..SPECTROGRAM_BANDS).rev() {
            for column in &spectrum.columns {
                rgba.extend_from_slice(&SPECTRUM_PALETTE[usize::from(column[band])]);
            }
        }
        let picture = Pixels::new();
        picture.set(width as u32, SPECTROGRAM_BANDS as u32, rgba);
        picture
    })
}

fn format_report(report: &Report) -> String {
    let rate = format!("{:.3}", f64::from(report.sample_rate) / 1000.0);
    let rate = rate.trim_end_matches('0').trim_end_matches('.');
    let checksum = if report.md5_verified { "MD5 matches" } else { "No stored MD5" };
    let mut detail = format!("{}-bit / {rate} kHz / {} ch  ·  {checksum}", report.bits, report.channels);
    if let Some(bits) = report.padded_from {
        detail.push_str(&format!("  ·  Samples use {bits} bits or fewer"));
    }
    if let Some(cutoff) = report.cutoff_hz {
        detail.push_str(&format!("  ·  Sharp cutoff near {:.1} kHz", f64::from(cutoff) / 1000.0));
    }
    detail
}
