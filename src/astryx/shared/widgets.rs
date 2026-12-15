//! Shared Astryx surfaces, controls and composition patterns.
use super::icons;
use super::Kit;
use super::theme::FOCUS_RING_WIDTH;
use super::layout::{CARD_PADDING, LAYOUT, PAGE_CONTENT_MAX_WIDTH, PAGE_INSET};
use super::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, SegmentedControl};
use rune::{
    Color, El, Icon, Image, LiveRegion, ScrollSpec, SurfaceFit, TextEdit, Tx, col, el, icon, row,
    text,
};
use rune_kit::{Badge, BadgeVariant, ScrollBar, ScrollBarStyle, StateColors};

pub fn page(key: &'static str) -> El {
    col()
        .key(key)
        .w_full()
        .max_w(PAGE_CONTENT_MAX_WIDTH + 2.0 * PAGE_INSET)
        .grow(1.0)
        .min_h(0.0)
        .padding(PAGE_INSET)
        .gap(LAYOUT.spacing.section)
}

/// Page title with a one-line description and actions on the right.
pub fn page_header(k: &Kit, title: &str, subtitle: &str, actions: Vec<El>) -> El {
    page_header_with_subtitle(
        k,
        title,
        text(subtitle.to_owned())
            .font(k.ty.body)
            .color(k.c.text_muted)
            .wrap(),
        actions,
    )
}

pub fn page_header_with_subtitle(k: &Kit, title: &str, subtitle: El, actions: Vec<El>) -> El {
    let mut head = row()
        .key("page-head")
        .w_full()
        .gap(LAYOUT.spacing.group)
        .center_y()
        .flex_wrap()
        .child(
            col()
                .gap(LAYOUT.spacing.small)
                .grow(1.0)
                .shrink()
                .min_w(LAYOUT.page.header_min_width)
                .child(
                    text(title.to_owned())
                        .role("heading")
                        .font(k.heading)
                        .color(k.c.text_strong),
                )
                .child(subtitle),
        );
    for action in actions {
        head = head.child(action);
    }
    head
}

/// A heading above a group of rows, with an optional count badge.
pub fn section(k: &Kit, title: impl Into<String>, count: Option<usize>) -> El {
    let mut head = row().gap(LAYOUT.spacing.inline).center_y().child(
        text(title.into())
            .role("heading")
            .font(k.subheading)
            .color(k.c.text_strong)
            .truncate(),
    );
    if let Some(count) = count {
        head = head.child(badge(k, count.to_string()));
    }
    head
}

/// A [`surface`](super::surface) of the full width, 12 points inside its edge, around `body`.
pub fn card(k: &Kit, key: impl Into<String>, body: El) -> El {
    super::surface(k).key(key.into()).role("group").w_full().min_w(0.0).padding(CARD_PADDING).child(body)
}

pub fn badge(k: &Kit, label: impl Into<String>) -> El {
    Badge::new(label)
        .variant(BadgeVariant::Subtle)
        .build(k)
        .px(LAYOUT.badge.padding_x)
        .h(LAYOUT.badge.height)
        .radius(LAYOUT.badge.radius)
}

pub fn badge_with_icon(k: &Kit, label: &str, leading: El) -> El {
    row()
        .center()
        .gap(LAYOUT.spacing.small)
        .pr(LAYOUT.spacing.inline)
        .child(leading.a11y_hidden())
        .child(badge(k, label).px(0.0).fill(Color::TRANSPARENT))
}

pub fn segmented(k: &Kit, key: &str, control: SegmentedControl) -> El {
    control.build(k, key)
}

pub fn filter_group(key: &str, label: &str) -> El {
    row()
        .key(key.to_owned())
        .role("radiogroup")
        .label(label.to_owned())
        .focus_group()
        .gap(LAYOUT.spacing.small)
        .center_y()
        .flex_wrap()
}

