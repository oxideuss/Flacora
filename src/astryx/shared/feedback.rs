//! Astryx controls built on Rune core where the look differs from Rune Kit's.
use rune::{Color, Cursor, El, Icon, LoopSpec, Transition, Tx, col, el, icon, row, text};

use super::{
    Kit, ThemePreset, Tone, icons,
    layout::LAYOUT,
    theme::{self, FOCUS_RING_OFFSET, FOCUS_RING_WIDTH},
};

/// A labelled progress bar: the label and percentage over the track, or a sweep while the
/// value is unknown.
pub fn progress(k: &Kit, key: String, label: String, value: Option<f32>) -> El {
    let mut progress = col().key(key).role("progressbar").label(label.clone()).w_full().gap(LAYOUT.spacing.small);
    let mut header = row()
        .w_full()
        .gap(LAYOUT.spacing.inline)
        .center_y()
        .justify_between()
        .child(text(label).font(k.ty.body).color(k.c.text_base).min_w(0.0).shrink().truncate());
    let value = value.filter(|value| value.is_finite()).map(|value| value.clamp(0.0, 1.0));
    if let Some(value) = value {
        let percent = format!("{}%", (value * 100.0).round());
        progress = progress.range_value((f64::from(value) * 1e4).round() / 1e4, 0.0, 1.0).a11y_value(percent.clone());
        header = header.child(
            text(percent).key("percentage").font(k.ty.small).color(k.c.text_muted).transition(Transition::none()),
        );
    }
    progress.child(header.a11y_hidden()).child(track(k, value).key("track").w_full().a11y_hidden())
}

/// A bare progress track, for a row that writes its own label: filled to `value`, or a sweep
/// while it is unknown.
pub fn progress_bar(k: &Kit, key: String, label: String, value: Option<f32>) -> El {
    let value = value.filter(|value| value.is_finite()).map(|value| value.clamp(0.0, 1.0));
    let mut bar = track(k, value).key(key).role("progressbar").label(label).w_full();
    if let Some(value) = value {
        bar = bar.range_value((f64::from(value) * 1e4).round() / 1e4, 0.0, 1.0).a11y_value(format!("{}%", (value * 100.0).round()));
    }
    bar
}

fn track(k: &Kit, value: Option<f32>) -> El {
    let metrics = k.metrics.progress.expect("Astryx progress metrics");
    let sweep = LAYOUT.parts.progress_sweep_fraction;
    let fill = el().h_full().radius(metrics.fill_radius).fill(k.c.bg_accent).transition(Transition::none());
    let fill = match value {
        Some(value) => fill.key("fill").w_frac(value),
        None => fill.key("moving-fill").w_frac(sweep).looping(LoopSpec::slide(
            LAYOUT.parts.progress_period,
            [-1.0, 0.0],
            [1.0 / sweep, 0.0],
        )),
    };
    let radius = metrics.height / 2.0;
    row()
        .h(metrics.height)
        .radius(radius)
        .clip_rounded(radius)
        .border(metrics.border_width, k.c.border_strong)
        .fill(k.c.border_strong)
        .child(fill)
}

/// The Astryx switch: a 40 by 24 track whose thumb grows when on.
///
/// By default it is its own hover target, at least 28 points tall, as a standalone control. A
/// setting row that highlights itself uses [`Switch::bare`].
pub struct Switch {
    key: String,
    label: String,
    on: bool,
    enabled: bool,
    bare: bool,
}

impl Switch {
    pub fn new(key: impl Into<String>, label: impl Into<String>, on: bool) -> Self {
        Self { key: key.into(), label: label.into(), on, enabled: true, bare: false }
    }

    /// Disabled switches are dimmed and ignore presses.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.enabled = !disabled;
        self
    }

    /// No hover or press highlight and no minimum height.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    pub fn build<S: 'static>(self, k: &Kit, toggle: impl Fn(&mut S) + 'static) -> El {
        self.finish(k, |switch| switch.on_press(toggle))
    }

    /// [`Self::build`] whose toggle also gets the transaction.
    pub fn build_tx<S: 'static>(self, k: &Kit, toggle: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        self.finish(k, |switch| switch.on_press(toggle))
    }

    fn finish(self, k: &Kit, attach: impl FnOnce(El) -> El) -> El {
        let on = self.on;
        let profile = if on { &**k } else { &k.switch_off };
        let metrics = profile.metrics.switch.expect("Astryx switch metrics").regular;
        let track = el()
            .key("track")
            .size(metrics.track_width, metrics.track_height)
            .radius(metrics.track_height / 2.0)
            .fill(if on { k.c.bg_accent } else { k.c.border_strong })
            .child(
                el().key("thumb")
                    .size(metrics.knob_width, metrics.knob_height)
                    .radius(metrics.knob_width.min(metrics.knob_height) / 2.0)
                    .absolute(
                        if on { metrics.track_width - metrics.knob_width - metrics.inset } else { metrics.inset },
                        metrics.inset,
                    )
                    .fill(if on { k.c.knob_on } else { k.c.knob }),
            )
            .a11y_hidden();
        let mut switch = row()
            .key(self.key)
            .role("switch")
            .label(self.label)
            .checked(on)
            .focusable(self.enabled)
            .focus_ring(FOCUS_RING_WIDTH, FOCUS_RING_OFFSET, k.c.border_focus)
            .radius(k.radius.xs)
            .center()
            .child(track);
        if !self.enabled {
            return switch.disabled(true).opacity(0.5);
        }
        if !self.bare {
            switch = switch.hover(k.c.hover).press(k.c.pressed).min_h(LAYOUT.parts.switch_min_height);
        }
        attach(switch.cursor(Cursor::Pointer))
    }
}

