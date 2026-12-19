//! Astryx adapters own Rune Kit construction and component profiles.
use super::{Kit, layout::LAYOUT};
use rune::{Color, El, Icon, PointerPress, TextEdit, TextStyle, Tx};
use std::ops::RangeInclusive;
use rune_kit::{ButtonVariant, ControlSize, IconButtonVariant, Placement};

/// An Astryx action button. Pick its profile: `.action()` (32 points, red for Danger),
/// `.compact()` (28), `.toolbar()` (36); without one it uses the base kit.
pub struct Button {
    inner: rune_kit::Button,
    profile: ButtonProfile,
    variant: ButtonVariant,
    disabled: bool,
}
impl Button {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            inner: rune_kit::Button::new(label),
            profile: ButtonProfile::Base,
            variant: ButtonVariant::Neutral,
            disabled: false,
        }
    }
    pub fn variant(mut self, v: ButtonVariant) -> Self {
        self.inner = self.inner.variant(v);
        self.variant = v;
        self
    }
    pub fn control_size(mut self, s: ControlSize) -> Self {
        self.inner = self.inner.control_size(s);
        self
    }
    pub fn icon(mut self, i: &'static Icon) -> Self {
        self.inner = self.inner.icon(i);
        self
    }
    pub fn label_with(mut self, f: impl FnOnce(TextStyle, Color) -> El + 'static) -> Self {
        self.inner = self.inner.label_with(f);
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.inner = self.inner.disabled(d);
        self.disabled = d;
        self
    }
    pub fn expanded(mut self, on: bool) -> Self {
        self.inner = self.inner.expanded(on);
        self
    }
    pub fn help(mut self, text: impl Into<String>) -> Self {
        self.inner = self.inner.help(text);
        self
    }
    pub fn on_press<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.inner = self.inner.on_press(f);
        self
    }
    pub fn on_press_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.inner = self.inner.on_press(f);
        self
    }
    pub fn action(mut self) -> Self {
        self.profile = ButtonProfile::Action;
        self
    }
    pub fn compact(mut self) -> Self {
        self.profile = ButtonProfile::Compact;
        self
    }
    pub fn toolbar(mut self) -> Self {
        self.profile = ButtonProfile::Toolbar;
        self
    }
    pub fn build(self, k: &Kit) -> El {
        let danger = self.variant == ButtonVariant::Danger;
        let profile = match self.profile {
            ButtonProfile::Base => &**k,
            ButtonProfile::Action if danger => &k.danger_button,
            ButtonProfile::Action => &k.controls,
            ButtonProfile::Compact => &k.compact,
            ButtonProfile::Toolbar => &k.toolbar,
        };
        let el = self.inner.build(profile);
        if danger && !self.disabled { el.fill(k.c.danger.bg) } else { el }
    }
}

pub struct IconButton {
    inner: rune_kit::IconButton,
    danger: bool,
    disabled: bool,
    expanded: Option<bool>,
}
impl IconButton {
    pub fn new(i: &'static Icon) -> Self {
        Self {
            inner: rune_kit::IconButton::new(i),
            danger: false,
            disabled: false,
            expanded: None,
        }
    }
    pub fn variant(mut self, v: IconButtonVariant) -> Self {
        self.inner = self.inner.variant(v);
        self
    }
    pub fn control_size(mut self, s: ControlSize) -> Self {
        self.inner = self.inner.control_size(s);
        self
    }
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.inner = self.inner.label(l);
        self
    }
    pub fn help(mut self, text: impl Into<String>) -> Self {
        self.inner = self.inner.help(text);
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.disabled = d;
        self
    }
    pub fn expanded(mut self, on: bool) -> Self {
        self.expanded = Some(on);
        self
    }
    pub fn on_press<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.inner = self.inner.on_press(f);
        self
    }
    pub fn on_press_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.inner = self.inner.on_press(f);
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub fn build(self, k: &Kit) -> El {
        let mut el = self.inner
            .build(if self.danger { &k.danger_icon } else { k });
        if self.disabled {
            el = el.disabled(true);
        }
        if let Some(on) = self.expanded {
            el = el.expanded(on);
        }
        el
    }
}