pub fn filter_button<S: 'static>(
    k: &Kit,
    key: String,
    label: String,
    selected: bool,
    leading: Option<El>,
    select: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let mut button = Button::new(label.clone())
        .variant(if selected {
            ButtonVariant::Submit
        } else {
            ButtonVariant::Neutral
        })
        .control_size(ControlSize::Small)
        .on_press_tx(move |s, tx| {
            if !selected {
                select(s, tx);
            }
        });
    if let Some(leading) = leading {
        button = button.label_with(move |font, ink| {
            row()
                .gap(LAYOUT.spacing.label)
                .center_y()
                .child(leading.a11y_hidden())
                .child(text(label).font(font).color(ink))
        });
    }
    button
        .compact()
        .build(k)
        .key(key)
        .role("radio")
        .checked(selected)
        .focus_selected(selected)
}

pub fn error_banner(k: &Kit, key: String, title: &str, detail: El, action: Option<El>) -> El {
    row()
        .key(key)
        .role("alert")
        .live_region(LiveRegion::Assertive)
        .w_full()
        .min_w(0.0)
        .gap(LAYOUT.spacing.group)
        .padding(LAYOUT.spacing.group)
        .items_start()
        .radius(k.radius.lg)
        .fill(k.c.danger.bg)
        .child(
            icon(&icons::CIRCLE_X, LAYOUT.icons.large)
                .color(k.c.danger.icon)
                .a11y_hidden(),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(LAYOUT.spacing.text)
                .child(
                    text(title.to_owned())
                        .font(k.alert_heading)
                        .color(k.c.danger.fg)
                        .wrap(),
                )
                .child(detail.font(k.ty.body).color(k.c.danger.fg).wrap()),
        )
        .children(action)
}

pub fn confirmation_dialog<S: 'static>(
    k: &Kit,
    key: &str,
    title: &str,
    detail: String,
    trigger: &str,
    [keep, confirm]: [El; 2],
    dismiss: impl Fn(&mut S) + 'static,
) -> El {
    let metrics = k.metrics.dialog.expect("Astryx dialog metrics");
    let dialog = col()
        .key(format!("{key}-dialog"))
        .role("alertdialog")
        .label(title.to_owned())
        .description(detail.clone())
        .w_full()
        .max_w(LAYOUT.parts.dialog_max_width)
        .padding(metrics.padding)
        .gap(LAYOUT.spacing.section)
        .radius(metrics.radius)
        .fill(k.c.surface_float)
        .border(LAYOUT.border.normal, k.c.border_base)
        .modal(true, dismiss)
        .modal_click_outside(false)
        .focus_return(trigger.to_owned())
        .child(
            col()
                .gap(LAYOUT.spacing.small)
                .child(
                    text(title.to_owned())
                        .role("heading")
                        .font(metrics.title.unwrap_or(k.subheading))
                        .color(k.c.text_strong),
                )
                .child(
                    text(detail)
                        .key(format!("{key}-counts"))
                        .font(k.ty.body)
                        .color(k.c.text_muted)
                        .wrap(),
                ),
        )
        .child(
            row()
                .gap(LAYOUT.spacing.inline)
                .justify_end()
                .child(keep.autofocus().default_button())
                .child(confirm),
        );
    el().key(format!("{key}-overlay"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(k.c.scrim)
        .padding(LAYOUT.parts.overlay_margin)
        .center()
        .child(dialog)
}

pub fn scroll_bar_style(k: &Kit) -> ScrollBarStyle {
    ScrollBarStyle::from_kit(k)
        .thumb(k.colors.scroll_thumb)
        .thumb_hover(k.colors.scroll_thumb_hover)
}

pub fn page_scroll(k: &Kit, body: El) -> El {
    let bar = scroll_bar_style(k);
    body.scroll(ScrollSpec {
        stick_bottom: false,
    })
    .scroll_anchor()
    .grow(1.0)
    .min_h(0.0)
    // Place the thumb in the page's right gutter.
    .pr(bar.strip())
    .mr(-bar.strip())
    .scroll_bar_styled(bar)
}

pub fn status_badge(k: &Kit, glyph: &'static Icon, label: &str, status: Option<StateColors>) -> El {
    let (bg, ink) = status.map_or((k.c.layer_03, k.c.text_muted), |c| (c.bg, c.fg));
    row()
        .role("status")
        .label(label.to_owned())
        .h(LAYOUT.badge.height)
        .px(LAYOUT.badge.padding_x)
        .gap(LAYOUT.spacing.small)
        .center()
        .radius(LAYOUT.badge.status_radius)
        .fill(bg)
        .child(icon(glyph, LAYOUT.icons.badge).color(ink).a11y_hidden())
        .child(
            text(label.to_owned())
                .font(k.ty.small_medium)
                .color(ink)
                .a11y_hidden(),
        )
}

/// Cover art with a music icon as its placeholder.
pub fn cover(k: &Kit, image: Option<&Image>, size: f32) -> El {
    let base = el()
        .size(size, size)
        .radius(k.radius.md)
        .fill(k.c.layer_02)
        .a11y_hidden();
    match image.filter(|i| i.error().is_none()) {
        Some(image) => base.pixels_fit(image.pixels(), SurfaceFit::Fill),
        None => base.center().child(
            icon(&icons::MUSIC, size * LAYOUT.parts.placeholder_ratio).color(k.c.icon_muted),
        ),
    }
}

pub fn icon_button<S: 'static>(
    k: &Kit,
    key: &str,
    glyph: &'static Icon,
    label: &str,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    IconButton::new(glyph)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Large)
        .label(label)
        .help(label)
        .on_press(on_press)
        .build(k)
        .key(key.to_owned())
}

