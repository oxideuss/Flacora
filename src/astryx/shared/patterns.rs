//! Patterns desktop apps share that Rune Kit has no component for: navigation tabs, pagination,
//! loading skeletons, tone banners, avatars, drop zones, a seek bar and setting rows.
use rune::{Color, Cursor, El, Icon, Image, LiveRegion, LoopSpec, SurfaceFit, col, el, icon, row, text};

use super::{
    IconButton, IconButtonVariant, Kit, Slider, Tone, badge, icons,
    layout::LAYOUT,
    theme::{FOCUS_RING_OFFSET, FOCUS_RING_WIDTH},
};

/// One tab of [`tabs`]: its label and an optional count shown in a badge.
pub struct Tab {
    pub label: String,
    pub count: Option<usize>,
}

impl Tab {
    pub fn new(label: impl Into<String>) -> Self {
        Self { label: label.into(), count: None }
    }

    pub fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }
}

/// Navigation tabs over a page's content: labels on a hairline, the current one in full ink
/// over an accent bar. Tab `i` is keyed `{key}/tab{i}`.
pub fn tabs<S: 'static>(
    k: &Kit,
    key: &str,
    label: &str,
    items: Vec<Tab>,
    current: usize,
    pick: impl Fn(&mut S, usize) + Clone + 'static,
) -> El {
    let count = items.len();
    let mut strip = row()
        .key(key.to_owned())
        .role("tablist")
        .label(label.to_owned())
        .focus_group()
        .w_full()
        .gap(LAYOUT.spacing.small)
        .border_sides([0.0, 0.0, LAYOUT.border.normal, 0.0], k.c.border_base);
    for (index, tab) in items.into_iter().enumerate() {
        let selected = index == current;
        let pick = pick.clone();
        let mut head = row()
            .gap(LAYOUT.spacing.label)
            .center_y()
            .child(
                text(tab.label.clone())
                    .font(if selected { k.ty.ui_medium } else { k.ty.ui })
                    .color(if selected { k.c.text_strong } else { k.c.text_muted }),
            );
        if let Some(count) = tab.count {
            head = head.child(badge(k, count.to_string()));
        }
        strip = strip.child(
            col()
                .key(format!("tab{index}"))
                .role("tab")
                .label(tab.label)
                .checked(selected)
                .position_in_set(index + 1, count)
                .focusable(true)
                .focus_selected(selected)
                .focus_ring(FOCUS_RING_WIDTH, FOCUS_RING_OFFSET, k.c.border_focus)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut S| pick(s, index))
                .child(row().h(36.0).px(LAYOUT.spacing.row).center_y().radius(k.radius.xs).hover(k.c.hover).child(head))
                .child(el().w_full().h(2.0).radius(1.0).fill(if selected { k.c.bg_accent } else { Color::TRANSPARENT })),
        );
    }
    strip
}

/// Previous and next around "Page n of m" and the nearby page numbers. `page` counts from 0;
/// page `i`'s button is keyed `{key}/page{i}`.
pub fn pagination<S: 'static>(
    k: &Kit,
    key: &str,
    page: usize,
    pages: usize,
    go: impl Fn(&mut S, usize) + Clone + 'static,
) -> El {
    let pages = pages.max(1);
    let page = page.min(pages - 1);
    let arrow = |glyph: &'static Icon, label: &str, target: Option<usize>| {
        let go = go.clone();
        let mut button = IconButton::new(glyph).variant(IconButtonVariant::Ghost).label(label).help(label);
        if let Some(target) = target {
            button = button.on_press(move |s: &mut S| go(s, target));
        }
        button.disabled(target.is_none()).build(k)
    };
    let first = page.saturating_sub(2).min(pages.saturating_sub(5));
    let numbers = (first..pages.min(first + 5)).map(|index| {
        let go = go.clone();
        let selected = index == page;
        row()
            .key(format!("page{index}"))
            .role("button")
            .label(format!("Page {}", index + 1))
            .checked(selected)
            .focusable(true)
            .focus_ring(FOCUS_RING_WIDTH, FOCUS_RING_OFFSET, k.c.border_focus)
            .cursor(Cursor::Pointer)
            .size(LAYOUT.badge.interactive_height, LAYOUT.badge.interactive_height)
            .center()
            .radius(k.radius.xs)
            .fill(if selected { k.c.layer_04 } else { Color::TRANSPARENT })
            .hover(if selected { k.c.layer_04 } else { k.c.hover })
            .on_press(move |s: &mut S| go(s, index))
            .child(
                text((index + 1).to_string())
                    .font(k.ty.ui_medium)
                    .color(if selected { k.c.text_strong } else { k.c.text_muted })
                    .a11y_hidden(),
            )
    });
    row()
        .key(key.to_owned())
        .role("navigation")
        .label("Pages")
        .gap(LAYOUT.spacing.small)
        .center_y()
        .child(arrow(&icons::CHEVRON_LEFT, "Previous page", page.checked_sub(1)))
        .children(numbers)
        .child(arrow(&icons::CHEVRON_RIGHT, "Next page", (page + 1 < pages).then_some(page + 1)))
        .child(
            text(format!("Page {} of {pages}", page + 1))
                .font(k.ty.small)
                .color(k.c.text_muted)
                .ml(LAYOUT.spacing.inline),
        )
}

/// A placeholder block that pulses while its content loads, in the strong border colour so it
/// reads on cards as well as pages. Stagger `index` so a list's rows
/// pulse one after another.
pub fn skeleton(k: &Kit, width: Option<f32>, height: f32, radius: f32, index: usize) -> El {
    let block = el()
        .h(height)
        .radius(radius)
        .fill(k.c.border_strong)
        .looping(LoopSpec::opacity(1.6, 0.1 * index as f64, 0.4, 0.9))
        .a11y_hidden();
    match width {
        Some(width) => block.w(width),
        None => block.w_full(),
    }
}

