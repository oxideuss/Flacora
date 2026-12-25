//! Winc-style building blocks shared by every page: islands, groups of rows, tabs, pills, icon
//! buttons, covers and dialogs. Pages call these instead of styling CPUI widgets themselves, so
//! the whole window keeps one look.

use super::icons::{self, Lucide};
use super::theme::{self, Palette};
use crate::compat::{Image, TextEdit};
use cpui::accesskit::Role;
use cpui::{Bitmap, Color, Container, CursorIcon, Edges, Key, Rect, Response, Shortcut, Sizing, Ui, Widget};
use std::borrow::Borrow;
use std::cell::{Cell, RefCell};
use std::fmt::Display;
use std::time::Duration;

thread_local! {
    /// Space at each side of the page's content; see [`fit_page`].
    static PAGE_SIDE: Cell<f32> = const { Cell::new(theme::PAGE_PAD) };
    static PALETTE: Cell<Option<Palette>> = const { Cell::new(None) };
    /// The keys asked for by [`request_focus`], and whether a frame has ended since.
    static FOCUS: RefCell<Vec<(String, bool)>> = const { RefCell::new(Vec::new()) };
    /// The choices or menu being drawn; see [`choices`].
    static GROUP: RefCell<Option<Group>> = const { RefCell::new(None) };
    /// The button of the open [`popup_menu`], whether the menu was drawn in this frame, and
    /// whether it has the keyboard.
    static MENU: Cell<Option<(Response, bool, bool)>> = const { Cell::new(None) };
    /// Whether keyed widgets record where they are, for `--script` taps.
    static RECORD: Cell<bool> = const { Cell::new(false) };
    /// The keyed widgets of the frame being built and their rectangles.
    static KEYS: RefCell<Vec<(String, Rect)>> = const { RefCell::new(Vec::new()) };
}

/// Starts recording where keyed widgets are; see [`mark`].
pub fn record_keys() {
    RECORD.with(|r| r.set(true));
}

/// Records that the widget of `response` answers to `key` in scripts.
pub fn mark(key: impl Display, response: &impl Borrow<Response>) {
    if RECORD.with(Cell::get) {
        let rect = response.borrow().rect();
        if rect.w > 0.0 && rect.h > 0.0 {
            KEYS.with(|k| k.borrow_mut().push((key.to_string(), rect)));
        }
    }
}

/// [`Ui::key`] for a widget, recording its rectangle under `key` (see [`mark`]).
pub fn keyed<R: Borrow<Response>>(ui: &mut Ui<'_>, key: impl Display, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let key = key.to_string();
    let response = ui.key(key.as_str(), f);
    mark(&key, &response);
    if response.borrow().hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    response
}

/// [`keyed`], but a disabled widget records no key, so scripts and tests wait until it works.
fn keyed_if(ui: &mut Ui<'_>, key: &str, enabled: bool, f: impl FnOnce(&mut Ui<'_>) -> Response) -> Response {
    if enabled { keyed(ui, key, f) } else { ui.key(key, f) }
}

/// The keyed widgets recorded since the last call.
pub fn take_keys() -> Vec<(String, Rect)> {
    KEYS.with(|k| std::mem::take(&mut *k.borrow_mut()))
}

/// The palette of the frame being built.
pub fn pal() -> Palette {
    PALETTE.with(|p| p.get()).unwrap_or_else(|| Palette::new(crate::preset::ThemePreset::Neutral, true))
}

pub(super) fn set_palette(palette: Palette) {
    PALETTE.with(|p| p.set(Some(palette)));
}

/// Asks to focus the field or button declared with `key` when it is next shown.
pub fn request_focus(key: impl Into<String>) {
    FOCUS.with(|f| f.borrow_mut().push((key.into(), false)));
}

/// Focuses `response` if its key was asked for.
pub fn focus_if_requested(ui: &mut Ui<'_>, key: &str, response: &Response) {
    let wanted = FOCUS.with(|f| {
        let mut f = f.borrow_mut();
        let found = f.iter().position(|(k, _)| k == key);
        found.map(|i| f.remove(i)).is_some()
    });
    if wanted {
        ui.focus(response);
    }
}

/// Ends a frame: a focus request made in it waits for the next, where its widget is drawn, and
/// is forgotten after that; a menu that closed gives the keyboard back to its button.
pub(super) fn end_frame(ui: &mut Ui<'_>) {
    let waiting = FOCUS.with(|f| {
        let mut f = f.borrow_mut();
        f.retain_mut(|(_, old)| !std::mem::replace(old, true));
        !f.is_empty()
    });
    if waiting {
        ui.request_repaint();
    }
    if let Some((button, drawn, focused)) = MENU.take() {
        if drawn {
            MENU.set(Some((button, false, focused)));
        } else if focused {
            ui.focus(&button);
        }
    }
}

/// Opens or closes the dialog `key` to match `want`.
pub fn sync_dialog(ui: &mut Ui<'_>, key: &str, want: bool) {
    if want {
        if !ui.is_dialog_open(key) && !ui.dialog_dismissed(key) {
            ui.open_dialog(key);
        }
    } else if ui.is_dialog_open(key) {
        ui.close_dialog(key);
    }
}

