//! Astryx design for Rune: the theme presets, fonts, tokens and metrics, the Rune Kit profiles
//! built from them, the layout geometry, Lucide glyphs, and the components drawn with them.
//!
//! This folder is the reference copy in `astryx-rune`. Apps vendor it whole with
//! `cargo run --bin sync -- <app folder>`; never edit a vendored copy, change it here and sync.
//! It refers to itself only through `super::` and relative paths, so it works wherever an app
//! mounts it, and it depends on nothing but `rune` and `rune-kit`.
//!
//! `Rune core -> Rune Kit -> astryx -> app kit -> screens`: it knows nothing of an app's
//! state; components take generic callbacks. Direct Rune Kit construction belongs here.
// A vendored library: each app uses only part of it, and only some apps declare the
// `markdown` feature its Markdown support is behind.
#![allow(dead_code, unused_imports, unexpected_cfgs)]

mod collection;
mod components;
mod feedback;
pub mod icons;
pub mod layout;
#[cfg(feature = "markdown")]
mod markdown;
mod media;
mod patterns;
mod preset;
mod shell;
mod surfaces;
pub mod theme;
mod widgets;

pub use components::{
    Button, Collapsible, Divider, IconButton, Menu, MenuItem, SegmentedControl, Sidebar, SidebarRow, Slider, Spinner, Stage,
    StageZoom, TextArea, TextInput, ToastRegion, Checkbox, context_menu, help_look, select,
};
pub use feedback::{Switch, Toast, picker, progress, progress_bar, switch, theme_option, wrapping_picker};
pub use collection::{SelectAll, Selection, select_all_box, virtual_grid, virtual_list};
pub use layout::{LAYOUT, Layout};
#[cfg(feature = "markdown")]
pub use markdown::markdown;
pub use media::{bar_meter, chart_frame, colormap, colormap_legend, follow_line, media_controls, synced_lines, volume};
pub use patterns::{Tab, avatar, banner, clock, dialog_body, drop_zone, field_row, pagination, seek_bar, skeleton, tabs};
pub use preset::ThemePreset;
pub use surfaces::{Dropdown, GlyphButton, brand, dialog_title, modal, modal_locked, modal_panel, modal_surface, surface};
pub use shell::{
    QueueRow, SubnavItem, WindowButtons, action_card, back_to_top, info_tip, reorder_list, status_bar, subnav, title_bar,
    toast_stack, toast_stack_above,
};
pub use rune_kit::{ButtonVariant, ControlSize, IconButtonVariant, Placement, ScrollBar, popover};
// Rune Kit components that take their whole look from the Kit, so they already draw in the
// Astryx preset: apps reach them through here rather than Rune Kit. (Markdown needs Rune
// Kit's `markdown` feature, which the apps leave off.)
pub use rune_kit::{
    Cell, ColorPicker, Combobox, ComboboxOption, ComboboxState, Dialog, HoverCard, Hsv,
    Keybind, KeybindVariant, List, ListItem, NumberField, NumberFieldState, Popover,
    ProgressCircle, RadioGroup, RadioItem, Select, SelectAppearance, SortDir, Table, TableColumn, TableState, TableStyle,
    Toolbar,
    Tooltip,
};
pub use theme::{FAMILY, FONTS, Kit, families, kit};
pub use widgets::*;

/// A status: the toast palettes. `Info` is the neutral one, for news that is neither good nor bad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Success = 0,
    Warning = 1,
    Error = 2,
    Info = 3,
}

/// The window's root: the page with overlays (menus, dialogs, toasts) above it.
pub fn root(base: rune::El, overlays: Vec<rune::El>) -> rune::El {
    rune_kit::root(base, overlays)
}

#[cfg(test)]
mod tests;