/// A standalone [`Switch`].
pub fn switch<S: 'static>(k: &Kit, key: &str, label: &str, on: bool, toggle: impl Fn(&mut S) + 'static) -> El {
    Switch::new(key, label, on).build(k, toggle)
}

/// Choices in a groove, the chosen one raised: each option is `{key}/segment{index}`, sharing
/// the width.
pub fn picker<S: 'static>(
    k: &Kit,
    key: &str,
    label: &str,
    labels: &[String],
    current: usize,
    pick: impl Fn(&mut S, usize) + Clone + 'static,
) -> El {
    let count = labels.len();
    let mut group = row()
        .key(key.to_owned())
        .role("radiogroup")
        .label(label.to_owned())
        .focus_group()
        .w_full()
        .gap(LAYOUT.spacing.small)
        .padding(3.0)
        .radius(k.radius.md)
        .fill(k.c.bg_deep)
        .border(LAYOUT.border.normal, k.c.border_base);
    for (index, label) in labels.iter().enumerate() {
        let selected = index == current;
        let pick = pick.clone();
        group = group.child(
            row()
                .key(format!("segment{index}"))
                .role("radio")
                .label(label.clone())
                .checked(selected)
                .position_in_set(index + 1, count)
                .focusable(true)
                .focus_selected(selected)
                .focus_ring(FOCUS_RING_WIDTH, FOCUS_RING_OFFSET, k.c.border_focus)
                .cursor(Cursor::Pointer)
                .grow(1.0)
                .min_w(0.0)
                .h(28.0)
                .px(10.0)
                .center()
                .radius(k.radius.xs)
                .fill(if selected { k.c.layer_04 } else { Color::TRANSPARENT })
                .hover(if selected { k.c.layer_04 } else { k.c.hover })
                .on_press(move |s: &mut S| pick(s, index))
                .child(
                    text(label.clone())
                        .font(k.ty.ui_medium)
                        .color(if selected { k.c.text_strong } else { k.c.text_muted })
                        .truncate()
                        .a11y_hidden(),
                ),
        );
    }
    group
}

/// Pills that wrap onto more lines when the choices don't fit, right-aligned in a groove.
pub fn wrapping_picker<S: 'static>(
    k: &Kit,
    key: &str,
    group_label: &str,
    labels: &[String],
    current: usize,
    pick: impl Fn(&mut S, usize) + Clone + 'static,
) -> El {
    let seg_k = &k.segmented;
    let metrics = k.default_picker.metrics.segmented.expect("Astryx default picker metrics");
    let count = labels.len();
    let mut group = row()
        .key(key.to_owned())
        .role("radiogroup")
        .label(group_label.to_owned())
        .focus_group()
        .gap(metrics.gap)
        .shrink()
        .min_w(0.0)
        .flex_wrap();
    for (i, label) in labels.iter().enumerate() {
        let selected = i == current;
        let pick = pick.clone();
        let pill = row()
            .key(format!("segment{i}"))
            .role("radio")
            .label(label.clone())
            .checked(selected)
            .position_in_set(i + 1, count)
            .focusable(true)
            .focus_selected(selected)
            .focus_ring(FOCUS_RING_WIDTH, FOCUS_RING_OFFSET, k.c.border_focus)
            .cursor(Cursor::Pointer)
            .shrink()
            .min_w(0.0)
            .h(metrics.height - 2.0 * metrics.inset)
            .px(metrics.padding_x)
            .center()
            .radius(k.radius.xs)
            .fill(if selected { k.c.surface_raised_base } else { Color::TRANSPARENT })
            .hover(if selected { k.c.surface_raised_base } else { k.c.hover })
            .on_press(move |s: &mut S| pick(s, i))
            .child(
                text(label.clone())
                    .font(k.ty.ui_medium)
                    .color(if selected { k.c.text_strong } else { seg_k.c.text_muted })
                    .min_w(0.0)
                    .shrink()
                    .truncate()
                    .help_when_truncated(label.clone())
                    .a11y_hidden(),
            );
        group = group.child(pill);
    }
    row().w(LAYOUT.parts.wrapping_picker_max_width).shrink().min_w(0.0).justify_end().child(
        row()
            .key(format!("{key}-track"))
            .shrink()
            .min_w(0.0)
            .padding(metrics.inset)
            .radius(metrics.radius)
            .fill(k.c.layer_01)
            .child(group),
    )
}