/// What a hand-drawn control is to the keyboard and to screen readers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum As {
    Button,
    Link,
    MenuItem,
    /// A button that stays pressed while on.
    Toggle(bool),
    /// One of several [`choices`], and whether it is the chosen one.
    Choice(bool),
}

/// A hand-drawn control. As a [`Response`] it is the area it was drawn in, but
/// [`clicked`](Press::clicked) also tells of the keyboard and screen readers.
#[derive(Clone, Copy, Debug)]
pub struct Press {
    area: Response,
    control: Response,
    pressed: bool,
}

impl Press {
    /// Pressed by the pointer, the keyboard or a screen reader.
    pub fn clicked(&self) -> bool {
        self.pressed
    }

    /// The part that takes the keyboard.
    pub fn control(&self) -> &Response {
        &self.control
    }
}

impl std::ops::Deref for Press {
    type Target = Response;

    fn deref(&self) -> &Response {
        &self.area
    }
}

impl Borrow<Response> for Press {
    fn borrow(&self) -> &Response {
        &self.area
    }
}

/// A widget drawn by a closure, so that [`cpui::Element`] can place and name what it draws.
struct Drawn<F>(F);

impl<F: FnOnce(&mut Ui<'_>) -> Response> Widget for Drawn<F> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        self.0(ui)
    }
}

/// Draws `f` in `area` as one control named `label`. A container only answers to the pointer, so
/// an unseen control over it takes Tab, Enter and Space, shows the focus ring and is read out.
pub fn press<'a>(area: Container<'_, 'a>, what: As, radius: f32, label: impl Display, f: impl FnOnce(&mut Ui<'a>)) -> Press {
    let ((control, pressed), area) = area.children_with_response(|ui| {
        f(ui);
        ui.key("control", |ui| control(ui, what, radius, label))
    });
    // The control covers the area once that has been laid out.
    Press { area, control, pressed: pressed || area.clicked() }
}