pub struct TextInput {
    inner: rune_kit::TextInput,
}
impl TextInput {
    pub fn new(edit: &TextEdit) -> Self {
        Self {
            inner: rune_kit::TextInput::new(edit),
        }
    }
    pub fn placeholder(mut self, p: impl Into<String>) -> Self {
        self.inner = self.inner.placeholder(p);
        self
    }
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.inner = self.inner.label(l);
        self
    }
    pub fn read_only(mut self, on: bool) -> Self {
        self.inner = self.inner.read_only(on);
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.inner = self.inner.disabled(d);
        self
    }
    pub fn on_change<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.inner = self.inner.on_change(f);
        self
    }
    pub fn large(mut self) -> Self {
        self.inner = self.inner.large();
        self
    }
    pub fn width(mut self, w: Option<f32>) -> Self {
        self.inner = self.inner.width(w);
        self
    }
    pub fn leading_icon(mut self, i: &'static Icon) -> Self {
        self.inner = self.inner.leading_icon(i);
        self
    }
    pub fn trailing(mut self, e: El) -> Self {
        self.inner = self.inner.trailing(e);
        self
    }
    pub fn on_edit<S: 'static>(
        mut self,
        f: impl for<'a> Fn(&'a mut S) -> &'a mut TextEdit + 'static,
    ) -> Self {
        self.inner = self.inner.on_edit(f);
        self
    }
    pub fn on_submit<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.inner = self.inner.on_submit(f);
        self
    }
    pub fn build(self, k: &Kit) -> El {
        self.inner.build(k)
    }
}

pub struct SegmentedControl {
    inner: rune_kit::SegmentedControl,
}
impl SegmentedControl {
    pub fn new<S: AsRef<str>>(labels: &[S], selected: Option<usize>) -> Self {
        Self {
            inner: rune_kit::SegmentedControl::new(labels, selected),
        }
    }
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.inner = self.inner.label(l);
        self
    }
    pub fn on_pick<S: 'static>(
        mut self,
        f: impl Fn(&mut S, usize, &mut Tx) + Clone + 'static,
    ) -> Self {
        self.inner = self.inner.on_pick(f);
        self
    }
    pub fn build(self, k: &Kit, key: &str) -> El {
        rune::row()
            .key(format!("{key}-track"))
            .padding(LAYOUT.spacing.small)
            .radius(k.radius.md)
            .fill(k.c.layer_01)
            .child(
                self.inner
                    .fit()
                    .build(&k.segmented)
                    .grow(1.0)
                    .max_w(LAYOUT.page.segmented_max_width)
                    .key(key.to_owned()),
            )
    }
}

pub struct Divider {
    inner: rune_kit::Divider,
}
impl Divider {
    pub fn horizontal() -> Self {
        Self {
            inner: rune_kit::Divider::horizontal(),
        }
    }
    pub fn vertical() -> Self {
        Self {
            inner: rune_kit::Divider::vertical(),
        }
    }
    pub fn build(self, k: &Kit) -> El {
        self.inner.build(k)
    }
}

pub struct Spinner {
    inner: rune_kit::Spinner,
}
impl Spinner {
    pub fn new() -> Self {
        Self {
            inner: rune_kit::Spinner::new(),
        }
    }
    pub fn size(mut self, s: f32) -> Self {
        self.inner = self.inner.size(s);
        self
    }
    /// The dots' ink, for a spinner over a picture or video.
    pub fn color(mut self, c: Color) -> Self {
        self.inner = self.inner.color(c);
        self
    }
    pub fn build(self, k: &Kit) -> El {
        self.inner.build(k)
    }
}

