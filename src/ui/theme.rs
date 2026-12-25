//! Winc-style colours and sizes on top of CPUI's theme.
//!
//! The window is a "frame" colour with rounded "islands" (cards) on it: the sidebar, the page and
//! the status bar sit on the frame, as in the Winc editor. Each preset has a dark and a light set
//! of base tokens; hover, selection, borders and group fills are derived from them by laying the
//! ink colour (white on dark, black on light) over the card colour.

use crate::preset::ThemePreset;
use cpui::{Color, Theme};

/// Island margin and gap: the frame shows this much around and between the islands.
pub const ISLAND_GAP: f32 = 6.0;
/// Corner radius of islands.
pub const RADIUS_ISLAND: f32 = 12.0;
/// Corner radius of rows, buttons and inputs.
pub const RADIUS_ROW: f32 = 6.0;
/// Corner radius of popups, tabs and groups.
pub const RADIUS_GROUP: f32 = 8.0;
/// Height of the top bar.
pub const TOP_BAR: f32 = 40.0;
/// Height of the status bar.
pub const STATUS_BAR: f32 = 26.0;
/// Width of the sidebar island.
pub const SIDEBAR: f32 = 216.0;
/// Height of a regular button or input.
pub const CONTROL: f32 = 28.0;
/// Height of a small (toolbar) button.
pub const CONTROL_SMALL: f32 = 24.0;
/// Height of a row inside a group.
pub const ROW: f32 = 40.0;
/// Height of a tall row (title and description).
pub const ROW_TALL: f32 = 54.0;
/// Side of the cover or icon at the start of a list row.
pub const LEAD: f32 = 40.0;
/// Page padding inside the main island.
pub const PAGE_PAD: f32 = 20.0;
/// The widest a page's content gets; wider windows leave space on both sides.
pub const PAGE_MAX: f32 = 1120.0;
/// Space above the content of a page.
pub const PAGE_TOP: f32 = 16.0;
/// Body text size.
pub const FONT: f32 = 13.0;
/// Small text size.
pub const FONT_SMALL: f32 = 12.0;
/// The window's minimum size.
pub const MIN_WINDOW: (f32, f32) = (1024.0, 600.0);

/// The base colours of one palette.
#[derive(Clone, Copy)]
struct Tokens {
    dark: bool,
    frame: u32,
    card: u32,
    popup: u32,
    text: u32,
    text_muted: u32,
    text_dim: u32,
    accent: u32,
    accent_fill: u32,
    error: u32,
    warning: u32,
    success: u32,
}

#[allow(clippy::too_many_arguments)]
const fn dark(frame: u32, card: u32, popup: u32, text: u32, text_muted: u32, text_dim: u32, accent: u32, accent_fill: u32) -> Tokens {
    Tokens { dark: true, frame, card, popup, text, text_muted, text_dim, accent, accent_fill, error: 0xF07F7F, warning: 0xE2BA6A, success: 0x5FBFA0 }
}

const fn light(frame: u32, card: u32, popup: u32, text: u32, text_muted: u32, text_dim: u32, accent: u32) -> Tokens {
    Tokens { dark: false, frame, card, popup, text, text_muted, text_dim, accent, accent_fill: accent, error: 0xC2373A, warning: 0x9A6200, success: 0x16805F }
}

/// Winc's "Night" and "Day" palettes, the default pair.
const NIGHT: Tokens = dark(0x15171C, 0x1B1E24, 0x23272E, 0xD4D8DF, 0x959CA8, 0x656C78, 0x78AEF2, 0x3D6FC4);
const DAY: Tokens = light(0xE9EBEF, 0xFBFBFC, 0xFFFFFF, 0x24272E, 0x5C6370, 0x9AA0AB, 0x2B66D2);
/// Winc's softer "Slate" and warm "Paper" palettes.
const SLATE: Tokens = dark(0x1E2127, 0x252930, 0x2C3038, 0xCED3DB, 0x99A0AC, 0x6C7380, 0x7DB2F2, 0x4472C2);
const PAPER: Tokens = light(0xEAE6DE, 0xF7F4EE, 0xFCFAF6, 0x2A2824, 0x5F5A52, 0x9C968C, 0x2A62C8);