/// The unseen control of [`press`], and whether it was pressed.
fn control(ui: &mut Ui<'_>, what: As, radius: f32, label: impl Display) -> (Response, bool) {
    let (role, on) = match what {
        As::Button => (Role::Button, None),
        As::Link => (Role::Link, None),
        As::MenuItem => (Role::MenuItem, None),
        As::Toggle(on) => (Role::Button, Some(on)),
        As::Choice(on) => (Role::RadioButton, Some(on)),
    };
    let cover = |ui: &mut Ui<'_>, keys: &[Key]| {
        let canvas = ui.canvas(Sizing::FILL, Sizing::FILL).rounded(radius);
        if keys.is_empty() { canvas.pointer_events_none().paint(|_| {}) } else { canvas.keys(keys).paint(|_| {}) }
    };
    let (stop, target) = Group::next(what);
    let keys = [Key::Enter, Key::Space];
    let mut shield = None;
    let (response, pressed) = match on {
        None => {
            let response = ui.add(Drawn(|ui: &mut Ui<'_>| cover(ui, &keys))).absolute().inset(0).aria_role(role).aria_label(label).tab_stop(stop).response();
            (response, response.clicked() || keys.iter().any(|key| ui.key_pressed_on(&response, *key)))
        }
        Some(mut on) => {
            // Only CPUI's own toggle can say whether it is on. It is as tall as the theme says.
            let space = ui.add(Drawn(|ui: &mut Ui<'_>| cover(ui, &[]))).absolute().inset(0).response().rect();
            let clear = Color::hex(0).alpha(0.0);
            let unseen = cpui::Theme {
                muted: clear,
                secondary: clear,
                foreground: clear,
                muted_foreground: clear,
                radius,
                control_height: space.h.max(1.0),
                ..ui.theme()
            };
            let response =
                ui.with_theme(unseen, |ui| ui.toggle(&mut on, label).absolute().inset(0).aria_role(role).tab_stop(stop).response());
            // It fills with an opaque colour under the pointer, so a clear cover takes the pointer,
            // and with it the focus: giving that to the toggle would scroll the page.
            let over = ui.add(Drawn(|ui: &mut Ui<'_>| cover(ui, &keys))).absolute().inset(0).tab_stop(false).response();
            shield = Some(over);
            (response, response.changed() || over.clicked() || keys.iter().any(|key| ui.key_pressed_on(&over, *key)))
        }
    };
    if target {
        ui.focus(&response);
        ui.request_repaint();
    }
    Group::add(what, Item { control: response, shield });
    (response, pressed || target && matches!(what, As::Choice(false)))
}

/// One control of a [`Group`], and the cover that has the focus after a press.
#[derive(Clone, Copy)]
struct Item {
    control: Response,
    shield: Option<Response>,
}

impl Item {
    fn any(&self, f: impl Fn(&Response) -> bool) -> bool {
        f(&self.control) || self.shield.as_ref().is_some_and(f)
    }

    fn focused(&self) -> bool {
        self.any(Response::focused)
    }
}

/// Controls of which Tab reaches one and the arrow keys the others.
struct Group {
    /// How many there were in the last frame, and which one Tab reaches: the focused one, else
    /// the chosen one.
    count: usize,
    stop: usize,
    /// The one an arrow key leads to in this frame.
    target: Option<usize>,
    items: Vec<Item>,
    chosen: Option<usize>,
}

impl Group {
    /// Draws `f` as a group, kept under `key`. A menu that has just opened takes the keyboard.
    fn show<R>(ui: &mut Ui<'_>, key: &str, menu: bool, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
        let kept = ui.local((key, "group"), || None::<(Vec<Item>, Option<usize>)>);
        let opens = menu && kept.is_none();
        let (last, chosen) = kept.unwrap_or_default();
        let mut target = opens.then_some(0);
        let focused = last.iter().position(Item::focused);
        // Alt and an arrow go back and forth through the pages.
        let alt = |ui: &Ui<'_>, key: Key| ui.input().shortcuts.contains(&Shortcut::new(key).alt());
        if !last.is_empty() {
            for (key, step) in [(Key::Up, last.len() - 1), (Key::Left, last.len() - 1), (Key::Down, 1), (Key::Right, 1)] {
                if let Some(at) = last.iter().position(|item| item.any(|part| ui.key_pressed_on(part, key)))
                    && !alt(ui, key)
                {
                    ui.take_key(key);
                    // From the chosen one, which may have moved on, as a playing lyric does.
                    target = Some((chosen.unwrap_or(at) + step) % last.len());
                }
            }
        }
        let stop = focused.or(chosen).unwrap_or_default();
        let outer = GROUP.replace(Some(Group { count: last.len(), stop, target, items: Vec::new(), chosen: None }));
        let result = f(ui);
        if let Some(Group { items, chosen, .. }) = GROUP.replace(outer) {
            // An open menu keeps the keyboard when its entry goes or a press outside takes it.
            if menu
                && focused.is_some()
                && target.is_none()
                && let Some(first) = items.first()
                && !items.iter().any(Item::focused)
            {
                ui.focus(&first.control);
            }
            let kept = Some((items, chosen));
            ui.local_mut((key, "group"), || None, |group| *group = kept);
        }
        result
    }

    /// Whether Tab reaches the control about to be drawn, and whether an arrow key does.
    fn next(what: As) -> (bool, bool) {
        GROUP.with_borrow(|group| match group {
            Some(group) if matches!(what, As::Choice(_) | As::MenuItem) => {
                let at = group.items.len();
                let stop = if group.stop < group.count { group.stop } else { 0 };
                (at == stop, group.target == Some(at))
            }
            _ => (true, false),
        })
    }

    fn add(what: As, item: Item) {
        GROUP.with_borrow_mut(|group| {
            if let Some(group) = group
                && matches!(what, As::Choice(_) | As::MenuItem)
            {
                if what == As::Choice(true) {
                    group.chosen = Some(group.items.len());
                }
                group.items.push(item);
            }
        });
    }
}

/// Groups the chips or cards drawn by `f`, of which one is chosen, under the name `label`: they
/// are one Tab stop, and the arrow keys choose among them. `f` returns their container.
pub fn choices(ui: &mut Ui<'_>, label: impl Display, f: impl FnOnce(&mut Ui<'_>) -> Response) -> Response {
    ui.add(Drawn(|ui: &mut Ui<'_>| Group::show(ui, "choices", false, f))).aria_role(Role::RadioGroup).aria_label(label).response()
}

/// Whether the next [`chip`] is one of several [`choices`] or stands alone.
fn chip_kind(on: bool) -> As {
    if GROUP.with_borrow(Option::is_some) { As::Choice(on) } else { As::Toggle(on) }
}

/// How a button looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// Filled with the accent colour: the one main action of a page or dialog.
    Primary,
    /// A bordered button.
    Outline,
    /// No fill until hovered: toolbars and rows.
    Ghost,
    /// Filled red: destructive actions.
    Danger,
}

/// The colour of a pill, banner or status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Success,
    Warning,
    Error,
}

impl Tone {
    pub fn color(self) -> Color {
        let p = pal();
        match self {
            Tone::Neutral => p.text_muted,
            Tone::Accent => p.accent,
            Tone::Success => p.success,
            Tone::Warning => p.warning,
            Tone::Error => p.error,
        }
    }
}

/// A Lucide icon in `color` at `size` logical pixels.
pub fn icon(ui: &mut Ui<'_>, glyph: Lucide, size: f32, color: Color) {
    let bitmap = icons::sized(ui, glyph, color, size);
    ui.image(&bitmap).size(size, size);
}

/// The bitmap of an icon for a button in `color`.
pub fn glyph(ui: &Ui<'_>, glyph: Lucide, color: Color) -> Bitmap {
    icons::sized(ui, glyph, color, 16.0)
}

fn button_text_color(variant: Variant) -> Color {
    let p = pal();
    match variant {
        Variant::Primary | Variant::Danger => Color::hex(0xFFFFFF),
        _ => p.text,
    }
}

/// A button with an optional leading icon. `key` makes it focusable from the keyboard map and
/// gives it a stable id.
pub fn button(ui: &mut Ui<'_>, key: &str, label: &str, lead: Option<Lucide>, variant: Variant) -> Response {
    let bitmap = lead.map(|g| glyph(ui, g, button_text_color(variant)));
    let response = ui.key(key, |ui| {
        let mut b = ui.button(label);
        if let Some(bitmap) = &bitmap {
            b = b.icon(bitmap);
        }
        b = match variant {
            Variant::Primary => b.primary(),
            Variant::Outline => b.outline(),
            Variant::Ghost => b.ghost(),
            Variant::Danger => b.danger(),
        };
        b.response()
    });
    mark(key, &response);
    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    focus_if_requested(ui, key, &response);
    response
}

/// Like [`button`], disabled when `disabled`.
pub fn button_if(ui: &mut Ui<'_>, key: &str, label: &str, lead: Option<Lucide>, variant: Variant, enabled: bool) -> bool {
    let bitmap = lead.map(|g| glyph(ui, g, button_text_color(variant)));
    keyed_if(ui, key, enabled, |ui| {
        let mut b = ui.button(label);
        if let Some(bitmap) = &bitmap {
            b = b.icon(bitmap);
        }
        b = match variant {
            Variant::Primary => b.primary(),
            Variant::Outline => b.outline(),
            Variant::Ghost => b.ghost(),
            Variant::Danger => b.danger(),
        };
        b.disabled(!enabled).response()
    })
    .clicked()
}

/// A square toolbar button showing only an icon; `label` is its tooltip and accessible name.
pub fn icon_button(ui: &mut Ui<'_>, key: &str, glyph: Lucide, label: &str) -> Response {
    icon_button_tinted(ui, key, glyph, label, pal().text_muted)
}

/// An icon button whose icon has `color`, such as red for a remove button.
pub fn icon_button_tinted(ui: &mut Ui<'_>, key: &str, glyph: Lucide, label: &str, color: Color) -> Response {
    icon_button_if(ui, key, glyph, label, color, true)
}

/// [`icon_button_tinted`], disabled unless `enabled`. Every icon button of the app is drawn here
/// or by [`toggle_icon_button_response`], so they share one size and one highlight.
pub fn icon_button_if(ui: &mut Ui<'_>, key: &str, glyph: Lucide, label: &str, color: Color, enabled: bool) -> Response {
    let bitmap = self::glyph(ui, glyph, color);
    let theme = cpui::Theme { muted: pal().press, ..ui.theme() };
    let response = ui.with_theme(theme, |ui| {
        keyed_if(ui, key, enabled, |ui| ui.button(label).icon(&bitmap).icon_only().ghost().small().disabled(!enabled).tooltip("").response())
    });
    tip(ui, &response, label);
    focus_if_requested(ui, key, &response);
    response
}

/// An icon button shown pressed while `on`.
pub fn toggle_icon_button(ui: &mut Ui<'_>, key: &str, glyph: Lucide, label: &str, on: bool) -> bool {
    toggle_icon_button_response(ui, key, glyph, label, on).clicked()
}

/// [`toggle_icon_button`] with its response, to anchor a menu to it.
pub fn toggle_icon_button_response(ui: &mut Ui<'_>, key: &str, glyph: Lucide, label: &str, on: bool) -> Press {
    let p = pal();
    let bitmap = self::glyph(ui, glyph, if on { p.accent } else { p.text_muted });
    let response = keyed(ui, key, |ui| {
        let area = ui
            .row()
            .size(theme::CONTROL_SMALL, theme::CONTROL_SMALL)
            .rounded(theme::RADIUS_ROW)
            .center()
            .when(on, |c| c.bg(p.selected))
            .hover(|s| s.bg(if on { p.selected } else { p.press }));
        press(area, As::Toggle(on), theme::RADIUS_ROW, label, |ui| {
            ui.image(&bitmap).size(16, 16);
        })
    });
    tip(ui, &response, label);
    focus_if_requested(ui, key, response.control());
    response
}

/// Shows `text` in a tooltip below the widget of `response`, centred on it. An icon-only button
/// still names an empty element tooltip, which CPUI asks for, so only this one shows.
pub fn tip(ui: &mut Ui<'_>, response: &Response, text: impl std::fmt::Display) {
    ui.tooltip_with(response, text).align(cpui::Align::Center);
}

/// A clickable row of content that highlights under the pointer, named `label`.
pub fn pressable(ui: &mut Ui<'_>, key: impl Display, what: As, label: impl Display, f: impl FnOnce(&mut Ui<'_>)) -> Press {
    let p = pal();
    let selected = matches!(what, As::Choice(true) | As::Toggle(true));
    keyed(ui, key, |ui| {
        let area = ui
            .row()
            .w_fill()
            .gap(10)
            .px(10)
            .py(6)
            .rounded(theme::RADIUS_ROW)
            .when(selected, |c| c.bg(p.selected))
            .hover(|s| s.bg(if selected { p.selected } else { p.press }));
        press(area, what, theme::RADIUS_ROW, label, f)
    })
}

/// A page inside the main island: a scrolling body, under a line with `status` and the page's
/// actions while there is a status to show. The sidebar and the title bar already name the page,
/// so it has no title. Returns the body's scroll area.
pub fn page(ui: &mut Ui<'_>, key: &str, status: Option<&str>, actions: impl FnOnce(&mut Ui<'_>), body: impl FnOnce(&mut Ui<'_>)) -> Response {
    ui.key(key, |ui| {
        ui.column().fill().children(|ui| {
            fit_page(ui);
            page_header(ui, status, actions);
            page_scroll(ui, page_side(), body)
        })
    })
}

/// Sets [`page_side`] for a page as wide as the space here, which keeps its content centred and
/// at most [`theme::PAGE_MAX`] wide.
pub fn fit_page(ui: &mut Ui<'_>) {
    let spare = (ui.available_width() - theme::PAGE_MAX) / 2.0;
    PAGE_SIDE.with(|side| side.set(spare.max(theme::PAGE_PAD).floor()));
}

/// Space at each side of the page's content.
pub fn page_side() -> f32 {
    PAGE_SIDE.with(Cell::get)
}

/// The line at the top of a page: what it holds and its actions. Only the page's top padding
/// without a status.
pub fn page_header(ui: &mut Ui<'_>, status: Option<&str>, actions: impl FnOnce(&mut Ui<'_>)) {
    let Some(status) = status else {
        ui.row().w_fill().h(theme::PAGE_TOP).children(|_| {});
        return;
    };
    let p = pal();
    ui.row().w_fill().px(page_side()).pt(theme::PAGE_TOP).pb(12).gap(10).items_center().children(|ui| {
        ui.row().w_fill().min_w(0).min_h(theme::CONTROL).items_center().children(|ui| {
            ui.text(status).font_medium().text_color(p.text_muted).truncate();
        });
        ui.row().gap(6).items_center().children(actions);
    });
}

/// The scrolling body of a page, `left` from its edge. Returns the scroll area.
pub fn page_scroll(ui: &mut Ui<'_>, left: f32, body: impl FnOnce(&mut Ui<'_>)) -> Response {
    ui.scroll()
        .fill()
        .children_with_response(|ui| {
            ui.column().w_fill().pl(left).pr(page_side()).pb(theme::PAGE_PAD).gap(14).children(body);
        })
        .1
}

/// A small heading above a group, like Winc's settings sections.
pub fn section_label(ui: &mut Ui<'_>, text: &str) {
    let p = pal();
    ui.text(text).text_sm().font_semibold().text_color(p.text_muted).truncate();
}

/// A rounded group of rows on the island, separated by thin lines (see [`separator`]).
pub fn group<R>(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let p = pal();
    ui.column().w_fill().max_h(1.0e6).bg(p.group).border(1, p.separator).rounded(theme::RADIUS_GROUP).overflow_hidden().children(f)
}

/// Texts of different sizes side by side, such as a title and its count, on one baseline.
pub fn on_baseline(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>)) {
    ui.container(cpui::Style::row().gap(8).items_baseline()).children(f);
}