pub fn clear_input_button<S: 'static>(
    k: &Kit,
    input_key: &'static str,
    label: &'static str,
    edit: impl Fn(&mut S) -> &mut TextEdit + 'static,
) -> El {
    IconButton::new(&icons::X)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .label(label)
        .help(label)
        .on_press_tx(move |s: &mut S, tx| {
            *edit(s) = TextEdit::default();
            tx.focus_when_shown(input_key, false);
        })
        .build(k)
}

pub fn danger_icon_button<S: 'static>(
    k: &Kit,
    key: &str,
    glyph: &'static Icon,
    label: &str,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    IconButton::new(glyph)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Large)
        .danger()
        .label(label)
        .help(label)
        .on_press(on_press)
        .build(k)
        .key(key.to_owned())
}

pub fn button<S: 'static>(
    k: &Kit,
    key: &str,
    label: &str,
    glyph: Option<&'static Icon>,
    variant: ButtonVariant,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    let mut b = Button::new(label)
        .variant(variant)
        .control_size(ControlSize::Regular)
        .on_press(on_press);
    if let Some(glyph) = glyph {
        b = b.icon(glyph);
    }
    b.action().build(k).key(key.to_owned())
}

/// A centred illustration, message and optional action, sized to its content.
pub fn empty_state(
    k: &Kit,
    key: &str,
    glyph: &'static Icon,
    title: impl Into<String>,
    body: impl Into<String>,
    action: Option<El>,
) -> El {
    let body = body.into();
    let mut state = col()
        .key(key.to_owned())
        .w_full()
        .gap(LAYOUT.spacing.inline)
        .padding(LAYOUT.spacing.inset)
        .center()
        .child(
            icon(glyph, LAYOUT.page.empty_icon)
                .color(k.c.icon_base)
                .a11y_hidden(),
        )
        .child(
            text(title.into())
                .role("heading")
                .level(3)
                .font(k.subheading)
                .color(k.c.text_strong)
                .wrap()
                .align(rune::Align::Center),
        );
    if !body.is_empty() {
        state = state.child(
            text(body)
                .font(k.ty.small)
                .color(k.c.text_muted)
                .max_w(LAYOUT.page.empty_text_width)
                .wrap()
                .align(rune::Align::Center),
        );
    }
    state.children(action)
}

/// An [`empty_state`] that fills the rest of its page, its content centred in it.
pub fn empty_page(
    k: &Kit,
    key: &str,
    glyph: &'static Icon,
    title: impl Into<String>,
    body: impl Into<String>,
    action: Option<El>,
) -> El {
    // `grow` also lets it shrink, so the page's scroll keeps it to the space left.
    empty_state(k, key, glyph, title, body, action).grow(1.0).min_h(0.0)
}

