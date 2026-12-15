//! Surfaces and controls twitter-dl brought to Astryx: the bare card surface, a freely sized
//! glyph button, a dropdown whose options can lead with an element (a flag, an icon), modal
//! dialogs and panels, and the sidebar's app mark.
use rune::{Color, Cursor, El, Icon, Tx, col, el, icon, row, text};

use super::{
    Kit, icons,
    layout::LAYOUT,
    popover,
    theme::{CONTROL_HEIGHT, FOCUS_RING_OFFSET, FOCUS_RING_WIDTH},
    Placement,
};

/// A card's surface without padding or width: the raised fill, the card radius and a hairline
/// border. [`card`](super::card) is this with padding and a key.
pub fn surface(k: &Kit) -> El {
    col().fill(k.c.surface_raised_base).radius(k.card_radius).border(LAYOUT.border.normal, k.c.border_base)
}

/// A ghost button showing only a glyph, any size: its label is its tooltip and accessible
/// name. For a glyph over a picture, give it an ink and make it round.
pub struct GlyphButton {
    key: String,
    label: String,
    glyph: &'static Icon,
    size: f32,
    glyph_size: f32,
    ink: Option<Color>,
    round: bool,
    enabled: bool,
}

impl GlyphButton {
    /// 28 points square with a 16-point glyph.
    pub fn new(key: impl Into<String>, label: impl Into<String>, glyph: &'static Icon) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            glyph,
            size: 28.0,
            glyph_size: LAYOUT.icons.standard,
            ink: None,
            round: false,
            enabled: true,
        }
    }

    pub fn size(mut self, size: f32, glyph_size: f32) -> Self {
        self.size = size;
        self.glyph_size = glyph_size;
        self
    }

    pub fn ink(mut self, ink: Color) -> Self {
        self.ink = Some(ink);
        self
    }

    /// A circle instead of a rounded square.
    pub fn round(mut self) -> Self {
        self.round = true;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn build<S: 'static>(self, k: &Kit, on_press: impl Fn(&mut S) + 'static) -> El {
        let button = el()
            .key(self.key)
            .role("button")
            .label(self.label.clone())
            .focusable(self.enabled)
            .disabled(!self.enabled)
            .size(self.size, self.size)
            .radius(if self.round { self.size / 2.0 } else { k.radius.sm })
            .focus_ring(FOCUS_RING_WIDTH, FOCUS_RING_OFFSET, k.c.border_focus)
            .center()
            .help(self.label)
            .child(icon(self.glyph, self.glyph_size).color(self.ink.unwrap_or(k.c.icon_base)));
        if !self.enabled {
            return button.opacity(0.5);
        }
        button.hover(k.c.hover).press(k.c.pressed).cursor(Cursor::Pointer).on_press(on_press)
    }
}

/// A select field showing the chosen option; pressing it lists the options under it. Each
/// option can lead with an element, such as a flag. Whether it is open lives in the app's
/// state: `set_open` receives the new value, from the field, a choice, Escape or a press
/// outside. Option `i` is keyed `option-{i}`.
pub struct Dropdown<'a> {
    key: String,
    label: String,
    choices: &'a [String],
    selected: usize,
    open: bool,
    width: f32,
    enabled: bool,
    leading: Vec<Option<El>>,
}

impl<'a> Dropdown<'a> {
    pub fn new(key: impl Into<String>, label: impl Into<String>, choices: &'a [String]) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            choices,
            selected: 0,
            open: false,
            width: 280.0,
            enabled: true,
            leading: Vec::new(),
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// An element before each option's label, in option order.
    pub fn leading(mut self, leading: Vec<Option<El>>) -> Self {
        self.leading = leading;
        self
    }

    pub fn selected(mut self, selected: usize) -> Self {
        self.selected = selected;
        self
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn build<S: 'static>(
        self,
        k: &Kit,
        layer: &mut Vec<El>,
        set_open: impl Fn(&mut S, bool) + Clone + 'static,
        choose: impl Fn(&mut S, usize) + Clone + 'static,
    ) -> El {
        let c = &k.c;
        let selected = self.selected.min(self.choices.len().saturating_sub(1));
        let current = self.choices.get(selected).cloned().unwrap_or_default();
        let open = self.open && self.enabled;
        let toggle = set_open.clone();
        let lead = |index: usize| self.leading.get(index).cloned().flatten();
        // The field shows the new choice at once: choices that redraw much of the window (the
        // display language) would otherwise slide their text in from the side.
        let mut trigger = row()
            .instant_changes()
            .key(self.key.clone())
            .role("combobox")
            .label(self.label.clone())
            .a11y_value(current.clone())
            .expanded(open)
            .focusable(self.enabled)
            .disabled(!self.enabled)
            .w(self.width)
            .h(CONTROL_HEIGHT)
            .radius(k.radius.md)
            .fill(c.bg_base)
            .border(LAYOUT.border.normal, if open { c.border_focus } else { c.border_strong })
            .focus_ring(FOCUS_RING_WIDTH, FOCUS_RING_OFFSET, c.border_focus)
            .items_center()
            .pl(if lead(selected).is_some() { 10.0 } else { 12.0 })
            .pr(8.0)
            .gap(8.0);
        if let Some(lead) = lead(selected) {
            trigger = trigger.child(lead);
        }
        trigger = trigger
            .child(text(current).font(k.ty.ui).color(c.text_base).grow(1.0).truncate())
            .child(icon(if open { &icons::CHEVRON_UP } else { &icons::CHEVRON_DOWN }, 16.0).color(c.icon_muted));
        if !self.enabled {
            return trigger.opacity(0.5);
        }
        let trigger = trigger.hover(c.hover).cursor(Cursor::Pointer).on_press(move |s: &mut S| toggle(s, !open));
        if !open {
            return trigger;
        }
        let mut rows = col().key("rows").w_full().gap(2.0);
        for (index, choice) in self.choices.iter().enumerate() {
            let chosen = index == selected;
            let (choose, close) = (choose.clone(), set_open.clone());
            rows = rows.child(
                row()
                    .children(lead(index))
                    .key(format!("option-{index}"))
                    .role("option")
                    .label(choice.clone())
                    .checked(chosen)
                    .focusable(true)
                    .focus_selected(chosen)
                    .focus_highlight(c.hover)
                    .w_full()
                    .h(CONTROL_HEIGHT)
                    .radius(k.radius.xs)
                    .hover(c.hover)
                    .items_center()
                    .pl(if lead(index).is_some() { 10.0 } else { 12.0 })
                    .pr(6.0)
                    .gap(8.0)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut S, tx: &mut Tx| {
                        // A choice lands at once everywhere it shows.
                        tx.instant();
                        choose(s, index);
                        close(s, false);
                    })
                    .child(text(choice.clone()).font(k.ty.ui).color(c.text_base).grow(1.0).truncate())
                    .child(
                        el().size(16.0, 16.0)
                            .center()
                            .opacity(if chosen { 1.0 } else { 0.0 })
                            .child(icon(&icons::CHECK, 14.0).color(c.icon_base)),
                    ),
            );
        }
        let close = set_open;
        let list = col()
            .key(format!("{}-list", self.key))
            .role("listbox")
            .label(self.label)
            .focus_group()
            .focus_return(&self.key)
            .modal(true, move |s: &mut S| close(s, false))
            .w(self.width)
            .max_h(280.0)
            .min_h(0.0)
            .padding(4.0)
            .radius(k.radius.md)
            .fill(c.surface_float)
            .border(LAYOUT.border.normal, c.border_base)
            .child(popover::fit_scroll(rows));
        let list = k.elevate(list, &k.elevation.floating);
        layer.push(popover::anchored(k, list, &self.key, Placement::BottomStart, 4.0));
        trigger
    }
}