/// A row inside a group: content on the left, controls on the right.
pub fn group_row<R>(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    ui.row().w_fill().min_h(theme::ROW).px(14).py(6).gap(10).items_center().children(f)
}

/// A [`group_row`] for one item of a list, highlighted under the pointer like a Library row.
pub fn list_row<R>(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let hover = pal().hover;
    ui.row().w_fill().min_h(theme::ROW_TALL).px(12).py(7).gap(12).items_center().hover(|st| st.bg(hover)).children(f)
}

/// A line between two rows of a group.
pub fn separator(ui: &mut Ui<'_>) {
    let p = pal();
    ui.row().w_fill().h(1).mx(14).bg(p.separator).children(|_| {});
}

/// A title with a description under it, filling the row.
pub fn row_text(ui: &mut Ui<'_>, title: &str, detail: Option<&str>) {
    let p = pal();
    ui.column().w_fill().gap(2).layout_priority(0.5).children(|ui| {
        ui.text(title).text_color(p.text).font_medium();
        if let Some(detail) = detail.filter(|d| !d.is_empty()) {
            ui.text(detail).text_sm().text_color(p.text_muted);
        }
    });
}

/// A small rounded label in a tone.
pub fn pill(ui: &mut Ui<'_>, text: &str, tone: Tone) {
    let color = tone.color();
    let bg = if tone == Tone::Neutral { pal().hover.mix(pal().group, 0.0) } else { color.alpha(0.14) };
    let fg = if tone == Tone::Neutral { pal().text_muted } else { color };
    ui.row().px(7).h(20).rounded(10).bg(bg).items_center().children(|ui| {
        ui.text(text).text_size(11).font_medium().text_color(fg).truncate();
    });
}