const BUTTER_DARK: Tokens = dark(0x1A1813, 0x211F19, 0x2A2720, 0xE3DDCF, 0xA69F8F, 0x736C5E, 0xE8C35A, 0x9A7420);
const BUTTER_LIGHT: Tokens = light(0xF1ECDD, 0xFCFAF3, 0xFFFFFF, 0x2B2718, 0x635C49, 0xA19A85, 0x8A6200);
const CHOCOLATE_DARK: Tokens = dark(0x1A1412, 0x221A17, 0x2B221E, 0xE6DAD3, 0xA8968C, 0x76665D, 0xE09A6E, 0x9C5833);
const CHOCOLATE_LIGHT: Tokens = light(0xEFE7E2, 0xFBF8F6, 0xFFFFFF, 0x2E221C, 0x6A5850, 0xA6958C, 0x9C4F27);
const GOTHIC: Tokens = dark(0x121016, 0x18151E, 0x211D29, 0xE0DBE8, 0x9C94AA, 0x6A6378, 0xB89AF0, 0x6E4CB8);
const MATCHA_DARK: Tokens = dark(0x141814, 0x1A1F1A, 0x222822, 0xD8E0D6, 0x97A495, 0x667264, 0x8CC98A, 0x467F45);
const MATCHA_LIGHT: Tokens = light(0xE7ECE5, 0xFAFBF9, 0xFFFFFF, 0x222A21, 0x58654F, 0x98A393, 0x2F7A33);
const Y2K_DARK: Tokens = dark(0x17131A, 0x1E1822, 0x27202C, 0xEAD9EC, 0xAA94AE, 0x786580, 0xF28BD0, 0xB0438C);
const Y2K_LIGHT: Tokens = light(0xF3E8F2, 0xFDF8FC, 0xFFFFFF, 0x2E1F2C, 0x6C5468, 0xA892A4, 0xB4307F);

fn tokens(preset: ThemePreset, dark: bool) -> Tokens {
    match (preset, dark || preset.always_dark()) {
        (ThemePreset::Neutral, true) => NIGHT,
        (ThemePreset::Neutral, false) => DAY,
        (ThemePreset::Stone, true) => SLATE,
        (ThemePreset::Stone, false) => PAPER,
        (ThemePreset::Butter, true) => BUTTER_DARK,
        (ThemePreset::Butter, false) => BUTTER_LIGHT,
        (ThemePreset::Chocolate, true) => CHOCOLATE_DARK,
        (ThemePreset::Chocolate, false) => CHOCOLATE_LIGHT,
        (ThemePreset::Gothic, _) => GOTHIC,
        (ThemePreset::Matcha, true) => MATCHA_DARK,
        (ThemePreset::Matcha, false) => MATCHA_LIGHT,
        (ThemePreset::Y2k, true) => Y2K_DARK,
        (ThemePreset::Y2k, false) => Y2K_LIGHT,
    }
}

/// `over` laid over `base` at `amount` (0–1).
fn over(over: Color, base: Color, amount: f32) -> Color {
    base.mix(over, amount)
}

/// The colours the interface draws with, beyond CPUI's own theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// The window behind the islands.
    pub frame: Color,
    /// Islands: sidebar, page and status bar.
    pub card: Color,
    /// Menus, dialogs and toasts.
    pub popup: Color,
    /// A group of rows inside an island.
    pub group: Color,
    /// Borders of groups and inputs.
    pub border: Color,
    /// Lines between the rows of a group.
    pub separator: Color,
    /// A row under the pointer.
    pub hover: Color,
    /// A button, tab or other control under the pointer: stronger than `hover`, so it shows what
    /// can be pressed even on a row that is highlighted too.
    pub press: Color,
    /// The selected row or navigation item.
    pub selected: Color,
    /// The current tab's fill and edge.
    pub tab_fill: Color,
    pub tab_edge: Color,
    pub text: Color,
    pub text_muted: Color,
    pub text_dim: Color,
    /// Lines, icons and links in the accent colour.
    pub accent: Color,
    /// Areas filled with the accent colour, under white text.
    pub accent_fill: Color,
    pub error: Color,
    pub warning: Color,
    pub success: Color,
    /// Behind modal dialogs.
    pub scrim: Color,
}

impl Palette {
    /// `hover` drawn over `base`, solid. An element with a solid fill fades to this under the
    /// pointer: a fade from a solid fill to the translucent `hover` passes through a light grey.
    pub fn hover_over(&self, base: Color) -> Color {
        base.mix(self.hover.alpha(1.0), self.hover.a)
    }