/// The dimmed window with `panel` centred on it.
fn backdrop(k: &Kit, key: &str, panel: El) -> El {
    el().key(format!("{key}-backdrop"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(k.c.scrim)
        .padding(LAYOUT.parts.overlay_margin)
        .center()
        .child(panel)
}

fn dialog_padding(k: &Kit) -> f32 {
    k.metrics.dialog.map_or(LAYOUT.spacing.section, |dialog| dialog.padding)
}

/// A dialog's surface: the popover fill, a hairline border, the dialog radius, floating.
pub fn modal_surface(k: &Kit, key: &str, label: &str) -> El {
    let radius = k.metrics.dialog.map_or(k.card_radius, |dialog| dialog.radius);
    let panel = col()
        .key(key.to_owned())
        .role("dialog")
        .label(label.to_owned())
        .radius(radius)
        .fill(k.c.surface_float)
        .border(LAYOUT.border.normal, k.c.border_base);
    k.elevate(panel, &k.elevation.floating)
}

/// A dialog `width` points wide over the dimmed window, its rows 16 points apart and 16 inside
/// its edge. Escape calls `close`; presses outside do nothing.
#[allow(clippy::too_many_arguments)]
pub fn modal<S: 'static>(
    k: &Kit,
    layer: &mut Vec<El>,
    key: &str,
    label: &str,
    width: f32,
    rows: Vec<El>,
    close: impl Fn(&mut S) + 'static,
) {
    let panel = modal_surface(k, key, label)
        .modal(false, close)
        .w(width)
        .padding(dialog_padding(k))
        .gap(LAYOUT.spacing.section)
        .children(rows);
    layer.push(backdrop(k, key, panel));
}

/// [`modal`] that only its own buttons close: Escape does nothing.
pub fn modal_locked(k: &Kit, layer: &mut Vec<El>, key: &str, label: &str, width: f32, rows: Vec<El>) {
    let panel = modal_surface(k, key, label)
        .modal_trap()
        .w(width)
        .padding(dialog_padding(k))
        .gap(LAYOUT.spacing.section)
        .children(rows);
    layer.push(backdrop(k, key, panel));
}

/// A large fixed-size panel over the dimmed window, 20 points inside its edge: logs, a file
/// list. Escape calls `close`.
#[allow(clippy::too_many_arguments)]
pub fn modal_panel<S: 'static>(
    k: &Kit,
    layer: &mut Vec<El>,
    key: &str,
    label: &str,
    (width, height): (f32, f32),
    body: El,
    close: impl Fn(&mut S) + 'static,
) {
    let panel = modal_surface(k, key, label)
        .modal(false, close)
        .w(width)
        .h(height)
        .padding(LAYOUT.spacing.inset)
        .child(body.w_full().grow(1.0).min_h(0.0));
    layer.push(backdrop(k, key, panel));
}

/// A dialog's title, in the subheading style.
pub fn dialog_title(k: &Kit, content: impl Into<String>) -> El {
    text(content.into()).role("heading").font(k.subheading).color(k.c.text_strong).truncate()
}

/// The app's mark beside its name and a detail line (the version, say), for a sidebar's top.
pub fn brand(k: &Kit, logo: El, name: impl Into<String>, detail: impl Into<String>) -> El {
    row()
        .key("brand")
        .w_full()
        .px(LAYOUT.sidebar.brand_padding)
        .gap(LAYOUT.spacing.group)
        .items_center()
        .child(logo.a11y_hidden())
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(LAYOUT.spacing.tight)
                .child(text(name.into()).font(k.subheading).color(k.c.text_strong).wrap())
                .child(text(detail.into()).font(k.ty.small).color(k.c.text_muted).truncate()),
        )
}