/// A pill with a leading icon.
pub fn pill_icon(ui: &mut Ui<'_>, glyph: Lucide, text: &str, tone: Tone) {
    let color = tone.color();
    let bg = color.alpha(if tone == Tone::Neutral { 0.1 } else { 0.14 });
    ui.row().pl(5).pr(7).h(20).gap(4).rounded(10).bg(bg).items_center().children(|ui| {
        icon(ui, glyph, 12.0, color);
        ui.text(text).text_size(11).font_medium().text_color(color).truncate();
    });
}

/// A coloured dot and a label, for statuses.
pub fn status(ui: &mut Ui<'_>, text: &str, tone: Tone) {
    let color = tone.color();
    ui.row().gap(6).items_center().children(|ui| {
        ui.row().size(7, 7).rounded(4).bg(color).children(|_| {});
        ui.text(text).text_sm().text_color(if tone == Tone::Neutral { pal().text_muted } else { color }).truncate();
    });
}

/// Cover art, or a placeholder while there is none.
pub fn cover(ui: &mut Ui<'_>, image: Option<&Image>, size: f32) {
    let p = pal();
    match image.and_then(Image::bitmap) {
        Some(bitmap) => {
            ui.row().size(size, size).rounded(theme::RADIUS_ROW).overflow_hidden().children(|ui| {
                ui.image(&bitmap).size(size, size);
            });
        }
        None => {
            ui.row().size(size, size).rounded(theme::RADIUS_ROW).bg(p.hover).center().children(|ui| {
                icon(ui, icons::MUSIC, (size * 0.42).clamp(12.0, 40.0), p.text_dim);
            });
        }
    }
}