pub struct Collapsible {
    inner: rune_kit::Collapsible,
}
impl Collapsible {
    pub fn new(title: impl Into<String>, open: bool) -> Self {
        Self {
            inner: rune_kit::Collapsible::new(title, open),
        }
    }
    pub fn child(mut self, c: El) -> Self {
        self.inner = self.inner.child(c);
        self
    }
    pub fn on_toggle_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.inner = self.inner.on_toggle_tx(f);
        self
    }
    pub fn build(self, k: &Kit) -> El {
        self.inner.build(k)
    }
}

pub struct Sidebar {
    inner: rune_kit::Sidebar,
}
impl Sidebar {
    pub fn new() -> Self {
        Self {
            inner: rune_kit::Sidebar::new(),
        }
    }
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.inner = self.inner.label(l);
        self
    }
    pub fn header(mut self, e: El) -> Self {
        self.inner = self.inner.header(e);
        self
    }
    pub fn footer(mut self, e: El) -> Self {
        self.inner = self.inner.footer(e);
        self
    }
    pub fn child(mut self, e: El) -> Self {
        self.inner = self.inner.child(e);
        self
    }
    pub fn build(self, k: &Kit) -> El {
        let header_top = if cfg!(target_os = "macos") {
            LAYOUT.sidebar.header_padding_top_macos
        } else {
            LAYOUT.sidebar.header_padding
        };
        self.inner
            .inset(LAYOUT.sidebar.inset)
            .header_padding(header_top, LAYOUT.sidebar.header_padding)
            .row_gap(LAYOUT.sidebar.row_gap)
            .build(k)
            .w(LAYOUT.sidebar.width)
            .fill(k.c.bg_base)
    }
}

pub struct SidebarRow {
    inner: rune_kit::SidebarRow,
    selected: bool,
}
impl SidebarRow {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            inner: rune_kit::SidebarRow::new(label),
            selected: false,
        }
    }
    pub fn icon(mut self, i: &'static Icon) -> Self {
        self.inner = self.inner.icon(i);
        self
    }
    pub fn badge(mut self, b: impl Into<String>) -> Self {
        self.inner = self.inner.badge(b);
        self
    }
    pub fn selected(mut self, s: bool) -> Self {
        self.inner = self.inner.selected(s);
        self.selected = s;
        self
    }
    pub fn on_select<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.inner = self.inner.on_select(f);
        self
    }
    pub fn build(self, k: &Kit) -> El {
        let el = self
            .inner
            .height(LAYOUT.sidebar.row_height)
            .title_style(if self.selected {
                k.ty.body_medium
            } else {
                k.ty.ui
            })
            .build(k);
        if self.selected {
            el.fill(k.c.layer_04)
        } else {
            el
        }
    }
}

pub struct Menu {
    inner: rune_kit::Menu,
}
impl Menu {
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            inner: rune_kit::Menu::new(key),
        }
    }
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.inner = self.inner.label(l);
        self
    }
    pub fn trigger(mut self, t: El) -> Self {
        self.inner = self.inner.trigger(t);
        self
    }
    pub fn open(mut self, o: bool) -> Self {
        self.inner = self.inner.open(o);
        self
    }
    pub fn placement(mut self, p: Placement) -> Self {
        self.inner = self.inner.placement(p);
        self
    }
    pub fn min_width(mut self, w: f32) -> Self {
        self.inner = self.inner.min_width(w);
        self
    }
    pub fn on_close<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.inner = self.inner.on_close(f);
        self
    }
    pub fn item(mut self, item: MenuItem) -> Self {
        self.inner = self.inner.item(item.inner);
        self
    }
    pub fn build(self, k: &Kit, overlays: &mut Vec<El>) -> El {
        self.inner.build(k, overlays)
    }
}