    /// `press` drawn over `base`, solid, for controls with a solid fill (see [`Self::hover_over`]).
    pub fn press_over(&self, base: Color) -> Color {
        base.mix(self.press.alpha(1.0), self.press.a)
    }

    pub fn new(preset: ThemePreset, dark: bool) -> Palette {
        let t = tokens(preset, dark);
        let dark = t.dark;
        let ink = if dark { Color::hex(0xFFFFFF) } else { Color::hex(0x000000) };
        let card = Color::hex(t.card);
        let accent_fill = Color::hex(t.accent_fill);
        let (fill, edge) = if dark { (0.24, 0.6) } else { (0.1, 0.45) };
        Palette {
            dark,
            frame: Color::hex(t.frame),
            card,
            popup: Color::hex(t.popup),
            group: over(ink, card, if dark { 0.035 } else { 0.03 }),
            border: over(ink, card, if dark { 0.07 } else { 0.09 }),
            separator: ink.alpha(if dark { 0.06 } else { 0.07 }),
            hover: ink.alpha(if dark { 0.05 } else { 0.045 }),
            press: ink.alpha(if dark { 0.12 } else { 0.1 }),
            selected: over(accent_fill, card, if dark { 0.32 } else { 0.16 }),
            tab_fill: over(accent_fill, card, fill),
            tab_edge: over(accent_fill, card, edge),
            text: Color::hex(t.text),
            text_muted: Color::hex(t.text_muted),
            text_dim: Color::hex(t.text_dim),
            accent: Color::hex(t.accent),
            accent_fill,
            error: Color::hex(t.error),
            warning: Color::hex(t.warning),
            success: Color::hex(t.success),
            scrim: Color::hex(0x000000).alpha(if dark { 0.55 } else { 0.3 }),
        }
    }

    /// CPUI's theme with these colours, so built-in widgets match the islands.
    pub fn theme(&self) -> Theme {
        let base = if self.dark { Theme::dark() } else { Theme::light() };
        let ink = if self.dark { Color::hex(0xFFFFFF) } else { Color::hex(0x000000) };
        let white = Color::hex(0xFFFFFF);
        let danger_fill = if self.dark { self.error.mix(Color::hex(0x000000), 0.35) } else { self.error };
        Theme {
            background: self.card,
            foreground: self.text,
            surface: if self.dark { over(ink, self.card, 0.03) } else { Color::hex(0xFFFFFF) },
            // The fill of outline and ghost buttons under the pointer.
            muted: self.press_over(self.group),
            muted_foreground: self.text_muted,
            border: self.border,
            border_strong: over(ink, self.card, if self.dark { 0.16 } else { 0.2 }),
            accent: self.accent_fill,
            accent_hover: self.accent_fill.mix(white, 0.2),
            accent_active: self.accent_fill.mix(Color::hex(0x000000), 0.12),
            accent_foreground: white,
            secondary: over(ink, self.card, if self.dark { 0.08 } else { 0.06 }),
            secondary_foreground: self.text,
            danger: danger_fill,
            danger_hover: danger_fill.mix(white, 0.2),
            danger_active: danger_fill.mix(Color::hex(0x000000), 0.12),
            danger_foreground: white,
            success: self.success,
            success_foreground: white,
            warning: self.warning,
            warning_foreground: if self.dark { Color::hex(0x1B1E24) } else { white },
            ring: self.accent.alpha(if self.dark { 0.45 } else { 0.32 }),
            shadow: Color::hex(0x000000).alpha(if self.dark { 0.5 } else { 0.14 }),
            scrim: self.scrim,
            tooltip: self.popup,
            tooltip_foreground: self.text,
            selection: self.accent_fill.alpha(if self.dark { 0.45 } else { 0.25 }),
            font_size: FONT,
            font_size_sm: FONT_SMALL,
            font_size_heading: 16.0,
            font_size_title: 20.0,
            radius_sm: 4.0,
            radius: RADIUS_ROW,
            radius_lg: RADIUS_GROUP,
            control_height_sm: CONTROL_SMALL,
            control_height: CONTROL,
            control_height_lg: 34.0,
            row_height: 28.0,
            ..base
        }
    }
}