/// The square at the start of a list row without a cover, as large as one. `None` shows a spinner.
pub fn icon_tile(ui: &mut Ui<'_>, glyph: Option<Lucide>, color: Color) {
    let p = pal();
    ui.row().size(theme::LEAD, theme::LEAD).rounded(theme::RADIUS_ROW).bg(p.hover).center().children(|ui| match glyph {
        Some(glyph) => icon(ui, glyph, 17.0, color),
        None => {
            ui.spinner().size(14);
        }
    });
}

/// An image that keeps its aspect ratio inside a square.
pub fn logo(ui: &mut Ui<'_>, image: Option<&Image>, size: f32) -> bool {
    match image.and_then(Image::bitmap) {
        Some(bitmap) => {
            ui.image(&bitmap).size(size, size);
            true
        }
        None => false,
    }
}

/// A centred message for a page or list with nothing to show.
pub fn empty(ui: &mut Ui<'_>, glyph: Lucide, title: &str, detail: &str, action: impl FnOnce(&mut Ui<'_>)) {
    let p = pal();
    ui.column().w_fill().min_h(260).py(36).center().gap(8).children(|ui| {
        emblem(ui, Some(glyph), p.group, p.text_muted);
        ui.text(title).text_size(15).font_semibold().text_color(p.text);
        if !detail.is_empty() {
            ui.column().max_w(440).children(|ui| {
                ui.text(detail).text_sm().text_color(p.text_muted).text_align(cpui::Align::Center);
            });
        }
        ui.row().gap(8).mt(6).children(action);
    });
}

/// The framed icon above an empty page's or drop zone's title. `None` shows a spinner.
pub fn emblem(ui: &mut Ui<'_>, glyph: Option<Lucide>, bg: Color, color: Color) {
    let p = pal();
    ui.row().size(48, 48).rounded(theme::RADIUS_ISLAND).bg(bg).border(1, p.separator).center().children(|ui| match glyph {
        Some(glyph) => icon(ui, glyph, 22.0, color),
        None => {
            ui.spinner().size(20);
        }
    });
}

/// What a [`drop_zone`] shows.
pub struct DropZone<'a> {
    pub key: &'a str,
    pub glyph: Lucide,
    pub title: &'a str,
    pub detail: &'a str,
    /// The key and label of its button.
    pub browse: (&'a str, &'a str),
    /// Files are over the window.
    pub active: bool,
    /// Dropped files are being handled, so it takes no press.
    pub busy: bool,
}

/// The dashed area that takes dropped files and opens a file dialog when pressed. Returns true
/// when pressed.
pub fn drop_zone(ui: &mut Ui<'_>, zone: &DropZone<'_>) -> bool {
    let p = pal();
    let lit = zone.active || zone.busy;
    let fill = if lit { p.group.mix(p.accent, if p.dark { 0.1 } else { 0.06 }) } else { p.group };
    // Strong enough to show over the hover fill as well.
    let edge = ui.theme().border_strong;
    let mut browse = false;
    let response = ui.key(zone.key, |ui| {
        ui.column()
            .w_fill()
            .h(320)
            .center()
            .gap(8)
            .rounded(theme::RADIUS_ISLAND)
            .bg(fill)
            .border(2, if lit { p.accent } else { edge })
            .border_dashed()
            .hover(|st| st.bg(if lit { fill } else { p.hover_over(p.group) }))
            .children_with_response(|ui| {
                emblem(ui, (!zone.busy).then_some(zone.glyph), p.card, if lit { p.accent } else { p.text_muted });
                ui.text(zone.title).text_size(15).font_semibold().text_color(p.text);
                ui.text(zone.detail).text_sm().text_color(p.text_muted);
                ui.row().mt(6).children(|ui| {
                    browse = button_if(ui, zone.browse.0, zone.browse.1, Some(icons::FOLDER), Variant::Primary, !zone.busy);
                });
            })
            .1
    });
    mark(zone.key, &response);
    if response.hovered() && !zone.busy {
        ui.set_cursor(CursorIcon::Pointer);
    }
    !zone.busy && (response.clicked() || browse)
}

/// Has screen readers say `text` once, at once when `urgent`. CPUI speaks only through its toasts,
/// so this shows one far outside the window for a moment.
pub fn say(ui: &mut Ui<'_>, urgent: bool, text: &str) {
    let serial = ui.local_mut("said", || 0_u64, |serial| {
        *serial += 1;
        *serial
    });
    ui.set_toast_insets(Edges { left: 0.0, right: 0.0, top: 1.0e5, bottom: 0.0 });
    let toast = ui.toast(text).key(("said", serial)).duration(Duration::from_secs(1));
    if urgent { toast.danger() } else { toast };
}