/// A theme choice: the preset's page and accent as a swatch, then its name. 30 points tall;
/// `.h(…)` on the result makes it as tall as other controls. `dark` is the mode the swatch
/// previews, which the current preset may override (Gothic is always dark).
pub fn theme_option<S: 'static>(
    k: &Kit,
    key: &str,
    preset: ThemePreset,
    dark: bool,
    selected: bool,
    select: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let metrics = k.inline_controls.metrics.button.expect("Astryx inline control metrics").regular;
    let preview = theme::kit(preset, dark);
    let swatch = el()
        .size(LAYOUT.swatch.outer, LAYOUT.swatch.outer)
        .radius(LAYOUT.swatch.outer_radius)
        .fill(preview.c.page)
        .border(LAYOUT.border.normal, preview.c.border_strong)
        .center()
        .child(el().size(LAYOUT.swatch.inner, LAYOUT.swatch.inner).radius(LAYOUT.swatch.inner_radius).fill(preview.c.bg_accent));
    let option = row()
        .key(key.to_owned())
        .role("radio")
        .label(preset.label())
        .checked(selected)
        .position_in_set(preset as usize + 1, ThemePreset::ALL.len())
        .focusable(true)
        .focus_selected(selected)
        .focus_ring(FOCUS_RING_WIDTH, FOCUS_RING_OFFSET, k.c.border_focus)
        .cursor(Cursor::Pointer)
        .h(metrics.height)
        .px(metrics.padding_x)
        .gap(LAYOUT.spacing.label)
        .center_y()
        .radius(metrics.radius)
        .fill(if selected { k.c.layer_04 } else { k.c.bg_base })
        .border(LAYOUT.border.normal, if selected { k.c.border_focus } else { k.c.border_base })
        .on_press(select)
        .child(swatch.a11y_hidden())
        .child(text(preset.label()).font(k.ty.small_medium).color(k.c.text_strong).a11y_hidden());
    k.interactive(option)
}

/// A status toast: Astryx chooses its palette, radius and border. The title and glyph default
/// to the tone's ("Success" and a check, "Warning", "Error").
pub struct Toast {
    key: String,
    tone: Tone,
    title: Option<String>,
    message: String,
    glyph: Option<&'static Icon>,
    width: f32,
    inner: Option<rune_kit::Toast>,
}

impl Toast {
    pub fn new(key: &str, tone: Tone, message: impl Into<String>) -> Self {
        Self {
            key: key.to_owned(),
            tone,
            title: None,
            message: message.into(),
            glyph: None,
            width: LAYOUT.parts.toast_width,
            inner: None,
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn glyph(mut self, glyph: &'static Icon) -> Self {
        self.glyph = Some(glyph);
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    fn inner(&mut self, k: &Kit) -> rune_kit::Toast {
        self.inner.take().unwrap_or_else(|| {
            let (title, glyph, colors) = match self.tone {
                Tone::Success => ("Success", &icons::CIRCLE_CHECK, k.c.success),
                Tone::Warning => ("Warning", &icons::TRIANGLE_ALERT, k.c.warning),
                Tone::Error => ("Error", &icons::CIRCLE_X, k.c.danger),
                Tone::Info => ("Info", &icons::CIRCLE_INFO, k.c.info),
            };
            let title = self.title.take().unwrap_or_else(|| title.to_owned());
            let glyph = self.glyph.unwrap_or(glyph);
            let mut inner =
                rune_kit::Toast::new(self.key.as_str(), title).lead(icon(glyph, LAYOUT.icons.standard).color(colors.icon));
            if !self.message.is_empty() {
                inner = inner.description(std::mem::take(&mut self.message));
            }
            inner
        })
    }

    pub fn on_close<S: 'static>(mut self, k: &Kit, close: impl Fn(&mut S) + 'static) -> Self {
        let inner = self.inner(k).on_close(close);
        self.inner = Some(inner);
        self
    }

    pub fn action<S: 'static>(mut self, k: &Kit, label: &str, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        let inner = self.inner(k).action(k.toast(self.tone), label, true, f);
        self.inner = Some(inner);
        self
    }

    pub fn build(mut self, k: &Kit) -> El {
        let (tone, width) = (self.tone, self.width);
        self.inner(k)
            .build(k.toast(tone))
            .w(width)
            .border(LAYOUT.border.normal, k.colors.toast_border(tone))
            .radius(k.card_radius)
            .transition(Transition::opacity())
    }
}