pub struct MenuItem {
    inner: rune_kit::MenuItem,
}
impl MenuItem {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            inner: rune_kit::MenuItem::new(label),
        }
    }
    pub fn icon(mut self, i: &'static Icon) -> Self {
        self.inner = self.inner.icon(i);
        self
    }
    pub fn key(mut self, k: impl Into<String>) -> Self {
        self.inner = self.inner.key(k);
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.inner = self.inner.disabled(d);
        self
    }
    pub fn danger(mut self, on: bool) -> Self {
        self.inner = self.inner.danger(on);
        self
    }
    pub fn on_select<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.inner = self.inner.on_select(f);
        self
    }
    pub fn on_select_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.inner = self.inner.on_select_tx(f);
        self
    }
}

pub struct ToastRegion {
    inner: rune_kit::ToastRegion,
}
impl ToastRegion {
    pub fn new() -> Self {
        Self {
            inner: rune_kit::ToastRegion::new(),
        }
    }
    pub fn toast(mut self, t: El) -> Self {
        self.inner = self.inner.toast(t);
        self
    }
    pub fn build(self, k: &Kit) -> El {
        self.inner.build(k)
    }
}

enum ButtonProfile {
    Base,
    Action,
    Compact,
    Toolbar,
}

impl Default for Spinner {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for Sidebar {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for ToastRegion {
    fn default() -> Self {
        Self::new()
    }
}

/// A multi-line field.
pub struct TextArea {
    inner: rune_kit::TextArea,
}

impl TextArea {
    pub fn new(edit: &TextEdit) -> Self {
        Self { inner: rune_kit::TextArea::new(edit) }
    }
    /// Text on the page, without the field's frame: a selectable log, say.
    pub fn plain(mut self) -> Self {
        self.inner = self.inner.plain();
        self
    }
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.inner = self.inner.label(l);
        self
    }
    pub fn placeholder(mut self, p: impl Into<String>) -> Self {
        self.inner = self.inner.placeholder(p);
        self
    }
    pub fn width(mut self, w: Option<f32>) -> Self {
        self.inner = self.inner.width(w);
        self
    }
    pub fn max_height(mut self, h: f32) -> Self {
        self.inner = self.inner.max_height(h);
        self
    }
    pub fn rows(mut self, n: usize) -> Self {
        self.inner = self.inner.rows(n);
        self
    }
    pub fn scroll_bar(mut self, on: bool) -> Self {
        self.inner = self.inner.scroll_bar(on);
        self
    }
    pub fn read_only(mut self, on: bool) -> Self {
        self.inner = self.inner.read_only(on);
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.inner = self.inner.disabled(d);
        self
    }
    pub fn on_edit<S: 'static>(mut self, f: impl for<'a> Fn(&'a mut S) -> &'a mut TextEdit + 'static) -> Self {
        self.inner = self.inner.on_edit(f);
        self
    }
    pub fn on_change<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.inner = self.inner.on_change(f);
        self
    }
    pub fn build(self, k: &Kit) -> El {
        self.inner.build(k)
    }
}

/// A horizontal slider.
pub struct Slider {
    inner: rune_kit::Slider,
}

impl Slider {
    pub fn new(key: impl Into<String>, value: f32) -> Self {
        Self { inner: rune_kit::Slider::new(key, value) }
    }
    pub fn range(mut self, r: RangeInclusive<f32>) -> Self {
        self.inner = self.inner.range(r);
        self
    }
    pub fn step(mut self, s: f32) -> Self {
        self.inner = self.inner.step(s);
        self
    }
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.inner = self.inner.label(l);
        self
    }
    /// The label stays the accessible name but isn't drawn.
    pub fn hide_label(mut self) -> Self {
        self.inner = self.inner.hide_label();
        self
    }
    pub fn width(mut self, w: f32) -> Self {
        self.inner = self.inner.width(w);
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.inner = self.inner.disabled(d);
        self
    }
    /// `f(state, value, done)`: `done` once the drag or key press ends.
    pub fn on_change<S: 'static>(mut self, f: impl Fn(&mut S, f32, bool) + 'static) -> Self {
        self.inner = self.inner.on_change(f);
        self
    }
    pub fn build(self, k: &Kit) -> El {
        self.inner.build(&k.sliders)
    }
}