/// Marks what shows here as an alert reading `text`. Draws nothing.
pub fn alert(ui: &mut Ui<'_>, text: impl Display) {
    let unseen = Drawn(|ui: &mut Ui<'_>| ui.canvas(1, 1).pointer_events_none().paint(|_| {}));
    ui.add(unseen).absolute().aria_role(Role::Alert).aria_label(text);
}

/// Text on one line whose tooltip is the whole of it. CPUI shows no tooltip for bare text.
pub fn line(ui: &mut Ui<'_>, whole: impl Display, f: impl FnOnce(&mut Ui<'_>)) {
    let (_, area) = ui.row().w_fill().min_w(0).children_with_response(f);
    tip(ui, &area, whole);
}

/// A tinted message across the page, with an optional action on the right.
pub fn banner(ui: &mut Ui<'_>, key: &str, tone: Tone, title: &str, detail: &str, action: impl FnOnce(&mut Ui<'_>)) {
    let p = pal();
    let color = tone.color();
    let glyph = match tone {
        Tone::Error => icons::CIRCLE_X,
        Tone::Warning => icons::TRIANGLE_ALERT,
        Tone::Success => icons::CIRCLE_CHECK,
        _ => icons::CIRCLE_INFO,
    };
    ui.key(key, |ui| {
        ui.row()
            .w_fill()
            .px(12)
            .py(10)
            .gap(10)
            .items_center()
            .rounded(theme::RADIUS_GROUP)
            .bg(p.card.mix(color, if p.dark { 0.1 } else { 0.07 }))
            .border(1, color.alpha(0.35))
            .children(|ui| {
                if tone == Tone::Error {
                    alert(ui, format_args!("{title}. {detail}"));
                }
                icon(ui, glyph, 16.0, color);
                ui.column().w_fill().gap(2).children(|ui| {
                    ui.text(title).font_semibold().text_color(color);
                    if !detail.is_empty() {
                        ui.text(detail).text_sm().text_color(p.text_muted);
                    }
                });
                ui.row().gap(6).children(action);
            });
    });
}

/// A single-line text field bound to `edit`, with an optional leading icon. Keeps
/// `edit.focused` current, and focuses when its key was requested.
pub fn text_field(ui: &mut Ui<'_>, key: &str, edit: &mut TextEdit, placeholder: &str, lead: Option<Lucide>) -> Response {
    let p = pal();
    let bitmap = lead.map(|g| icons::sized(ui, g, p.text_dim, 15.0));
    let response = ui.key(key, |ui| {
        let mut field = ui.text_input(&mut edit.text).placeholder(placeholder);
        if let Some(bitmap) = &bitmap {
            field = field.icon(bitmap);
        }
        field.aria_label(placeholder).response()
    });
    edit.focused = response.focused();
    mark(key, &response);
    focus_if_requested(ui, key, &response);
    response
}

/// Winc-style tabs: the current one raised with an accent tint, the others flat. `name` says what
/// they choose.
pub fn tabs<V: PartialEq + Clone>(ui: &mut Ui<'_>, key: &str, name: &str, value: &mut V, items: &[(V, &str)]) -> bool {
    let p = pal();
    let mut picked = None;
    ui.key(key, |ui| {
        choices(ui, name, |ui| {
            let tabs = ui.row().gap(4).items_center().children_with_response(|ui| {
                for (i, (v, label)) in items.iter().enumerate() {
                    let on = v == value;
                    // By its name less a count, so the focus stays on it when others come or go.
                    let kind = |label: &'_ str| label.split(" (").next().unwrap_or_default().to_owned();
                    let same = items[..i].iter().filter(|(_, other)| kind(other) == kind(label)).count();
                    let response = ui.key((kind(label), same), |ui| {
                        let area = ui
                            .row()
                            .h(26)
                            .px(12)
                            .rounded(theme::RADIUS_GROUP)
                            .items_center()
                            .when(on, |c| c.bg(p.tab_fill).border(1, p.tab_edge))
                            .when(!on, |c| c.border(1, p.separator))
                            .hover(|s| if on { s } else { s.bg(p.press) });
                        press(area, As::Choice(on), theme::RADIUS_GROUP, *label, |ui| {
                            ui.text(*label).text_sm().font_medium().text_color(if on { p.text } else { p.text_muted });
                        })
                    });
                    mark(format_args!("{key}/segment{i}"), &response);
                    if response.hovered() {
                        ui.set_cursor(CursorIcon::Pointer);
                    }
                    if response.clicked() && !on {
                        picked = Some(v.clone());
                    }
                }
            });
            tabs.1
        });
    });
    let changed = picked.is_some();
    if let Some(picked) = picked {
        *value = picked;
    }
    changed
}

/// One choice or filter, drawn like a tab with an optional picture before its label. Returns
/// whether it was pressed. Those of which one is chosen go in [`choices`].
pub fn chip(ui: &mut Ui<'_>, key: &str, label: &str, lead: Option<&Bitmap>, on: bool) -> bool {
    chip_response(ui, key, label, lead, on, true).clicked()
}

