//! Astryx design components for Rune. Application state and business callbacks live in ui/.
//!
//! The design system (theme, components, Lucide glyphs, shared layout) is `shared/`, vendored
//! from the local `astryx-rune` reference that twitter-dl uses too; never edit it here (see its
//! VENDORED.md). This module adds Flacora's own layout metrics (`FLACORA`).
mod flacora_metrics;
mod file_drop;
mod shared;
pub mod theme;
pub use file_drop::file_drop_target;
pub use shared::*;

pub fn page_title(k: &theme::Kit, title: &str, actions: Vec<rune::El>) -> rune::El {
    rune::row()
        .key("page-head")
        .w_full()
        .gap(LAYOUT.spacing.group)
        .center_y()
        .flex_wrap()
        .child(
            rune::text(title.to_owned())
                .role("heading")
                .font(k.heading)
                .color(k.c.text_strong)
                .grow(1.0)
                .shrink()
                .min_w(LAYOUT.page.header_min_width),
        )
        .children(actions)
}

pub fn status_details<S: 'static>(
    k: &theme::Kit,
    open: bool,
    content: rune::El,
    toggle: impl Fn(&mut S) + 'static,
) -> rune::El {
    rune_kit::Collapsible::new("Status Details", open)
        .arrow_always()
        .on_toggle(toggle)
        .child(content)
        .build(k)
}