/// The zoom and pan of one [`Stage`].
pub type StageZoom = rune_kit::StageZoom;

/// Content of `natural` pixels on a stage that zooms and pans, with zoom in, zoom out and fit
/// buttons.
pub struct Stage<S> {
    inner: rune_kit::Stage<S>,
    backdrop: Option<Color>,
}

impl<S: 'static> Stage<S> {
    pub fn new(
        lens: impl for<'a> Fn(&'a mut S) -> &'a mut StageZoom + 'static,
        natural: [f32; 2],
        content: El,
    ) -> Self {
        Self { inner: rune_kit::Stage::new(lens, natural, content), backdrop: None }
    }
    /// Content smaller than the stage grows to it.
    pub fn grows(mut self, on: bool) -> Self {
        self.inner = self.inner.grows(on);
        self
    }
    pub fn icons(mut self, zoom_in: &'static Icon, zoom_out: &'static Icon, fit: &'static Icon) -> Self {
        self.inner = self.inner.icons(zoom_in, zoom_out, fit);
        self
    }
    pub fn labels(mut self, zoom_in: String, zoom_out: String, fit: String, group: String) -> Self {
        self.inner = self.inner.labels(zoom_in, zoom_out, fit, group);
        self
    }
    /// The stage's fill behind the content, black for media.
    pub fn backdrop(mut self, color: Color) -> Self {
        self.backdrop = Some(color);
        self
    }
    pub fn build(self, zoom: &StageZoom, k: &Kit, size: [f32; 2]) -> El {
        match self.backdrop {
            Some(color) => {
                let mut kit = rune_kit::Kit::clone(k);
                kit.c.layer_01 = color;
                self.inner.build(zoom, &kit, size)
            }
            None => self.inner.build(zoom, k, size),
        }
    }
}

/// The compact tooltip every `El::help` shows.
pub fn help_look(k: &Kit) -> rune::HelpLook {
    rune_kit::TooltipStyle::from_kit(k, rune_kit::TooltipAppearance::Compact).help_look()
}

/// A [`Menu`] opened at the pointer by a secondary press on `trigger`; `point` is where, while
/// it is open.
pub fn context_menu(key: impl Into<String>, trigger: El, point: Option<PointerPress>) -> Menu {
    Menu { inner: rune_kit::context_menu(key, trigger, point) }
}

/// A checkbox: a 16-point square with 4-point corners, filled with the accent while checked or
/// mixed, its label and description beside it.
pub struct Checkbox {
    inner: rune_kit::Checkbox,
}

impl Checkbox {
    pub fn new(checked: bool) -> Self {
        Self { inner: rune_kit::Checkbox::new(checked) }
    }
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.inner = self.inner.label(l);
        self
    }
    /// The label stays the accessible name but isn't drawn.
    pub fn hide_label(mut self) -> Self {
        self.inner = self.inner.hide_label();
        self
    }
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.inner = self.inner.description(d);
        self
    }
    /// Neither checked nor unchecked: a "select all" over a partial selection.
    pub fn indeterminate(mut self, on: bool) -> Self {
        self.inner = self.inner.indeterminate(on);
        self
    }
    pub fn on_toggle<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.inner = self.inner.on_toggle(f);
        self
    }
    pub fn on_toggle_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.inner = self.inner.on_toggle_tx(f);
        self
    }
    pub fn build(self, k: &Kit) -> El {
        self.inner.build(&k.checks)
    }
}

/// A select in the field look, as tall as the other controls: chain Rune Kit's [`Select`]
/// options on the result.
///
/// [`Select`]: rune_kit::Select
pub fn select<S: AsRef<str>>(key: impl Into<String>, options: &[S]) -> rune_kit::Select {
    rune_kit::Select::new(key, options).appearance(rune_kit::SelectAppearance::Field)
}