/// Whether chips with these labels and a picture each fit side by side, `gap` apart, in `width`.
/// Judged by the usual width of a letter, on the safe side.
pub fn chips_fit<'a>(labels: impl Iterator<Item = &'a str>, gap: f32, width: f32) -> bool {
    let total: f32 = labels.map(|label| 40.0 + label.chars().count() as f32 * 6.8 + gap).sum();
    total - gap <= width
}

/// A [`chip`] of only its picture, named by a tooltip.
pub fn chip_picture(ui: &mut Ui<'_>, key: &str, label: &str, lead: &Bitmap) -> bool {
    let response = chip_response(ui, key, label, Some(lead), false, false);
    tip(ui, &response, label);
    response.clicked()
}

fn chip_response(ui: &mut Ui<'_>, key: &str, label: &str, lead: Option<&Bitmap>, on: bool, named: bool) -> Press {
    let p = pal();
    keyed(ui, key, |ui| {
        let area = ui
            .row()
            .h(26)
            .px(10)
            .gap(6)
            .rounded(theme::RADIUS_GROUP)
            .items_center()
            .when(on, |c| c.bg(p.tab_fill).border(1, p.tab_edge))
            .when(!on, |c| c.border(1, p.separator))
            .hover(|st| if on { st } else { st.bg(p.press) });
        press(area, chip_kind(on), theme::RADIUS_GROUP, label, |ui| {
            if let Some(lead) = lead {
                ui.image(lead).size(14, 14);
            }
            if named {
                ui.text(label).text_sm().font_medium().text_color(if on { p.text } else { p.text_muted });
            }
        })
    })
}

/// A confirmation dialog shown while `open`. Returns `Some(true)` when confirmed and
/// `Some(false)` when dismissed; `None` while it waits.
#[allow(clippy::too_many_arguments)]
pub fn confirm(ui: &mut Ui<'_>, key: &str, open: bool, title: &str, detail: &str, cancel: &str, confirm: &str, danger: bool) -> Option<bool> {
    if !open {
        if ui.is_dialog_open(key) {
            ui.close_dialog(key);
        }
        return None;
    }
    if !ui.is_dialog_open(key) && !ui.dialog_dismissed(key) {
        ui.open_dialog(key);
    }
    let mut dialog = ui.alert_dialog(key, title).description(detail).cancel(cancel).confirm(confirm);
    if danger {
        dialog = dialog.danger();
    }
    if dialog.confirmed() {
        return Some(true);
    }
    if ui.dialog_dismissed(key) {
        return Some(false);
    }
    None
}

/// Seconds as m:ss, or h:mm:ss from an hour.
pub fn clock(seconds: f32) -> String {
    let s = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (s / 3600, s / 60 % 60, s % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// A thin progress bar; `None` while the length is unknown.
pub fn progress(ui: &mut Ui<'_>, fraction: Option<f32>) {
    // The track uses `muted`, which is the group colour progress bars usually sit on.
    let p = pal();
    let track = cpui::Theme { muted: p.border, ..ui.theme() };
    ui.with_theme(track, |ui| {
        ui.progress(fraction.map(|f| f64::from(f.clamp(0.0, 1.0))));
    });
}

/// A dropdown menu under `trigger`, aligned to its end. Returns true when a press lands outside
/// it, which should close it; the menu is not drawn that frame. The menu takes the keyboard as it
/// opens, and `button`, the part of `trigger` that takes it, gets it back afterwards.
pub fn popup_menu(ui: &mut Ui<'_>, key: &str, trigger: &Response, button: &Response, min_w: f32, f: impl FnOnce(&mut Ui<'_>)) -> bool {
    use cpui::{Align, Place, Side};
    let p = pal();
    let scrim = format!("{key}-scrim");
    let outside = ui.key(scrim.as_str(), |ui| ui.overlay(Place::Fill).children_with_response(|_| {}).1);
    mark(&scrim, &outside);
    if outside.clicked() {
        return true;
    }
    let place = Place::Anchored { anchor: trigger.rect(), side: Side::Bottom, align: Align::End };
    MENU.set(Some((*button, true, false)));
    ui.key(key, |ui| {
        ui.overlay_for(trigger, place)
            .min_w(min_w)
            .p(4)
            .gap(1)
            .bg(p.popup)
            .border(1, p.border)
            .rounded(theme::RADIUS_GROUP)
            .shadow(16, 4, Color::hex(0).alpha(if p.dark { 0.45 } else { 0.14 }))
            .children(|ui| Group::show(ui, "menu", true, f));
    });
    false
}

/// One entry of a [`popup_menu`]; true when chosen.
pub fn menu_item(ui: &mut Ui<'_>, key: impl Display, glyph: Lucide, label: &str, danger: bool) -> bool {
    let p = pal();
    let response = pressable(ui, key, As::MenuItem, label, |ui| {
        icon(ui, glyph, 15.0, if danger { p.error } else { p.text_muted });
        ui.text(label).text_color(if danger { p.error } else { p.text });
    });
    if let Some((button, drawn, focused)) = MENU.get() {
        MENU.set(Some((button, drawn, focused || response.control().focused())));
        if response.clicked() {
            // Before a dialog that the entry opens takes it.
            ui.focus(&button);
        }
    }
    response.clicked()
}

