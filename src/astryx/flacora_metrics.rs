//! App-owned geometry that Rune Kit's component metrics do not cover.
//! Dimensions use logical pixels; ratios and raster scales are unitless.
//! Preset-dependent colors, type and radii stay on Kit. The groups Astryx's components share
//! (spacing, badges, sidebar, icons, borders, focus) come from its `LAYOUT`.

use super::shared::layout::{
    BadgeMetrics, BorderMetrics, FocusMetrics, IconMetrics, LAYOUT, SidebarMetrics, Spacing,
};

#[derive(Clone, Copy, Debug)]
pub struct FlacoraMetrics {
    pub window: WindowMetrics,
    pub motion: MotionMetrics,
    pub spacing: Spacing,
    pub badge: BadgeMetrics,
    pub spinner: SpinnerMetrics,
    pub artwork: ArtworkMetrics,
    pub sidebar: SidebarMetrics,
    pub queue: QueueMetrics,
    pub library: LibraryMetrics,
    pub catalog: CatalogMetrics,
    pub verifier: VerifierMetrics,
    pub settings: SettingsMetrics,
    pub overlay: OverlayMetrics,
    pub icons: IconMetrics,
    pub border: BorderMetrics,
    pub focus: FocusMetrics,
}

#[derive(Clone, Copy, Debug)]
pub struct WindowMetrics {
    pub min_width: f32,
    pub min_height: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct MotionMetrics {
    /// Response and loop duration are seconds; feather is logical pixels.
    pub extensions_response: f32,
    pub extensions_bounce: f32,
    pub extensions_feather: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct SpinnerMetrics {
    pub inline: f32,
    pub large: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct ArtworkMetrics {
    pub catalog_cover: f32,
    pub job_cover: f32,
    pub library_cover: f32,
    pub catalog_row: f32,
    pub catalog_tile: f32,
    pub kind_tile: f32,
    pub kind_glyph: f32,
    pub drop_frame: f32,
    pub drop_glyph: f32,
    pub app_logo: f32,
    pub app_fallback: f32,
    pub app_glyph: f32,
    pub project_logo: f32,
    pub project_scale: f32,
    /// Placeholder glyph size relative to its artwork box.
    pub placeholder_ratio: f32,
    pub round_radius: f32,
    pub provider_inline: f32,
    pub provider_source: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct QueueMetrics {
    /// An estimate for virtual rows, not a fixed card height.
    pub estimated_row_height: f32,
    pub menu_min_width: f32,
    pub log_max_height: f32,
    pub destination_max_width: f32,
    pub route_min_height: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct LibraryMetrics {
    pub seek_width: f32,
    pub volume_width: f32,
    pub estimated_row_height: f32,
    pub timestamp_width: f32,
    pub search_width: f32,
    pub lookup_label_width: f32,
    pub lookup_label_height: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct CatalogMetrics {
    pub tile_width: f32,
    pub edge_fade: f32,
    pub scroll_fraction: f32,
    pub estimated_row_height: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct VerifierMetrics {
    pub spectrum_height: f32,
    pub detail_width: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct SettingsMetrics {
    pub label_width: f32,
    pub preset_padding_y: f32,
    pub mode_width: f32,
    pub default_picker_width: f32,
    pub layout_picker_width: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct OverlayMetrics {
    pub toast_width: f32,
    pub toast_margin: f32,
    pub drop_inset: f32,
    pub dash_length: f32,
    pub dash_gap: f32,
    pub file_drop_width: f32,
    pub file_drop_height: f32,
    pub file_drop_dash_length: f32,
}

/// The existing Flacora layout, shared by every Astryx preset.
pub const FLACORA: FlacoraMetrics = FlacoraMetrics {
    window: WindowMetrics {
        min_width: 1024.0,
        min_height: 600.0,
    },
    motion: MotionMetrics {
        extensions_response: 0.26,
        extensions_bounce: 0.0,
        extensions_feather: 4.0,
    },
    spacing: LAYOUT.spacing,
    badge: LAYOUT.badge,
    spinner: SpinnerMetrics {
        inline: 14.0,
        large: 24.0,
    },
    artwork: ArtworkMetrics {
        catalog_cover: 64.0,
        job_cover: 56.0,
        library_cover: 44.0,
        catalog_row: 44.0,
        catalog_tile: 134.0,
        kind_tile: 44.0,
        kind_glyph: 22.0,
        drop_frame: 56.0,
        drop_glyph: 28.0,
        app_logo: 38.0,
        app_fallback: 32.0,
        app_glyph: 18.0,
        project_logo: 18.0,
        project_scale: 3.0,
        placeholder_ratio: LAYOUT.parts.placeholder_ratio,
        round_radius: 999.0,
        provider_inline: 14.0,
        provider_source: 16.0,
    },
    sidebar: LAYOUT.sidebar,
    queue: QueueMetrics {
        estimated_row_height: 96.0,
        menu_min_width: 180.0,
        log_max_height: 180.0,
        destination_max_width: 300.0,
        route_min_height: 30.0,
    },
    library: LibraryMetrics {
        seek_width: 152.0,
        volume_width: 80.0,
        estimated_row_height: 65.0,
        timestamp_width: 76.0,
        search_width: 240.0,
        lookup_label_width: 112.0,
        lookup_label_height: 32.0,
    },
    catalog: CatalogMetrics {
        tile_width: 152.0,
        edge_fade: 12.0,
        scroll_fraction: 0.85,
        estimated_row_height: 61.0,
    },
    verifier: VerifierMetrics {
        spectrum_height: 252.0,
        detail_width: 776.0,
    },
    settings: SettingsMetrics {
        label_width: 168.0,
        preset_padding_y: 7.0,
        mode_width: 248.0,
        default_picker_width: 148.0,
        layout_picker_width: 200.0,
    },
    overlay: OverlayMetrics {
        toast_width: LAYOUT.parts.toast_width,
        toast_margin: 24.0,
        drop_inset: 28.0,
        dash_length: 8.0,
        dash_gap: 4.0,
        file_drop_width: 560.0,
        file_drop_height: 224.0,
        file_drop_dash_length: 6.0,
    },
    icons: LAYOUT.icons,
    border: LAYOUT.border,
    focus: LAYOUT.focus,
};