/// A full-width notice in a status's colours: info, success, warning or error.
pub fn banner(k: &Kit, key: String, tone: Option<Tone>, title: &str, detail: El, action: Option<El>) -> El {
    let (colors, glyph, role) = match tone {
        None | Some(Tone::Info) => (k.c.info, &icons::CIRCLE_INFO, "status"),
        Some(Tone::Success) => (k.c.success, &icons::CIRCLE_CHECK, "status"),
        Some(Tone::Warning) => (k.c.warning, &icons::TRIANGLE_ALERT, "alert"),
        Some(Tone::Error) => (k.c.danger, &icons::CIRCLE_X, "alert"),
    };
    row()
        .key(key)
        .role(role)
        .live_region(if role == "alert" { LiveRegion::Assertive } else { LiveRegion::Polite })
        .w_full()
        .min_w(0.0)
        .gap(LAYOUT.spacing.group)
        .padding(LAYOUT.spacing.group)
        .items_start()
        .radius(k.radius.lg)
        .fill(colors.bg)
        .child(icon(glyph, LAYOUT.icons.large).color(colors.icon).a11y_hidden())
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(LAYOUT.spacing.text)
                .child(text(title.to_owned()).font(k.alert_heading).color(colors.fg).wrap())
                .child(detail.font(k.ty.body).color(colors.fg).wrap()),
        )
        .children(action)
}

/// A person's picture in a circle of `size`, cropped to fill, or a person glyph half its size
/// while there is none.
pub fn avatar(k: &Kit, picture: Option<&rune::Pixels>, size: f32) -> El {
    let base = el().size(size, size).radius(size / 2.0).clip_rounded(size / 2.0).fill(k.c.layer_02).center();
    match picture {
        Some(picture) => base.pixels_fit(picture, SurfaceFit::Fill),
        None => base.child(icon(&icons::USER, size / 2.0).color(k.c.icon_muted)),
    }
}

/// Where files can be dropped: a glyph, a title and a hint in a bordered well that lights up
/// while files are over it. The app wires `on_drop_files` and `on_drop_hover` on the result.
pub fn drop_zone(k: &Kit, key: &str, glyph: &'static Icon, title: &str, hint: &str, active: bool) -> El {
    col()
        .key(key.to_owned())
        .role("group")
        .label(title.to_owned())
        .w_full()
        .min_h(160.0)
        .gap(LAYOUT.spacing.inline)
        .padding(LAYOUT.spacing.inset)
        .center()
        .radius(k.card_radius)
        .fill(if active { k.colors.drop_target_active } else { k.c.layer_01 })
        .border(LAYOUT.border.emphasis, if active { k.c.border_focus } else { k.c.border_strong })
        .child(icon(glyph, 28.0).color(if active { k.c.icon_base } else { k.c.icon_muted }).a11y_hidden())
        .child(text(title.to_owned()).font(k.ty.body_medium).color(k.c.text_strong))
        .child(text(hint.to_owned()).font(k.ty.small).color(k.drop_hint))
}

/// `seconds` as `m:ss`, or `h:mm:ss` from an hour.
pub fn clock(seconds: f32) -> String {
    let total = seconds.max(0.0) as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// A media seek bar: the elapsed time, a slider over the duration, and the total.
///
/// The times use tabular digits and the elapsed one keeps the total's width, so the slider
/// holds still while the position changes.
pub fn seek_bar<S: 'static>(
    k: &Kit,
    key: &str,
    label: &str,
    position: f32,
    duration: f32,
    width: f32,
    seek: impl Fn(&mut S, f32) + 'static,
) -> El {
    let digits = k.ty.small.features("'tnum' 1");
    let time = |seconds: f32| text(clock(seconds)).font(digits).color(k.c.text_muted).a11y_hidden();
    // An invisible, zero-height copy of the total widens the elapsed time to match it.
    let elapsed = col().items_end().child(time(position)).child(time(duration).opacity(0.0).h(0.0));
    row()
        .gap(LAYOUT.spacing.inline)
        .center_y()
        .child(elapsed)
        .child(
            Slider::new(key, position.clamp(0.0, duration.max(0.0)))
                .range(0.0..=duration.max(0.001))
                .step(1.0)
                .label(label)
                .hide_label()
                .width(width)
                .on_change(move |s: &mut S, value, _| seek(s, value))
                .build(k),
        )
        .child(time(duration))
}

/// A setting: its name and an optional line of help on the left, its control on the right.
pub fn field_row(k: &Kit, title: &str, description: &str, control: El) -> El {
    let mut words = col().grow(1.0).shrink().min_w(0.0).gap(LAYOUT.spacing.text).child(
        text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_strong).wrap(),
    );
    if !description.is_empty() {
        words = words.child(text(description.to_owned()).font(k.ty.small).color(k.c.text_muted).wrap());
    }
    row().w_full().min_h(LAYOUT.sidebar.row_height).gap(LAYOUT.spacing.section).center_y().child(words).child(control)
}

/// A dialog's body with the dialog's own padding around it, for Rune Kit's [`Dialog`], which
/// pads only its header.
///
/// [`Dialog`]: rune_kit::Dialog
pub fn dialog_body(k: &Kit, content: El) -> El {
    let padding = k.metrics.dialog.map_or(LAYOUT.spacing.section, |dialog| dialog.padding);
    col().w_full().min_w(0.0).px(padding).pb(padding).gap(LAYOUT.spacing.inline).child(content)
}