pub fn inline_link(k: &Kit, key: String, label: String) -> El {
    let metrics = k
        .inline_controls
        .metrics
        .button
        .expect("Astryx inline control metrics")
        .regular;
    row()
        .key(key)
        .role("link")
        .label(label.clone())
        .help(label)
        .focusable(true)
        .h(metrics.height)
        .px(metrics.padding_x)
        .center_y()
        .radius(metrics.radius)
        .cursor(rune::Cursor::Pointer)
        .hover(k.c.hover)
        .focus_ring(
            LAYOUT.focus.width,
            LAYOUT.focus.offset,
            k.c.border_focus,
        )
}

/// One section of an [`Accordion`]: a title that toggles its content.
pub struct AccordionItem {
    title: String,
    expanded: bool,
    disabled: bool,
    content: Vec<El>,
    toggle: Option<Box<dyn FnOnce(El) -> El>>,
}

impl AccordionItem {
    pub fn new(title: impl Into<String>) -> Self {
        Self { title: title.into(), expanded: false, disabled: false, content: Vec::new(), toggle: None }
    }
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn child(mut self, child: El) -> Self {
        self.content.push(child);
        self
    }
    pub fn on_toggle<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.toggle = Some(Box::new(move |trigger: El| trigger.on_press(f)));
        self
    }
    pub fn on_toggle_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.toggle = Some(Box::new(move |trigger: El| trigger.on_press(f)));
        self
    }
}

/// Stacked sections in one bordered frame, divided by rules, each opening below its title.
#[derive(Default)]
pub struct Accordion {
    items: Vec<AccordionItem>,
    width: Option<f32>,
}

impl Accordion {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn item(mut self, item: AccordionItem) -> Self {
        self.items.push(item);
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    pub fn build(self, k: &Kit) -> El {
        let radius = k.radius.md;
        let count = self.items.len();
        let mut frame = col()
            .role("group")
            .radius(radius)
            .border(LAYOUT.border.normal, k.c.border_base)
            .items_stretch();
        frame = match self.width {
            Some(width) => frame.w(width),
            None => frame.w_full(),
        };
        for (i, item) in self.items.into_iter().enumerate() {
            let (first, last) = (i == 0, i + 1 == count);
            // The trigger's hover fill follows the frame's rounded corners at its ends.
            let top = if first { radius } else { 0.0 };
            let bottom = if last && !item.expanded { radius } else { 0.0 };
            let enabled = !item.disabled && item.toggle.is_some();
            let ink = if item.disabled { k.c.text_muted } else { k.c.text_strong };
            let mut trigger = row()
                .key("trigger")
                .role("button")
                .label(item.title.clone())
                .expanded(item.expanded)
                .focusable(enabled)
                .disabled(!enabled)
                .w_full()
                .min_h(LAYOUT.sidebar.row_height + LAYOUT.spacing.small)
                .px(LAYOUT.spacing.group)
                .gap(LAYOUT.spacing.inline)
                .center_y()
                .corners([top, top, bottom, bottom])
                .focus_ring(FOCUS_RING_WIDTH, -FOCUS_RING_WIDTH, k.c.border_focus)
                .child(text(item.title).font(k.ty.ui_medium).color(ink).grow(1.0).min_w(0.0).a11y_hidden())
                .child(
                    icon(if item.expanded { &icons::CHEVRON_UP } else { &icons::CHEVRON_DOWN }, LAYOUT.icons.inline)
                        .color(k.c.text_muted)
                        .a11y_hidden(),
                );
            if enabled {
                trigger = trigger.cursor(rune::Cursor::Pointer).hover(k.c.hover).press(k.c.pressed);
                if let Some(toggle) = item.toggle {
                    trigger = toggle(trigger);
                }
            }
            let mut section = col().key(format!("item{i}")).items_stretch().child(trigger);
            if !first {
                section = section.border_sides([LAYOUT.border.normal, 0.0, 0.0, 0.0], k.c.border_base);
            }
            if item.expanded {
                section = section.child(
                    col()
                        .key("content")
                        .role("region")
                        .px(LAYOUT.spacing.group)
                        .pb(LAYOUT.spacing.group)
                        .gap(LAYOUT.spacing.inline)
                        .children(item.content),
                );
            }
            frame = frame.child(section);
        }
        frame
    }
}
