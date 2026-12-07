use rune::{Color, TextStyle};
use rune_kit::{Kit, PaletteSeed, PopupRowMetrics, Radius, StateColors};

pub const SIDEBAR_WIDTH: f32 = 216.0;
pub const TOOLBAR_HEIGHT: f32 = 52.0;
pub const FOOTER_HEIGHT: f32 = 42.0;
pub const CATEGORY_RAIL_HEIGHT: f32 = 44.0;
pub const READER_MEASURE: f32 = 620.0;
pub const FRAME_GAP: f32 = 8.0;

pub const RADIUS_CONTROL: f32 = 8.0;
pub const RADIUS_CARD: f32 = 12.0;
pub const RADIUS_SETTINGS_GROUP: f32 = 10.0;
pub const RADIUS_DIALOG: f32 = 14.0;
pub const RADIUS_MENU: f32 = 12.0;
pub const RADIUS_PANE: f32 = 12.0;
pub const RADIUS_PRIMARY: f32 = 11.0;
pub const RADIUS_VIEWPORT_FALLBACK: f32 = 8.0;

pub const TEXT_SCALE_MIN: f32 = 0.8;
pub const TEXT_SCALE_MAX: f32 = 1.5;
pub const TEXT_SCALE_STEP: f32 = 0.1;
pub const NARROW_WINDOW_BREAKPOINT: f32 = 760.0;
pub const SPLIT_READER_BREAKPOINT: f32 = 1200.0;
pub const NARROW_LIST_CONTAINER_BREAKPOINT: f32 = 400.0;
pub const COARSE_TARGET_SIZE: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CornerRadius {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl CornerRadius {
    pub const fn uniform(radius: f32) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }

    pub const fn mark(small: f32, large: f32) -> Self {
        Self {
            top_left: small,
            top_right: large,
            bottom_right: small,
            bottom_left: large,
        }
    }

    pub fn scaled(self, scale: f32) -> Self {
        Self {
            top_left: self.top_left * scale,
            top_right: self.top_right * scale,
            bottom_right: self.bottom_right * scale,
            bottom_left: self.bottom_left * scale,
        }
    }

    pub fn uniform_fallback(self) -> f32 {
        self.top_right.max(self.bottom_left)
    }
}

pub const RADIUS_MARK_SMALL: CornerRadius = CornerRadius::mark(3.0, 10.0);
pub const RADIUS_MARK: CornerRadius = CornerRadius::mark(4.0, 14.0);
pub const RADIUS_MARK_LARGE: CornerRadius = CornerRadius::mark(6.0, 22.0);
pub const RADIUS_AVATAR_FRACTIONS: CornerRadius = CornerRadius::mark(0.18, 0.46);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadiusTokens {
    pub control: f32,
    pub card: f32,
    pub settings_group: f32,
    pub dialog: f32,
    pub menu: f32,
    pub pane: f32,
    pub primary: f32,
    pub viewport_fallback: f32,
    pub frame_gap: f32,
    pub mark_small: CornerRadius,
    pub mark: CornerRadius,
    pub mark_large: CornerRadius,
    pub avatar_fractions: CornerRadius,
}

impl RadiusTokens {
    pub const EMC2: Self = Self {
        control: RADIUS_CONTROL,
        card: RADIUS_CARD,
        settings_group: RADIUS_SETTINGS_GROUP,
        dialog: RADIUS_DIALOG,
        menu: RADIUS_MENU,
        pane: RADIUS_PANE,
        primary: RADIUS_PRIMARY,
        viewport_fallback: RADIUS_VIEWPORT_FALLBACK,
        frame_gap: FRAME_GAP,
        mark_small: RADIUS_MARK_SMALL,
        mark: RADIUS_MARK,
        mark_large: RADIUS_MARK_LARGE,
        avatar_fractions: RADIUS_AVATAR_FRACTIONS,
    };

    pub fn avatar(size: f32) -> CornerRadius {
        RADIUS_AVATAR_FRACTIONS.scaled(size)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppearanceMode {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemePreset {
    Mass,
    #[default]
    Graphite,
    Midnight,
    Forest,
}

impl ThemePreset {
    pub const ALL: [Self; 4] = [Self::Mass, Self::Graphite, Self::Midnight, Self::Forest];

    pub fn stable_id(self) -> &'static str {
        match self {
            Self::Mass => "black",
            Self::Graphite => "graphite",
            Self::Midnight => "midnight",
            Self::Forest => "forest",
        }
    }

    pub fn label(self, dark: bool) -> &'static str {
        match (self, dark) {
            (Self::Mass, true) => "Mass",
            (Self::Mass, false) => "Lumen",
            (Self::Graphite, _) => "Graphite",
            (Self::Midnight, _) => "Midnight",
            (Self::Forest, _) => "Forest",
        }
    }

    pub fn from_stable_id(id: &str) -> Option<Self> {
        match id {
            "black" | "mass" => Some(Self::Mass),
            "graphite" => Some(Self::Graphite),
            "midnight" => Some(Self::Midnight),
            "forest" => Some(Self::Forest),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AccentChoice {
    Energy,
    #[default]
    Blue,
    Purple,
    Pink,
    Orange,
    Green,
    Graphite,
}

impl ThemePreset {
    pub fn seed_color(self, dark: bool) -> &'static str {
        match (self, dark) {
            (Self::Mass, true) => "#150510",
            (Self::Mass, false) => "#f8e8e8",
            (Self::Graphite, true) => "#0c0c0e",
            (Self::Graphite, false) => "#ebebed",
            (Self::Midnight, true) => "#0b1020",
            (Self::Midnight, false) => "#e1e7f3",
            (Self::Forest, true) => "#0b1410",
            (Self::Forest, false) => "#dfeae3",
        }
    }
}

impl AccentChoice {
    pub const ALL: [Self; 7] = [
        Self::Energy,
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Orange,
        Self::Green,
        Self::Graphite,
    ];

    pub fn stable_id(self) -> &'static str {
        match self {
            Self::Energy => "energy",
            Self::Blue => "blue",
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::Orange => "orange",
            Self::Green => "green",
            Self::Graphite => "graphite",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Energy => "Energy",
            Self::Blue => "Blue",
            Self::Purple => "Purple",
            Self::Pink => "Pink",
            Self::Orange => "Orange",
            Self::Green => "Green",
            Self::Graphite => "Graphite",
        }
    }

    pub fn color(self, dark: bool) -> Color {
        hex(match (self, dark) {
            (Self::Energy, true) => "#e05cbe",
            (Self::Energy, false) => "#a50685",
            (Self::Blue, true) => "#7aa2ff",
            (Self::Blue, false) => "#1d4ed8",
            (Self::Purple, true) => "#a78bfa",
            (Self::Purple, false) => "#7c3aed",
            (Self::Pink, true) => "#f472b6",
            (Self::Pink, false) => "#db2777",
            (Self::Orange, true) => "#fb923c",
            (Self::Orange, false) => "#ea580c",
            (Self::Green, true) => "#4ade80",
            (Self::Green, false) => "#16a34a",
            (Self::Graphite, true) => "#a0a0a6",
            (Self::Graphite, false) => "#636366",
        })
    }

    pub fn pinned_primary(self) -> Option<(Color, Color)> {
        match self {
            Self::Energy => Some((hex("#a50685"), hex("#fff3f2"))),
            _ => None,
        }
    }

    pub fn primary_fill(self, dark: bool) -> Color {
        if let Some((fill, _)) = self.pinned_primary() {
            fill
        } else if self == Self::Blue {
            hex("#286cf2")
        } else {
            self.color(dark)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

impl Density {
    pub fn full_width_row_height(self) -> f32 {
        match self {
            Self::Comfortable => 40.0,
            Self::Compact => 32.0,
        }
    }

    pub fn card_height(self) -> f32 {
        match self {
            // Comfortable cards are three lines (sender/time, subject, preview)
            // like the original 100px row; compact drops the preview.
            Self::Comfortable => 100.0,
            Self::Compact => 48.0,
        }
    }

    pub fn scaled_full_width_row_height(self, scale: f32) -> f32 {
        self.full_width_row_height() * sanitize_text_scale(scale)
    }

    pub fn scaled_card_height(self, scale: f32) -> f32 {
        self.card_height() * sanitize_text_scale(scale)
    }

    pub fn row_font_size(self) -> f32 {
        match self {
            Self::Comfortable => 14.0,
            Self::Compact => 13.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BackdropMode {
    #[default]
    Off,
    Subtle,
    Glass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostEnvironment {
    Windows11,
    WindowsLegacy,
    MacOSPre26,
    MacOS26,
    Linux,
    Browser,
}

impl HostEnvironment {
    pub fn viewport_radius(self) -> f32 {
        match self {
            Self::MacOSPre26 => 10.0,
            Self::MacOS26 => 14.0,
            Self::Windows11 => 8.0,
            Self::WindowsLegacy => 0.0,
            Self::Linux | Self::Browser => RADIUS_VIEWPORT_FALLBACK,
        }
    }

    pub fn material_for(self, mode: BackdropMode) -> WindowMaterial {
        match (self, mode) {
            (_, BackdropMode::Off) => WindowMaterial::None,
            (Self::Windows11, BackdropMode::Subtle) => WindowMaterial::Mica,
            (Self::Windows11, BackdropMode::Glass) => WindowMaterial::Acrylic,
            (Self::MacOSPre26 | Self::MacOS26, BackdropMode::Subtle | BackdropMode::Glass) => {
                WindowMaterial::Vibrancy
            }
            _ => WindowMaterial::None,
        }
    }

    pub fn supports_backdrop(self, mode: BackdropMode) -> bool {
        mode == BackdropMode::Off || self.material_for(mode) != WindowMaterial::None
    }

    pub fn normalize_backdrop(self, mode: BackdropMode) -> BackdropMode {
        match mode {
            BackdropMode::Off => BackdropMode::Off,
            BackdropMode::Subtle if matches!(self, Self::MacOSPre26 | Self::MacOS26) => {
                BackdropMode::Glass
            }
            mode if self.supports_backdrop(mode) => mode,
            _ => BackdropMode::Off,
        }
    }

    pub fn is_macos(self) -> bool {
        matches!(self, Self::MacOSPre26 | Self::MacOS26)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowMaterial {
    #[default]
    None,
    Mica,
    Acrylic,
    Vibrancy,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialContract {
    pub requested: BackdropMode,
    pub effective: BackdropMode,
    pub supported: bool,
    pub active: bool,
    pub material: WindowMaterial,
    pub opacity_control_enabled: bool,
    pub opacity: f32,
    pub glass_text_muted: Color,
    pub shared_tint: Color,
    pub sidebar_fill: Color,
    pub working_pane_fill: Color,
    pub sticky_cover: Color,
    pub sticky_blur: f32,
    pub menu_fill: Color,
    pub menu_blur: f32,
    pub popover_fill: Color,
    pub dialog_fill: Color,
    pub dialog_blur: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrimaryTokens {
    pub fill: Color,
    pub ink: Color,
    pub top: Color,
    pub bottom: Color,
    pub border: Color,
    pub highlight: Color,
    pub rim: Color,
    pub shade: Color,
    pub shadow: Color,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayTokens {
    pub hover: Color,
    pub selected: Color,
    pub line: Color,
    pub line_2: Color,
    pub line_3: Color,
    pub control_edge: Color,
    pub row_read_ink: Color,
    pub row_read_preview: Color,
    pub disabled_ink: Color,
    pub nav_ink: Color,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceTokens {
    pub frame: Color,
    pub chrome: Color,
    pub canvas: Color,
    pub sidebar: Color,
    pub working: Color,
    pub raised: Color,
    pub veil: Color,
    pub veil_hover: Color,
    pub viewport_edge: Color,
    pub viewport_shadow: Color,
    pub backdrop: Color,
    pub menu: Color,
    pub popover: Color,
    pub dialog: Color,
    pub toast: Color,
    pub shadow: Color,
    pub shadow_ring: Color,
    pub dialog_shadow: Color,
    pub edge: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextScaleAdjustment {
    Increase,
    Decrease,
    Reset,
}

pub fn sanitize_text_scale(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(TEXT_SCALE_MIN, TEXT_SCALE_MAX)
    } else {
        1.0
    }
}

pub fn adjust_text_scale(current: f32, adjustment: TextScaleAdjustment) -> f32 {
    let current = sanitize_text_scale(current);
    match adjustment {
        TextScaleAdjustment::Reset => 1.0,
        TextScaleAdjustment::Increase => {
            ((current + TEXT_SCALE_STEP) * 10.0)
                .round()
                .clamp(TEXT_SCALE_MIN * 10.0, TEXT_SCALE_MAX * 10.0)
                / 10.0
        }
        TextScaleAdjustment::Decrease => {
            ((current - TEXT_SCALE_STEP) * 10.0)
                .round()
                .clamp(TEXT_SCALE_MIN * 10.0, TEXT_SCALE_MAX * 10.0)
                / 10.0
        }
    }
}

pub fn mail_list_width(window_width: f32, font_scale: f32) -> f32 {
    let scale = sanitize_text_scale(font_scale);
    let upper = (448.0 * scale).clamp(320.0, 560.0);
    (window_width * 0.31 * scale).clamp(320.0, upper)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerKind {
    Fine,
    Coarse,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResponsiveContract {
    pub narrow_window: bool,
    pub drawer_sidebar: bool,
    pub split_reader: bool,
    pub native_category_picker: bool,
    pub flush_viewport: bool,
    pub compact_row_inset: bool,
    pub touch_target: f32,
    pub row_inset: f32,
    pub drawer_width: f32,
    pub category_picker_height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MailRowLayout {
    FullWidth,
    Card,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MailRowGeometry {
    pub height: f32,
    pub font_size: f32,
    pub sender_size: f32,
    pub subject_size: f32,
    pub preview_size: f32,
    pub meta_size: f32,
    pub line_height: f32,
    pub avatar_size: f32,
    pub avatar_gap: f32,
    pub vertical_padding: f32,
    pub horizontal_inset: f32,
    pub select_gutter: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeConfig {
    pub appearance: AppearanceMode,
    pub preset: ThemePreset,
    pub accent: AccentChoice,
    pub density: Density,
    pub backdrop: BackdropMode,
    pub window_opacity: f32,
    pub font_scale: f32,
    pub custom_themes: Vec<emc2_core::CustomTheme>,
    pub selected_custom_theme: Option<String>,
    pub preview_palette: Option<(emc2_core::ThemeScheme, emc2_core::ThemePalette)>,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            appearance: AppearanceMode::Dark,
            preset: ThemePreset::Graphite,
            accent: AccentChoice::Blue,
            density: Density::Comfortable,
            backdrop: BackdropMode::Glass,
            window_opacity: 0.7,
            font_scale: 1.0,
            custom_themes: Vec::new(),
            selected_custom_theme: None,
            preview_palette: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emc2Theme {
    pub bg: Color,
    pub sidebar_bg: Color,
    pub canvas: Color,
    pub frame: Color,
    pub chrome: Color,
    pub surface: Color,
    pub raised: Color,
    pub hover: Color,
    pub selected: Color,
    pub selected_soft: Color,
    pub selected_card: Color,
    pub line: Color,
    pub line_subtle: Color,
    pub line_2: Color,
    pub line_3: Color,
    pub control_border: Color,
    pub control_edge: Color,
    pub text: Color,
    pub text_body: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub text_faint: Color,
    pub accent: Color,
    pub accent_light: Color,
    pub accent_soft: Color,
    pub accent_ink: Color,
    pub link: Color,
    pub primary_fill: Color,
    pub primary_ink: Color,
    pub row_read_ink: Color,
    pub row_read_preview: Color,
    pub disabled_ink: Color,
    pub nav_ink: Color,
    pub reason_bg: Color,
    pub reason_ink: Color,
    pub veil: Color,
    pub veil_hover: Color,
    pub lights_off: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub success: Color,
    pub success_soft: Color,
    pub warning: Color,
    pub warning_soft: Color,
    pub pin: Color,
    pub skeleton: Color,
    pub skeleton_peak: Color,
    pub code_bg: Color,
    pub code_ink: Color,
    pub scrim: Color,
    pub shadow: Color,
    pub shadow_ring: Color,
    pub dialog_shadow: Color,
    pub edge: Color,
    pub menu_fill: Color,
    pub popover_fill: Color,
    pub dialog_fill: Color,
    pub toast_fill: Color,
    pub viewport_edge: Color,
    pub viewport_shadow: Color,
    pub tab_colors: [Color; 6],
    pub account_dots: [Color; 4],
    pub primary: PrimaryTokens,
    pub overlays: OverlayTokens,
    pub surfaces: SurfaceTokens,
    pub radii: RadiusTokens,
    pub is_dark: bool,
    pub density: Density,
    pub font_scale: f32,
    pub preset: ThemePreset,
    pub accent_choice: AccentChoice,
    pub backdrop: BackdropMode,
    pub window_opacity: f32,
}

impl Emc2Theme {
    pub fn resolve(cfg: &ThemeConfig, system_dark: bool) -> Self {
        let mut is_dark = match cfg.appearance {
            AppearanceMode::System => system_dark,
            AppearanceMode::Dark => true,
            AppearanceMode::Light => false,
        };
        if let Some((scheme, _)) = &cfg.preview_palette {
            is_dark = *scheme == emc2_core::ThemeScheme::Dark;
        }
        let custom = if let Some((_, palette)) = &cfg.preview_palette {
            Some(palette)
        } else {
            cfg.selected_custom_theme.as_ref().and_then(|id| {
                cfg.custom_themes
                    .iter()
                    .find(|theme| &theme.id == id)
                    .map(|theme| {
                        if is_dark {
                            &theme.palettes.dark
                        } else {
                            &theme.palettes.light
                        }
                    })
            })
        };
        let base = base_palette(cfg.preset, is_dark);
        let surface = custom.map_or(hex(base.surface), |palette| hex(&palette.surface));
        let text = custom.map_or(hex(base.text), |palette| hex(&palette.text));
        let text_body = custom.map_or(hex(base.text_body), |palette| hex(&palette.text));
        let text_secondary = custom.map_or(hex(base.text_secondary), |palette| {
            hex(&palette.secondary_text)
        });
        let text_muted = custom.map_or(hex(base.text_muted), |palette| hex(&palette.muted_text));
        let text_faint = if custom.is_some() {
            text_muted
        } else {
            hex(base.text_faint)
        };
        let accent =
            custom.map_or_else(|| cfg.accent.color(is_dark), |palette| hex(&palette.accent));
        let accent_light =
            custom.map_or_else(|| cfg.accent.color(false), |palette| hex(&palette.accent));
        let accent_soft_amount = if is_dark { 0.22 } else { 0.16 };
        let accent_ink_amount = if is_dark { 0.38 } else { 0.70 };
        let accent_soft = mix_oklab(accent, surface, accent_soft_amount);
        let preferred_accent_ink = mix_oklab(accent, text, accent_ink_amount);
        let accent_ink = accessible_ink(preferred_accent_ink, text, accent_soft);
        let veil = custom.map_or(hex(base.veil), |palette| hex(&palette.veil));
        let veil_hover = if custom.is_some() {
            mix_srgb(veil, text, 0.10)
        } else {
            hex(base.veil_hover)
        };
        let code_ink = accessible_ink(preferred_accent_ink, text, veil);
        let overlay = if custom.is_some() {
            text
        } else {
            hex(base.overlay)
        };
        let hover = overlay.alpha(base.hover_alpha);
        let selected = overlay.alpha(base.selected_alpha);
        let line = custom.map_or_else(
            || overlay.alpha(base.line_alpha),
            |palette| hex(&palette.border),
        );
        let line_2 = custom.map_or_else(
            || overlay.alpha(base.line_2_alpha),
            |palette| mix_srgb(hex(&palette.border), text, 0.16),
        );
        let line_3 = custom.map_or_else(
            || overlay.alpha(base.line_3_alpha),
            |palette| mix_srgb(hex(&palette.border), text, 0.28),
        );
        let control_edge = if let Some(palette) = custom {
            let stronger =
                if emc2_core::contrast_ratio(&palette.muted_text, &palette.surface) >= 3.0 {
                    &palette.muted_text
                } else {
                    &palette.text
                };
            hex(
                if emc2_core::contrast_ratio(&palette.border, &palette.surface) >= 3.0 {
                    &palette.border
                } else {
                    stronger
                },
            )
        } else {
            mix_srgb(text_faint, surface, base.control_edge_share)
        };
        let link = custom.map_or_else(
            || {
                if is_dark {
                    mix_srgb(accent, Color::WHITE, 0.72)
                } else {
                    mix_srgb(accent, Color::BLACK, 0.88)
                }
            },
            |palette| hex(&palette.link),
        );
        let row_read_ink = if let Some(exact) = base.row_read_ink {
            hex(exact)
        } else if is_dark {
            mix_srgb(text, surface, 0.72)
        } else {
            text
        };
        let row_read_preview = if is_dark {
            mix_srgb(text, surface, 0.55)
        } else {
            hex(base.text_muted)
        };
        let disabled_ink = mix_srgb(text, surface, if is_dark { 0.35 } else { 0.45 });
        let nav_ink = if is_dark {
            mix_srgb(text, surface, 0.86)
        } else {
            text
        };
        let selected_card = if cfg.preset == ThemePreset::Graphite && is_dark {
            mix_srgb(Color::WHITE, surface, 0.08)
        } else {
            mix_oklab(
                accent,
                surface,
                if is_dark {
                    0.22
                } else if cfg.preset == ThemePreset::Graphite {
                    0.08
                } else {
                    0.11
                },
            )
        };
        let primary_fill = if custom.is_some() {
            accent
        } else {
            cfg.accent.primary_fill(is_dark)
        };
        let primary_ink = if custom.is_none()
            && let Some((_, ink)) = cfg.accent.pinned_primary()
        {
            ink
        } else {
            primary_ink(primary_fill)
        };
        let primary = PrimaryTokens {
            fill: primary_fill,
            ink: primary_ink,
            top: mix_srgb(primary_fill, Color::WHITE, 0.84),
            bottom: mix_srgb(primary_fill, Color::WHITE, 0.90),
            border: mix_srgb(primary_fill, hex("#143b85"), 0.78),
            highlight: Color::WHITE.alpha(0.55),
            rim: Color::WHITE.alpha(0.10),
            shade: hex("#1648aa").alpha(0.30),
            shadow: Color::BLACK.alpha(0.17),
        };
        let reason_ink = custom.map_or(hex(base.reason), |palette| hex(&palette.reason));
        let danger = custom.map_or(hex(base.danger), |palette| hex(&palette.danger));
        let success = hex(base.success);
        let warning = hex(base.warning);
        let status_fill = if is_dark { 0.18 } else { 0.12 };
        let skeleton = if is_dark {
            mix_srgb(veil_hover, text_faint, base.skeleton_veil_share)
        } else {
            veil_hover
        };
        let skeleton_peak = if is_dark {
            mix_srgb(skeleton, text_faint, 0.80)
        } else {
            mix_srgb(veil_hover, text_faint, 0.80)
        };
        let bg = custom.map_or(hex(base.bg), |palette| hex(&palette.canvas));
        let canvas = custom.map_or_else(
            || base.canvas.map_or(surface, hex),
            |palette| hex(&palette.canvas),
        );
        let frame = if is_dark {
            mix_srgb(bg, Color::BLACK, 0.88)
        } else {
            mix_srgb(surface, bg, 0.52)
        };
        let sidebar_bg = if is_dark {
            bg
        } else {
            mix_srgb(surface, bg, 0.44)
        };
        let chrome = mix_srgb(surface, bg, 0.60);
        let scrim = hex(base.backdrop).alpha(if is_dark { 0.60 } else { 0.22 });
        let shadow_color = hex(base.shadow);
        let shadow = shadow_color.alpha(base.shadow_alpha);
        let shadow_ring = if is_dark {
            Color::TRANSPARENT
        } else {
            shadow_color.alpha(0.04)
        };
        let dialog_shadow = shadow_color.alpha(base.dialog_shadow_alpha);
        let edge = if is_dark {
            overlay.alpha(0.05)
        } else {
            Color::WHITE.alpha(0.7)
        };
        let menu_fill = translucent(
            custom.map_or(hex(base.raised), |palette| hex(&palette.raised)),
            0.78,
        );
        let popover_fill = translucent(
            custom.map_or(hex(base.raised), |palette| hex(&palette.raised)),
            0.86,
        );
        let dialog_fill = translucent(surface, 0.82);
        let toast_fill = custom.map_or(hex(base.raised), |palette| hex(&palette.raised));
        let viewport_edge = if is_dark { line } else { line_2 };
        let viewport_shadow = Color::BLACK.alpha(if is_dark { 0.28 } else { 0.06 });
        let tab_colors = if is_dark {
            [
                accent,
                hex("#6cb6ff"),
                hex("#f0a45d"),
                hex("#b79cff"),
                hex("#5fd08f"),
                hex("#f08fb0"),
            ]
        } else {
            [
                accent,
                hex("#1f6fd0"),
                hex("#b8610e"),
                hex("#6d43c9"),
                hex("#1c8a4c"),
                hex("#c2376b"),
            ]
        };
        let account_dots = if is_dark {
            [
                hex("#e05cbe"),
                hex("#a98ce6"),
                hex("#e0a25a"),
                hex("#b9a2ad"),
            ]
        } else {
            [
                hex("#a50685"),
                hex("#6d48b8"),
                hex("#b0661a"),
                hex("#6b5763"),
            ]
        };
        let overlays = OverlayTokens {
            hover,
            selected,
            line,
            line_2,
            line_3,
            control_edge,
            row_read_ink,
            row_read_preview,
            disabled_ink,
            nav_ink,
        };
        let surfaces = SurfaceTokens {
            frame,
            chrome,
            canvas,
            sidebar: sidebar_bg,
            working: canvas,
            raised: custom.map_or(hex(base.raised), |palette| hex(&palette.raised)),
            veil,
            veil_hover,
            viewport_edge,
            viewport_shadow,
            backdrop: scrim,
            menu: menu_fill,
            popover: popover_fill,
            dialog: dialog_fill,
            toast: toast_fill,
            shadow,
            shadow_ring,
            dialog_shadow,
            edge,
        };
        let font_scale = sanitize_text_scale(cfg.font_scale);

        Self {
            bg,
            sidebar_bg,
            canvas,
            frame,
            chrome,
            surface,
            raised: custom.map_or(hex(base.raised), |palette| hex(&palette.raised)),
            hover,
            selected,
            selected_soft: selected_card,
            selected_card,
            line,
            line_subtle: line,
            line_2,
            line_3,
            control_border: control_edge,
            control_edge,
            text,
            text_body,
            text_secondary,
            text_muted,
            text_faint,
            accent,
            accent_light,
            accent_soft,
            accent_ink,
            link,
            primary_fill,
            primary_ink,
            row_read_ink,
            row_read_preview,
            disabled_ink,
            nav_ink,
            reason_bg: mix_oklab(reason_ink, surface, status_fill),
            reason_ink,
            veil,
            veil_hover,
            lights_off: if is_dark {
                hex("#38222f")
            } else if custom.is_none() && cfg.preset == ThemePreset::Graphite {
                hex("#d8d8dc")
            } else {
                hex("#ded2d5")
            },
            danger,
            danger_soft: mix_oklab(danger, surface, status_fill),
            success,
            success_soft: mix_oklab(success, surface, status_fill),
            warning,
            warning_soft: mix_oklab(warning, surface, status_fill),
            pin: if is_dark {
                hex("#f4b400")
            } else {
                hex("#b77900")
            },
            skeleton,
            skeleton_peak,
            code_bg: veil,
            code_ink,
            scrim,
            shadow,
            shadow_ring,
            dialog_shadow,
            edge,
            menu_fill,
            popover_fill,
            dialog_fill,
            toast_fill,
            viewport_edge,
            viewport_shadow,
            tab_colors,
            account_dots,
            primary,
            overlays,
            surfaces,
            radii: RadiusTokens::EMC2,
            is_dark,
            density: cfg.density,
            font_scale,
            preset: cfg.preset,
            accent_choice: cfg.accent,
            backdrop: cfg.backdrop,
            window_opacity: cfg.window_opacity,
        }
    }

    pub fn normalized_window_opacity(&self) -> f32 {
        normalize_opacity(self.window_opacity)
    }

    pub fn material_contract(
        &self,
        host: HostEnvironment,
        reduced_transparency: bool,
    ) -> MaterialContract {
        let requested = self.backdrop;
        let effective = host.normalize_backdrop(requested);
        let material = host.material_for(effective);
        let active = effective != BackdropMode::Off && material != WindowMaterial::None;
        let opacity = self.normalized_window_opacity();
        let shared_tint = if !active || reduced_transparency {
            self.surface
        } else {
            translucent(self.surface, opacity)
        };
        MaterialContract {
            requested,
            effective,
            supported: host.supports_backdrop(requested)
                || (host.is_macos() && requested == BackdropMode::Subtle),
            active,
            material,
            opacity_control_enabled: active,
            opacity,
            glass_text_muted: mix_srgb(self.text_secondary, self.text_faint, 0.75),
            shared_tint,
            sidebar_fill: if active {
                Color::TRANSPARENT
            } else {
                self.sidebar_bg
            },
            working_pane_fill: if active {
                Color::TRANSPARENT
            } else {
                self.canvas
            },
            sticky_cover: if active && !reduced_transparency {
                Color::TRANSPARENT
            } else if active {
                shared_tint
            } else {
                self.canvas
            },
            sticky_blur: if active && !reduced_transparency {
                14.0
            } else {
                0.0
            },
            menu_fill: self.menu_fill,
            menu_blur: 12.0,
            popover_fill: self.popover_fill,
            dialog_fill: self.dialog_fill,
            dialog_blur: 16.0,
        }
    }

    pub fn scaled(&self, points: f32) -> f32 {
        points * self.font_scale
    }

    pub fn scale_text_style(&self, style: TextStyle) -> TextStyle {
        scale_type(style, self.font_scale)
    }

    pub fn text_style(&self, size: f32, weight: f32) -> TextStyle {
        TextStyle::new(self.scaled(size), weight)
    }

    pub fn text_style_with_line_height(
        &self,
        size: f32,
        weight: f32,
        line_height: f32,
    ) -> TextStyle {
        TextStyle::new(self.scaled(size), weight).lh(self.scaled(line_height))
    }

    pub fn reader_body_style(&self) -> TextStyle {
        self.text_style_with_line_height(15.0, 400.0, 24.0)
    }

    pub fn reader_body_style_for_width(&self, window_width: f32) -> TextStyle {
        let line_height = if window_width < NARROW_WINDOW_BREAKPOINT {
            22.5
        } else {
            24.0
        };
        self.text_style_with_line_height(15.0, 400.0, line_height)
    }

    pub fn reader_avatar_size(&self) -> f32 {
        self.scaled(36.0)
    }

    pub fn reader_subject_style(&self) -> TextStyle {
        self.text_style_with_line_height(20.0, 600.0, 26.0)
    }

    pub fn full_width_row_height(&self) -> f32 {
        self.density.scaled_full_width_row_height(self.font_scale)
    }

    pub fn card_row_height(&self) -> f32 {
        self.density.scaled_card_height(self.font_scale)
    }

    pub fn mail_row_geometry(&self, layout: MailRowLayout, narrow: bool) -> MailRowGeometry {
        let card = layout == MailRowLayout::Card;
        let font_size = self.scaled(14.0);
        let avatar = if card {
            if narrow {
                24.0
            } else if self.density == Density::Compact {
                22.0
            } else {
                30.0
            }
        } else {
            24.0
        };
        let avatar_gap = if card {
            if narrow {
                8.0
            } else if self.density == Density::Compact {
                10.0
            } else {
                12.0
            }
        } else {
            12.0
        };
        MailRowGeometry {
            height: if card {
                self.card_row_height()
            } else {
                self.full_width_row_height()
            },
            font_size,
            sender_size: font_size,
            subject_size: font_size,
            preview_size: font_size,
            meta_size: self.scaled(11.0),
            line_height: self.scaled(if card { 18.0 } else { 20.0 }),
            avatar_size: self.scaled(avatar),
            avatar_gap,
            vertical_padding: if card { self.scaled(8.0) } else { 0.0 },
            horizontal_inset: if narrow { 12.0 } else { 16.0 },
            select_gutter: 16.0,
        }
    }

    pub fn split_list_width(&self, window_width: f32) -> f32 {
        mail_list_width(window_width, self.font_scale)
    }

    pub fn responsive(&self, window_width: f32, pointer: PointerKind) -> ResponsiveContract {
        let narrow = window_width < NARROW_WINDOW_BREAKPOINT;
        let touch = narrow || pointer == PointerKind::Coarse;
        ResponsiveContract {
            narrow_window: narrow,
            drawer_sidebar: narrow,
            split_reader: window_width >= SPLIT_READER_BREAKPOINT,
            native_category_picker: window_width < SPLIT_READER_BREAKPOINT,
            flush_viewport: narrow,
            compact_row_inset: narrow,
            touch_target: if touch { COARSE_TARGET_SIZE } else { 32.0 },
            row_inset: if narrow { 12.0 } else { 16.0 },
            drawer_width: if narrow {
                (window_width - 56.0).clamp(0.0, 288.0)
            } else {
                SIDEBAR_WIDTH
            },
            category_picker_height: CATEGORY_RAIL_HEIGHT,
        }
    }

    pub fn avatar_radius(&self, size: f32) -> CornerRadius {
        RadiusTokens::avatar(size)
    }

    pub fn to_kit(&self) -> Kit {
        let mut kit = Kit::from_palette(PaletteSeed {
            bg: self.surface,
            fg: self.text,
            accent: self.accent,
        });
        kit.dark = self.is_dark;
        kit.c.page = self.frame;
        kit.c.bg_base = self.surface;
        kit.c.bg_deep = self.sidebar_bg;
        kit.c.layer_01 = self.surface;
        kit.c.layer_02 = self.raised;
        kit.c.layer_03 = self.veil;
        kit.c.layer_04 = self.veil_hover;
        kit.c.bg_inverse = self.text;
        kit.c.bg_contrast = self.text;
        kit.c.bg_button_neutral = self.raised;
        kit.c.bg_icon_button_contrast = self.primary_fill;
        kit.c.bg_accent = self.accent;
        kit.c.submit_highlight = self.primary.highlight;
        kit.c.submit_hover = Color::WHITE.alpha(0.12);
        kit.c.submit_fg = self.primary_ink;
        kit.c.submit_icon = self.primary_ink;
        kit.c.text_base = self.text;
        kit.c.text_muted = self.text_secondary;
        kit.c.text_faint = self.text_faint;
        kit.c.text_inverse = self.surface;
        kit.c.text_contrast = self.surface;
        kit.c.text_accent = self.accent;
        kit.c.icon_base = self.text;
        kit.c.icon_muted = self.text_secondary;
        kit.c.icon_faint = self.text_faint;
        kit.c.icon_inverse = self.surface;
        kit.c.icon_contrast = self.surface;
        kit.c.icon_accent = self.accent;
        kit.c.border_muted = self.line;
        kit.c.border_base = self.line;
        kit.c.border_strong = self.control_edge;
        kit.c.border_focus = self.accent;
        kit.c.hover = self.hover;
        kit.c.pressed = self.selected;
        kit.c.scrim = self.scrim;
        kit.c.surface_base = self.surface;
        kit.c.surface_weak = self.canvas;
        kit.c.surface_hover = self.hover;
        kit.c.surface_raised = self.raised;
        kit.c.surface_raised_base = self.raised;
        kit.c.surface_raised_hover = self.veil_hover;
        kit.c.surface_float = self.menu_fill;
        kit.c.surface_disabled = self.veil;
        kit.c.border_weak = self.line;
        kit.c.border_hover = self.control_edge;
        kit.c.border_active = self.accent;
        kit.c.border_disabled = self.disabled_ink;
        kit.c.text_strong = self.text;
        kit.c.text_weak = self.text_secondary;
        kit.c.text_invert_strong = self.surface;
        kit.c.icon_weaker = self.text_faint;
        kit.c.std_border = self.control_edge;
        kit.c.std_icon = self.text_secondary;
        kit.c.std_icon_invert = self.primary_ink;
        kit.c.std_icon_strong = self.text;
        kit.c.std_text = self.text;
        kit.c.success = state_colors(self.success, self.success_soft, self.surface);
        kit.c.warning = state_colors(self.warning, self.warning_soft, self.surface);
        kit.c.danger = state_colors(self.danger, self.danger_soft, self.surface);
        kit.c.info = state_colors(self.accent, self.accent_soft, self.surface);
        kit.radius = Radius {
            xs: 4.0,
            sm: RADIUS_CONTROL,
            md: RADIUS_CARD,
            lg: RADIUS_DIALOG,
            xl: 22.0,
        };
        kit.metrics.popup_row = Some(PopupRowMetrics {
            height: 36.0,
            radius: 5.0,
        });

        kit.ty.ui = scale_type(kit.ty.ui, self.font_scale);
        kit.ty.ui_medium = scale_type(kit.ty.ui_medium, self.font_scale);
        kit.ty.ui_compact = scale_type(kit.ty.ui_compact, self.font_scale);
        kit.ty.small = scale_type(kit.ty.small, self.font_scale);
        kit.ty.small_medium = scale_type(kit.ty.small_medium, self.font_scale);
        kit.ty.body = scale_type(kit.ty.body, self.font_scale);
        kit.ty.body_medium = scale_type(kit.ty.body_medium, self.font_scale);
        kit.ty.text_small = scale_type(kit.ty.text_small, self.font_scale);
        kit.ty.text_small_medium = scale_type(kit.ty.text_small_medium, self.font_scale);
        kit.ty.text_xsmall = scale_type(kit.ty.text_xsmall, self.font_scale);
        kit.ty.text_xsmall_medium = scale_type(kit.ty.text_xsmall_medium, self.font_scale);
        kit.ty.mono = scale_type(kit.ty.mono, self.font_scale);

        kit
    }

    pub fn avatar_colors(&self, address: &str) -> (Color, Color) {
        let pairs = avatar_pairs(self.preset, self.is_dark);
        let hash = stable_address_hash(address);
        let index = (hash % pairs.len() as u64) as usize;
        pairs[index]
    }

    pub fn account_dot(&self, index: usize) -> Color {
        self.account_dots[index % self.account_dots.len()]
    }
}

#[derive(Clone, Copy)]
struct BasePalette {
    bg: &'static str,
    surface: &'static str,
    raised: &'static str,
    veil: &'static str,
    veil_hover: &'static str,
    text: &'static str,
    text_body: &'static str,
    text_secondary: &'static str,
    text_muted: &'static str,
    text_faint: &'static str,
    danger: &'static str,
    success: &'static str,
    warning: &'static str,
    reason: &'static str,
    overlay: &'static str,
    hover_alpha: f32,
    selected_alpha: f32,
    line_alpha: f32,
    line_2_alpha: f32,
    line_3_alpha: f32,
    control_edge_share: f32,
    backdrop: &'static str,
    shadow: &'static str,
    shadow_alpha: f32,
    dialog_shadow_alpha: f32,
    row_read_ink: Option<&'static str>,
    canvas: Option<&'static str>,
    skeleton_veil_share: f32,
}

fn mass_palette(dark: bool) -> BasePalette {
    if dark {
        BasePalette {
            bg: "#150510",
            surface: "#1a0914",
            raised: "#26131f",
            veil: "#2c1724",
            veil_hover: "#361d2c",
            text: "#fff3f2",
            text_body: "#f0dfe2",
            text_secondary: "#c4aab5",
            text_muted: "#a68c98",
            text_faint: "#9a8090",
            danger: "#f07c7c",
            success: "#7bd9a7",
            warning: "#f0a45d",
            reason: "#fcaec2",
            overlay: "#fff3f2",
            hover_alpha: 0.04,
            selected_alpha: 0.07,
            line_alpha: 0.08,
            line_2_alpha: 0.12,
            line_3_alpha: 0.18,
            control_edge_share: 0.70,
            backdrop: "#0a0208",
            shadow: "#0a0208",
            shadow_alpha: 0.45,
            dialog_shadow_alpha: 0.50,
            row_read_ink: None,
            canvas: None,
            skeleton_veil_share: 0.75,
        }
    } else {
        BasePalette {
            bg: "#f8e8e8",
            surface: "#fff3f2",
            raised: "#fffaf9",
            veil: "#ecd9db",
            veil_hover: "#e3cdd0",
            text: "#150510",
            text_body: "#2a1823",
            text_secondary: "#5a4350",
            text_muted: "#6e5663",
            text_faint: "#7a6170",
            danger: "#c93434",
            success: "#1c8a4c",
            warning: "#b8610e",
            reason: "#a50685",
            overlay: "#150510",
            hover_alpha: 0.04,
            selected_alpha: 0.06,
            line_alpha: 0.08,
            line_2_alpha: 0.13,
            line_3_alpha: 0.22,
            control_edge_share: 0.80,
            backdrop: "#150510",
            shadow: "#150510",
            shadow_alpha: 0.12,
            dialog_shadow_alpha: 0.18,
            row_read_ink: None,
            canvas: Some("#fdf1f0"),
            skeleton_veil_share: 1.0,
        }
    }
}

fn base_palette(preset: ThemePreset, dark: bool) -> BasePalette {
    let mut base = mass_palette(dark);
    match preset {
        ThemePreset::Mass => {}
        ThemePreset::Graphite => {
            if dark {
                base.bg = "#0c0c0e";
                base.surface = "#161618";
                base.raised = "#222226";
                base.veil = "#2a2a2e";
                base.veil_hover = "#333338";
                base.text = "#f5f5f7";
                base.text_body = "#e6e6e9";
                base.text_secondary = "#a1a1aa";
                base.text_muted = "#9a9aa3";
                base.text_faint = "#8e8e99";
                base.danger = "#f0a0a0";
                base.overlay = "#ffffff";
                base.hover_alpha = 0.06;
                base.selected_alpha = 0.08;
                base.line_alpha = 0.10;
                base.line_2_alpha = 0.14;
                base.line_3_alpha = 0.20;
                base.backdrop = "#000000";
                base.shadow = "#000000";
                base.shadow_alpha = 0.50;
                base.dialog_shadow_alpha = 0.55;
                base.row_read_ink = Some("#c8c8ce");
                base.skeleton_veil_share = 0.80;
            } else {
                base.bg = "#ebebed";
                base.surface = "#ffffff";
                base.raised = "#f4f4f5";
                base.veil = "#ededf0";
                base.veil_hover = "#e4e4e8";
                base.text = "#111113";
                base.text_body = "#26262b";
                base.text_secondary = "#4a4a52";
                base.text_muted = "#5c5c64";
                base.text_faint = "#696972";
                base.danger = "#b42318";
                base.overlay = "#000000";
                base.control_edge_share = 0.85;
                base.backdrop = "#000000";
                base.shadow = "#000000";
                base.canvas = None;
            }
        }
        ThemePreset::Midnight => {
            if dark {
                base.bg = "#050813";
                base.surface = "#0e0f13";
                base.raised = "#1b1d24";
                base.veil = "#1b1e27";
                base.veil_hover = "#232733";
                base.skeleton_veil_share = 0.78;
            } else {
                base.bg = "#e1e7f3";
                base.surface = "#fdfdff";
                base.canvas = None;
                base.control_edge_share = 0.85;
            }
        }
        ThemePreset::Forest => {
            if dark {
                base.bg = "#040906";
                base.surface = "#0e0f0e";
                base.raised = "#1b1e1c";
                base.veil = "#1b201d";
                base.veil_hover = "#232a25";
                base.skeleton_veil_share = 0.78;
            } else {
                base.bg = "#dfeae3";
                base.surface = "#fdfefd";
                base.canvas = None;
                base.control_edge_share = 0.85;
            }
        }
    }
    base
}

fn avatar_pairs(preset: ThemePreset, dark: bool) -> [(Color, Color); 4] {
    if preset == ThemePreset::Graphite {
        if dark {
            [
                (hex("#1d2f4f"), hex("#9cc0ff")),
                (hex("#33264f"), hex("#c9b5ff")),
                (hex("#4a3216"), hex("#f3c184")),
                (hex("#17392f"), hex("#8fdcbd")),
            ]
        } else {
            [
                (hex("#dce8ff"), hex("#1f4fb0")),
                (hex("#e9e0fb"), hex("#5a3a9a")),
                (hex("#fbe6c8"), hex("#8a5212")),
                (hex("#d5f0e4"), hex("#17694a")),
            ]
        }
    } else if dark {
        [
            (
                mix_oklab(hex("#4a1840"), Color::WHITE, 0.92),
                hex("#fcaec2"),
            ),
            (hex("#33244d"), hex("#cbb6f2")),
            (hex("#4d1e33"), hex("#f2a9ba")),
            (hex("#352430"), hex("#d7c2cb")),
        ]
    } else {
        [
            (hex("#fbd3dd"), hex("#8a0570")),
            (hex("#e9dcf7"), hex("#5a3a9a")),
            (hex("#f6e2c9"), hex("#8a5212")),
            (hex("#f1dde3"), hex("#5e4552")),
        ]
    }
}

fn stable_address_hash(address: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in address.trim().to_ascii_lowercase().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

pub(crate) fn hex(value: &str) -> Color {
    rune::color::hex(value).expect("theme colors are valid hex")
}

fn srgb_encode64(channel: f64) -> f64 {
    if channel <= 0.003_130_8 {
        channel * 12.92
    } else {
        1.055 * channel.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb_decode64(channel: f64) -> f64 {
    if channel <= 0.040_45 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb_component(channel: f32) -> f64 {
    let encoded = srgb_encode64(f64::from(channel));
    let quantized = (encoded * 255.0).round() / 255.0;
    if (encoded - quantized).abs() < 0.000_002 {
        quantized
    } else {
        encoded
    }
}

fn srgb_components(color: Color) -> [f64; 4] {
    [
        srgb_component(color.r),
        srgb_component(color.g),
        srgb_component(color.b),
        f64::from(color.a),
    ]
}

fn from_srgb_components(r: f64, g: f64, b: f64, a: f64) -> Color {
    Color {
        r: srgb_decode64(r) as f32,
        g: srgb_decode64(g) as f32,
        b: srgb_decode64(b) as f32,
        a: a.clamp(0.0, 1.0) as f32,
    }
}

pub(crate) fn mix_srgb(first: Color, second: Color, amount: f32) -> Color {
    let first_amount = f64::from(amount);
    let second_amount = 1.0 - first_amount;
    let a = srgb_components(first);
    let b = srgb_components(second);
    let alpha = a[3] * first_amount + b[3] * second_amount;
    if alpha <= f64::EPSILON {
        return Color::TRANSPARENT;
    }
    let channel =
        |index: usize| (a[index] * a[3] * first_amount + b[index] * b[3] * second_amount) / alpha;
    from_srgb_components(channel(0), channel(1), channel(2), alpha)
}

fn translucent(color: Color, opacity: f32) -> Color {
    color.alpha(opacity.clamp(0.0, 1.0))
}

fn mix_oklab(first: Color, second: Color, amount: f32) -> Color {
    let a = first.to_oklab();
    let b = second.to_oklab();
    Color::from_oklab([
        a[0] * amount + b[0] * (1.0 - amount),
        a[1] * amount + b[1] * (1.0 - amount),
        a[2] * amount + b[2] * (1.0 - amount),
        a[3] * amount + b[3] * (1.0 - amount),
    ])
}

fn contrast_ratio(first: Color, second: Color) -> f32 {
    let bright = first.luminance().max(second.luminance());
    let dark = first.luminance().min(second.luminance());
    (bright + 0.05) / (dark + 0.05)
}

fn accessible_ink(preferred: Color, text: Color, fill: Color) -> Color {
    if contrast_ratio(preferred, fill) >= 4.5 {
        preferred
    } else if contrast_ratio(text, fill) >= 4.5 {
        text
    } else if contrast_ratio(Color::WHITE, fill) >= contrast_ratio(Color::BLACK, fill) {
        Color::WHITE
    } else {
        Color::BLACK
    }
}

fn primary_ink(fill: Color) -> Color {
    if 1.05 / (fill.luminance() + 0.05) >= 4.5 {
        Color::WHITE
    } else {
        Color::BLACK
    }
}

fn normalize_opacity(value: f32) -> f32 {
    if !value.is_finite() {
        return 0.7;
    }
    let fraction = if value > 1.0 { value / 100.0 } else { value };
    fraction.clamp(0.0, 1.0)
}

fn state_colors(ink: Color, fill: Color, surface: Color) -> StateColors {
    StateColors {
        bg: fill,
        fg: ink,
        border: mix_oklab(ink, surface, 0.35),
        icon: ink,
    }
}

fn scale_type(mut style: TextStyle, scale: f32) -> TextStyle {
    let scale = sanitize_text_scale(scale);
    style.size *= scale;
    if style.line_height > 0.0 {
        style.line_height *= scale;
    }
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex6(color: Color) -> String {
        color.hex()[..7].to_string()
    }

    fn hex8(color: Color) -> String {
        color.hex()
    }

    fn cfg(appearance: AppearanceMode, preset: ThemePreset, accent: AccentChoice) -> ThemeConfig {
        ThemeConfig {
            appearance,
            preset,
            accent,
            ..ThemeConfig::default()
        }
    }

    #[test]
    fn target_presets_accents_and_default_are_exact() {
        assert_eq!(
            ThemePreset::ALL.map(|preset| preset.stable_id()),
            ["black", "graphite", "midnight", "forest"]
        );
        assert_eq!(ThemePreset::Mass.label(true), "Mass");
        assert_eq!(ThemePreset::Mass.label(false), "Lumen");
        assert_eq!(
            AccentChoice::ALL.map(|accent| accent.stable_id()),
            [
                "energy", "blue", "purple", "pink", "orange", "green", "graphite"
            ]
        );
        let default = ThemeConfig::default();
        assert_eq!(default.appearance, AppearanceMode::Dark);
        assert_eq!(default.preset, ThemePreset::Graphite);
        assert_eq!(default.accent, AccentChoice::Blue);
        assert_eq!(default.backdrop, BackdropMode::Glass);
        assert!((default.window_opacity - 0.7).abs() < f32::EPSILON);
    }

    #[test]
    fn accent_color_table_matches_the_original_appearance_contract() {
        let expected = [
            (AccentChoice::Energy, "#e05cbe", "#a50685"),
            (AccentChoice::Blue, "#7aa2ff", "#1d4ed8"),
            (AccentChoice::Purple, "#a78bfa", "#7c3aed"),
            (AccentChoice::Pink, "#f472b6", "#db2777"),
            (AccentChoice::Orange, "#fb923c", "#ea580c"),
            (AccentChoice::Green, "#4ade80", "#16a34a"),
            (AccentChoice::Graphite, "#a0a0a6", "#636366"),
        ];
        for (accent, dark, light) in expected {
            assert_eq!(hex6(accent.color(true)), dark, "{accent:?} dark");
            assert_eq!(hex6(accent.color(false)), light, "{accent:?} light");
        }
    }

    #[test]
    fn default_dark_graphite_computes_exact_primary_and_overlay_tokens() {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), false);
        assert!(theme.is_dark);
        assert_eq!(hex6(theme.bg), "#0c0c0e");
        assert_eq!(hex6(theme.sidebar_bg), "#0c0c0e");
        assert_eq!(hex6(theme.surface), "#161618");
        assert_eq!(hex6(theme.raised), "#222226");
        assert_eq!(hex6(theme.text), "#f5f5f7");
        assert_eq!(hex6(theme.text_body), "#e6e6e9");
        assert_eq!(hex6(theme.text_secondary), "#a1a1aa");
        assert_eq!(hex6(theme.text_muted), "#9a9aa3");
        assert_eq!(hex6(theme.text_faint), "#8e8e99");
        assert_eq!(hex6(theme.accent), "#7aa2ff");
        assert_eq!(hex6(theme.link), "#9fbcff");
        assert_eq!(hex6(theme.primary_fill), "#286cf2");
        assert_eq!(hex6(theme.primary_ink), "#ffffff");
        assert_eq!(hex6(theme.primary.top), "#4a84f4");
        assert_eq!(hex6(theme.primary.bottom), "#3e7bf3");
        assert_eq!(hex6(theme.primary.border), "#2461da");
        assert_eq!(hex6(theme.accent_soft), "#2a3144");
        assert_eq!(hex6(theme.accent_ink), "#c5d6fc");
        assert_eq!(hex6(theme.selected_card), "#29292a");
        assert_eq!(hex6(theme.control_edge), "#6a6a72");
        assert_eq!(hex6(theme.row_read_ink), "#c8c8ce");
        assert_eq!(hex6(theme.row_read_preview), "#919193");
        assert_eq!(hex6(theme.disabled_ink), "#646466");
        assert_eq!(hex6(theme.lights_off), "#38222f");
        assert_eq!(hex6(theme.nav_ink), "#d6d6d8");
        assert_eq!(hex6(theme.skeleton), "#45454b");
        assert!((theme.hover.a - 0.06).abs() < 0.001);
        assert!((theme.selected.a - 0.08).abs() < 0.001);
        assert!((theme.line.a - 0.10).abs() < 0.001);
        assert!((theme.line_2.a - 0.14).abs() < 0.001);
        assert!((theme.line_3.a - 0.20).abs() < 0.001);
        assert_eq!(hex8(theme.line), "#ffffff1a");
    }

    #[test]
    fn light_graphite_computes_exact_link_control_and_selection_tokens() {
        let theme = Emc2Theme::resolve(
            &cfg(
                AppearanceMode::Light,
                ThemePreset::Graphite,
                AccentChoice::Blue,
            ),
            false,
        );
        assert!(!theme.is_dark);
        assert_eq!(hex6(theme.bg), "#ebebed");
        assert_eq!(hex6(theme.surface), "#ffffff");
        assert_eq!(hex6(theme.raised), "#f4f4f5");
        assert_eq!(hex6(theme.text), "#111113");
        assert_eq!(hex6(theme.accent), "#1d4ed8");
        assert_eq!(hex6(theme.link), "#1a45be");
        assert_eq!(hex6(theme.control_edge), "#808087");
        assert_eq!(hex6(theme.accent_soft), "#d8e4fc");
        assert_eq!(hex6(theme.accent_ink), "#1b3d97");
        assert_eq!(hex6(theme.selected_card), "#ecf2fe");
        assert_eq!(hex6(theme.row_read_ink), "#111113");
        assert_eq!(hex6(theme.row_read_preview), "#5c5c64");
        assert_eq!(hex6(theme.disabled_ink), "#949495");
        assert_eq!(hex6(theme.nav_ink), "#111113");
        assert_eq!(hex6(theme.sidebar_bg), "#f4f4f5");
        assert_eq!(hex6(theme.frame), "#f5f5f6");
        assert_eq!(hex6(theme.lights_off), "#d8d8dc");
    }

    #[test]
    fn energy_pins_primary_fill_and_ink_in_both_modes() {
        let dark = Emc2Theme::resolve(
            &cfg(
                AppearanceMode::Dark,
                ThemePreset::Mass,
                AccentChoice::Energy,
            ),
            false,
        );
        assert_eq!(hex6(dark.accent), "#e05cbe");
        assert_eq!(hex6(dark.link), "#e98ad0");
        assert_eq!(hex6(dark.primary_fill), "#a50685");
        assert_eq!(hex6(dark.primary_ink), "#fff3f2");
        assert_eq!(hex6(dark.primary.top), "#b32e99");
        assert_eq!(hex6(dark.primary.bottom), "#ae1f91");
        assert_eq!(hex6(dark.primary.border), "#851285");
        assert_eq!(hex6(dark.accent_soft), "#3f1934");
        assert_eq!(hex6(dark.accent_ink), "#f7bcdf");

        let light = Emc2Theme::resolve(
            &cfg(
                AppearanceMode::Light,
                ThemePreset::Mass,
                AccentChoice::Energy,
            ),
            false,
        );
        assert_eq!(hex6(light.accent), "#a50685");
        assert_eq!(hex6(light.link), "#910575");
        assert_eq!(hex6(light.primary_fill), "#a50685");
        assert_eq!(hex6(light.primary_ink), "#fff3f2");
        assert_eq!(hex6(light.accent_soft), "#f4d2e1");
        assert_eq!(hex6(light.accent_ink), "#760d5f");
    }

    #[test]
    fn preset_palettes_match_original_theme_inheritance() {
        let cases = [
            (
                ThemePreset::Mass,
                true,
                "#150510",
                "#1a0914",
                "#26131f",
                "#fff3f2",
                "#c4aab5",
            ),
            (
                ThemePreset::Graphite,
                true,
                "#0c0c0e",
                "#161618",
                "#222226",
                "#f5f5f7",
                "#a1a1aa",
            ),
            (
                ThemePreset::Midnight,
                true,
                "#050813",
                "#0e0f13",
                "#1b1d24",
                "#fff3f2",
                "#c4aab5",
            ),
            (
                ThemePreset::Forest,
                true,
                "#040906",
                "#0e0f0e",
                "#1b1e1c",
                "#fff3f2",
                "#c4aab5",
            ),
            (
                ThemePreset::Mass,
                false,
                "#f8e8e8",
                "#fff3f2",
                "#fffaf9",
                "#150510",
                "#5a4350",
            ),
            (
                ThemePreset::Graphite,
                false,
                "#ebebed",
                "#ffffff",
                "#f4f4f5",
                "#111113",
                "#4a4a52",
            ),
            (
                ThemePreset::Midnight,
                false,
                "#e1e7f3",
                "#fdfdff",
                "#fffaf9",
                "#150510",
                "#5a4350",
            ),
            (
                ThemePreset::Forest,
                false,
                "#dfeae3",
                "#fdfefd",
                "#fffaf9",
                "#150510",
                "#5a4350",
            ),
        ];
        for (preset, dark, bg, surface, raised, text, secondary) in cases {
            let appearance = if dark {
                AppearanceMode::Dark
            } else {
                AppearanceMode::Light
            };
            let theme = Emc2Theme::resolve(&cfg(appearance, preset, AccentChoice::Blue), false);
            assert_eq!(hex6(theme.bg), bg, "{preset:?} bg");
            assert_eq!(hex6(theme.surface), surface, "{preset:?} surface");
            assert_eq!(hex6(theme.raised), raised, "{preset:?} raised");
            assert_eq!(hex6(theme.text), text, "{preset:?} text");
            assert_eq!(
                hex6(theme.text_secondary),
                secondary,
                "{preset:?} secondary"
            );
        }
    }

    #[test]
    fn mass_and_midnight_overlay_tokens_use_the_mass_tint() {
        for preset in [
            ThemePreset::Mass,
            ThemePreset::Midnight,
            ThemePreset::Forest,
        ] {
            let theme = Emc2Theme::resolve(
                &cfg(AppearanceMode::Dark, preset, AccentChoice::Blue),
                false,
            );
            assert_eq!(hex8(theme.hover), "#fff3f20a");
            assert_eq!(hex8(theme.selected), "#fff3f212");
            assert_eq!(hex8(theme.line), "#fff3f214");
            assert!((theme.line_2.a - 0.12).abs() < 0.001);
            assert!((theme.line_3.a - 0.18).abs() < 0.001);
        }
    }

    #[test]
    fn material_matrix_matches_platform_contracts() {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), false);
        let subtle = theme.material_contract(HostEnvironment::Windows11, false);
        assert_eq!(subtle.effective, BackdropMode::Glass);
        assert_eq!(subtle.material, WindowMaterial::Acrylic);
        assert!(subtle.active);
        assert!(subtle.opacity_control_enabled);
        assert!((subtle.shared_tint.a - 0.7).abs() < 0.001);
        assert_eq!(hex6(subtle.glass_text_muted), "#9c9ca6");
        assert_eq!(subtle.working_pane_fill, Color::TRANSPARENT);
        assert_eq!(subtle.sidebar_fill, Color::TRANSPARENT);
        assert_eq!(subtle.menu_blur, 12.0);
        assert_eq!(subtle.dialog_blur, 16.0);
        assert_eq!(subtle.sticky_blur, 14.0);

        let subtle_cfg = ThemeConfig {
            backdrop: BackdropMode::Subtle,
            ..ThemeConfig::default()
        };
        let subtle_theme = Emc2Theme::resolve(&subtle_cfg, false);
        assert_eq!(
            subtle_theme
                .material_contract(HostEnvironment::Windows11, false)
                .material,
            WindowMaterial::Mica
        );
        let mac = subtle_theme.material_contract(HostEnvironment::MacOS26, false);
        assert_eq!(mac.effective, BackdropMode::Glass);
        assert_eq!(mac.material, WindowMaterial::Vibrancy);

        let linux = theme.material_contract(HostEnvironment::Linux, false);
        assert_eq!(linux.effective, BackdropMode::Off);
        assert_eq!(linux.material, WindowMaterial::None);
        assert!(!linux.active);
        assert!(!linux.opacity_control_enabled);
        assert_eq!(linux.working_pane_fill, theme.canvas);
        assert_eq!(linux.sidebar_fill, theme.sidebar_bg);
        assert_eq!(linux.sticky_cover, theme.canvas);

        let mass_light = Emc2Theme::resolve(
            &ThemeConfig {
                appearance: AppearanceMode::Light,
                preset: ThemePreset::Mass,
                backdrop: BackdropMode::Off,
                ..ThemeConfig::default()
            },
            false,
        );
        assert_eq!(
            mass_light
                .material_contract(HostEnvironment::Windows11, false)
                .sticky_cover,
            mass_light.canvas
        );

        let reduced = theme.material_contract(HostEnvironment::Windows11, true);
        assert_eq!(reduced.shared_tint, theme.surface);
        assert_eq!(reduced.sticky_cover, theme.surface);
        assert_eq!(reduced.sticky_blur, 0.0);
    }

    #[test]
    fn radius_and_surface_tokens_are_split_by_role() {
        let radii = RadiusTokens::EMC2;
        assert_eq!(radii.control, 8.0);
        assert_eq!(radii.card, 12.0);
        assert_eq!(radii.settings_group, 10.0);
        assert_eq!(radii.dialog, 14.0);
        assert_eq!(radii.menu, 12.0);
        assert_eq!(radii.pane, 12.0);
        assert_eq!(radii.primary, 11.0);
        assert_eq!(radii.viewport_fallback, 8.0);
        assert_eq!(radii.frame_gap, 8.0);
        assert_eq!(radii.mark_small, CornerRadius::mark(3.0, 10.0));
        assert_eq!(radii.mark, CornerRadius::mark(4.0, 14.0));
        assert_eq!(radii.mark_large, CornerRadius::mark(6.0, 22.0));
        assert_eq!(RadiusTokens::avatar(30.0), CornerRadius::mark(5.4, 13.8));
        assert_eq!(HostEnvironment::MacOSPre26.viewport_radius(), 10.0);
        assert_eq!(HostEnvironment::MacOS26.viewport_radius(), 14.0);
        assert_eq!(HostEnvironment::Windows11.viewport_radius(), 8.0);
        assert_eq!(HostEnvironment::WindowsLegacy.viewport_radius(), 0.0);
        assert_eq!(HostEnvironment::Linux.viewport_radius(), 8.0);

        let theme = Emc2Theme::resolve(&ThemeConfig::default(), false);
        assert_eq!(hex8(theme.scrim), "#00000099");
        assert!((theme.menu_fill.a - 0.78).abs() < 0.001);
        assert!((theme.popover_fill.a - 0.86).abs() < 0.001);
        assert!((theme.dialog_fill.a - 0.82).abs() < 0.001);
        assert_eq!(theme.viewport_edge, theme.line);
        assert!((theme.viewport_shadow.a - 0.28).abs() < 0.001);
        assert!((theme.shadow.a - 0.5).abs() < 0.001);
        assert!((theme.dialog_shadow.a - 0.55).abs() < 0.001);
    }

    #[test]
    fn text_scale_contract_clamps_steps_and_scales_type_and_geometry() {
        assert_eq!(sanitize_text_scale(f32::NAN), 1.0);
        assert_eq!(sanitize_text_scale(0.2), 0.8);
        assert_eq!(sanitize_text_scale(2.0), 1.5);
        assert_eq!(adjust_text_scale(1.0, TextScaleAdjustment::Increase), 1.1);
        assert_eq!(adjust_text_scale(1.0, TextScaleAdjustment::Decrease), 0.9);
        assert_eq!(adjust_text_scale(1.5, TextScaleAdjustment::Increase), 1.5);
        assert_eq!(adjust_text_scale(0.8, TextScaleAdjustment::Decrease), 0.8);
        assert_eq!(adjust_text_scale(1.3, TextScaleAdjustment::Reset), 1.0);

        for (scale, body, body_lh, full, compact, card, compact_card) in [
            (1.0, 15.0, 24.0, 40.0, 32.0, 100.0, 48.0),
            (1.2, 18.0, 28.8, 48.0, 38.4, 120.0, 57.6),
            (1.5, 22.5, 36.0, 60.0, 48.0, 150.0, 72.0),
        ] {
            let theme = Emc2Theme::resolve(
                &ThemeConfig {
                    font_scale: scale,
                    ..ThemeConfig::default()
                },
                false,
            );
            let body_style = theme.reader_body_style();
            assert!((body_style.size - body).abs() < 0.001);
            assert!((body_style.line_height - body_lh).abs() < 0.001);
            assert!((theme.full_width_row_height() - full).abs() < 0.001);
            let compact_theme = Emc2Theme::resolve(
                &ThemeConfig {
                    font_scale: scale,
                    density: Density::Compact,
                    ..ThemeConfig::default()
                },
                false,
            );
            assert!((compact_theme.full_width_row_height() - compact).abs() < 0.001);
            assert!((theme.card_row_height() - card).abs() < 0.001);
            assert!((compact_theme.card_row_height() - compact_card).abs() < 0.001);
            let geometry = theme.mail_row_geometry(MailRowLayout::Card, false);
            assert!((geometry.avatar_size - 30.0 * scale).abs() < 0.001);
            assert!((geometry.font_size - 14.0 * scale).abs() < 0.001);
            assert!((geometry.line_height - 18.0 * scale).abs() < 0.001);
            assert!((geometry.vertical_padding - 8.0 * scale).abs() < 0.001);
            let compact_geometry = compact_theme.mail_row_geometry(MailRowLayout::Card, false);
            assert!((compact_geometry.avatar_size - 22.0 * scale).abs() < 0.001);
            let wide_geometry = theme.mail_row_geometry(MailRowLayout::FullWidth, false);
            assert!((wide_geometry.font_size - 14.0 * scale).abs() < 0.001);
            let compact_wide_geometry =
                compact_theme.mail_row_geometry(MailRowLayout::FullWidth, false);
            assert!((compact_wide_geometry.font_size - 14.0 * scale).abs() < 0.001);
            assert!((wide_geometry.avatar_size - 24.0 * scale).abs() < 0.001);
            assert!((theme.reader_avatar_size() - 36.0 * scale).abs() < 0.001);
            assert!(
                (theme.reader_body_style_for_width(759.0).line_height - 22.5 * scale).abs() < 0.001
            );
            assert!((theme.reader_subject_style().size - 20.0 * scale).abs() < 0.001);
            assert!((theme.reader_subject_style().line_height - 26.0 * scale).abs() < 0.001);
        }
    }

    #[test]
    fn mail_list_width_uses_the_original_scaled_clamp() {
        assert!((mail_list_width(1360.0, 1.0) - 421.6).abs() < 0.001);
        assert!((mail_list_width(1360.0, 1.2) - 505.92).abs() < 0.01);
        assert_eq!(mail_list_width(1360.0, 1.5), 560.0);
        assert_eq!(mail_list_width(1000.0, 1.0), 320.0);
        assert_eq!(mail_list_width(1000.0, 0.8), 320.0);
    }

    #[test]
    fn responsive_contract_marks_breakpoints_and_coarse_targets() {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), false);
        let desktop = theme.responsive(1200.0, PointerKind::Fine);
        assert!(desktop.split_reader);
        assert!(!desktop.native_category_picker);
        assert_eq!(desktop.touch_target, 32.0);
        let between = theme.responsive(760.0, PointerKind::Fine);
        assert!(!between.narrow_window);
        assert!(!between.split_reader);
        assert!(between.native_category_picker);
        let narrow = theme.responsive(759.0, PointerKind::Fine);
        assert!(narrow.narrow_window);
        assert!(narrow.drawer_sidebar);
        assert!(narrow.flush_viewport);
        assert_eq!(narrow.touch_target, 44.0);
        assert_eq!(narrow.row_inset, 12.0);
        assert_eq!(narrow.drawer_width, 288.0);
        assert_eq!(narrow.category_picker_height, CATEGORY_RAIL_HEIGHT);
        assert_eq!(
            theme.responsive(300.0, PointerKind::Fine).drawer_width,
            244.0
        );
        let coarse = theme.responsive(1360.0, PointerKind::Coarse);
        assert_eq!(coarse.touch_target, 44.0);
    }

    #[test]
    fn computed_color_snapshots_cover_every_theme_mode_and_accent() {
        const SNAPSHOTS: &str = "Mass|true|Energy|#e05cbe|#e98ad0|#a50685|#fff3f2|#3f1934|#f7bcdf|#3f1934|#745c6b|#bfb1b4|#988a8e|#6a5b62|#dfd2d3
Mass|true|Blue|#7aa2ff|#9fbcff|#286cf2|#ffffff|#302640|#ccd5f9|#302640|#745c6b|#bfb1b4|#988a8e|#6a5b62|#dfd2d3
Mass|true|Purple|#a78bfa|#c0abfb|#a78bfa|#000000|#36223f|#dcccf8|#36223f|#745c6b|#bfb1b4|#988a8e|#6a5b62|#dfd2d3
Mass|true|Pink|#f472b6|#f799ca|#f472b6|#000000|#431d33|#ffc4db|#431d33|#745c6b|#bfb1b4|#988a8e|#6a5b62|#dfd2d3
Mass|true|Orange|#fb923c|#fcb173|#fb923c|#000000|#442321|#ffd0b3|#442321|#745c6b|#bfb1b4|#988a8e|#6a5b62|#dfd2d3
Mass|true|Green|#4ade80|#7de7a4|#4ade80|#000000|#2e322b|#c6edc7|#2e322b|#745c6b|#bfb1b4|#988a8e|#6a5b62|#dfd2d3
Mass|true|Graphite|#a0a0a6|#bbbbbf|#a0a0a6|#000000|#352630|#dad3d5|#352630|#745c6b|#bfb1b4|#988a8e|#6a5b62|#dfd2d3
Mass|false|Energy|#a50685|#910575|#a50685|#fff3f2|#f4d2e1|#760d5f|#f7dce6|#957e8a|#150510|#6e5663|#96888c|#150510
Mass|false|Blue|#1d4ed8|#1a45be|#286cf2|#ffffff|#d9dbf1|#233895|#e5e2f2|#957e8a|#150510|#6e5663|#96888c|#150510
Mass|false|Purple|#7c3aed|#6d33d1|#7c3aed|#ffffff|#e7d9f5|#5a2ba3|#eee1f4|#957e8a|#150510|#6e5663|#96888c|#150510
Mass|false|Pink|#db2777|#c12269|#db2777|#ffffff|#fed6dd|#991e55|#fedfe4|#957e8a|#150510|#6e5663|#96888c|#150510
Mass|false|Orange|#ea580c|#ce4d0b|#ea580c|#000000|#ffdcd2|#a33d1e|#ffe3dc|#957e8a|#150510|#6e5663|#96888c|#150510
Mass|false|Green|#16a34a|#138f41|#16a34a|#000000|#e0e7d7|#2b6f3a|#eaebdf|#957e8a|#150510|#6e5663|#96888c|#150510
Mass|false|Graphite|#636366|#57575a|#636366|#ffffff|#e4dada|#4b444a|#ede2e2|#957e8a|#150510|#6e5663|#96888c|#150510
Graphite|true|Energy|#e05cbe|#e98ad0|#a50685|#fff3f2|#3d2638|#f2bee2|#29292a|#6a6a72|#c8c8ce|#919193|#646466|#d6d6d8
Graphite|true|Blue|#7aa2ff|#9fbcff|#286cf2|#ffffff|#2a3144|#c5d6fc|#29292a|#6a6a72|#c8c8ce|#919193|#646466|#d6d6d8
Graphite|true|Purple|#a78bfa|#c0abfb|#a78bfa|#000000|#322d43|#d6cefb|#29292a|#6a6a72|#c8c8ce|#919193|#646466|#d6d6d8
Graphite|true|Pink|#f472b6|#f799ca|#f472b6|#000000|#412a36|#fac5de|#29292a|#6a6a72|#c8c8ce|#919193|#646466|#d6d6d8
Graphite|true|Orange|#fb923c|#fcb173|#fb923c|#000000|#422f24|#fbd1b6|#29292a|#6a6a72|#c8c8ce|#919193|#646466|#d6d6d8
Graphite|true|Green|#4ade80|#7de7a4|#4ade80|#000000|#263c2e|#bfeecb|#29292a|#6a6a72|#c8c8ce|#919193|#646466|#d6d6d8
Graphite|true|Graphite|#a0a0a6|#bbbbbf|#a0a0a6|#000000|#313133|#d4d4d8|#29292a|#6a6a72|#c8c8ce|#919193|#646466|#d6d6d8
Graphite|false|Energy|#a50685|#910575|#a50685|#fff3f2|#f4dceb|#751960|#faedf5|#808087|#111113|#5c5c64|#949495|#111113
Graphite|false|Blue|#1d4ed8|#1a45be|#286cf2|#ffffff|#d8e4fc|#1b3d97|#ecf2fe|#808087|#111113|#5c5c64|#949495|#111113
Graphite|false|Purple|#7c3aed|#6d33d1|#7c3aed|#ffffff|#e7e2ff|#5832a5|#f3f1ff|#808087|#111113|#5c5c64|#949495|#111113
Graphite|false|Pink|#db2777|#c12269|#db2777|#ffffff|#ffe0e8|#992856|#fff0f3|#808087|#111113|#5c5c64|#949495|#111113
Graphite|false|Orange|#ea580c|#ce4d0b|#ea580c|#000000|#ffe6dd|#a2441d|#fff3ee|#808087|#111113|#5c5c64|#949495|#111113
Graphite|false|Green|#16a34a|#138f41|#16a34a|#000000|#dff1e2|#21733a|#eff8f0|#808087|#111113|#5c5c64|#949495|#111113
Graphite|false|Graphite|#636366|#57575a|#636366|#ffffff|#e4e4e5|#48484b|#f2f2f2|#808087|#111113|#5c5c64|#949495|#111113
Midnight|true|Energy|#e05cbe|#e98ad0|#a50685|#fff3f2|#362033|#f7bcdf|#362033|#705e6a|#bcb3b4|#938c8e|#625f61|#ddd3d3
Midnight|true|Blue|#7aa2ff|#9fbcff|#286cf2|#ffffff|#232b3f|#ccd5f9|#232b3f|#705e6a|#bcb3b4|#938c8e|#625f61|#ddd3d3
Midnight|true|Purple|#a78bfa|#c0abfb|#a78bfa|#000000|#2b273e|#dcccf8|#2b273e|#705e6a|#bcb3b4|#938c8e|#625f61|#ddd3d3
Midnight|true|Pink|#f472b6|#f799ca|#f472b6|#000000|#3a2432|#ffc4db|#3a2432|#705e6a|#bcb3b4|#938c8e|#625f61|#ddd3d3
Midnight|true|Orange|#fb923c|#fcb173|#fb923c|#000000|#3a2920|#ffd0b3|#3a2920|#705e6a|#bcb3b4|#938c8e|#625f61|#ddd3d3
Midnight|true|Green|#4ade80|#7de7a4|#4ade80|#000000|#1e3629|#c6edc7|#1e3629|#705e6a|#bcb3b4|#938c8e|#625f61|#ddd3d3
Midnight|true|Graphite|#a0a0a6|#bbbbbf|#a0a0a6|#000000|#2a2a2f|#dad3d5|#2a2a2f|#705e6a|#bcb3b4|#938c8e|#625f61|#ddd3d3
Midnight|false|Energy|#a50685|#910575|#a50685|#fff3f2|#f3daeb|#760d5f|#f6e5f1|#8e7885|#150510|#6e5663|#958d93|#150510
Midnight|false|Blue|#1d4ed8|#1a45be|#286cf2|#ffffff|#d7e3fc|#233895|#e3ebfd|#8e7885|#150510|#6e5663|#958d93|#150510
Midnight|false|Purple|#7c3aed|#6d33d1|#7c3aed|#ffffff|#e5e1ff|#5a2ba3|#edeaff|#8e7885|#150510|#6e5663|#958d93|#150510
Midnight|false|Pink|#db2777|#c12269|#db2777|#ffffff|#fddfe8|#991e55|#fde8ef|#8e7885|#150510|#6e5663|#958d93|#150510
Midnight|false|Orange|#ea580c|#ce4d0b|#ea580c|#000000|#fee4dd|#a33d1e|#feece7|#8e7885|#150510|#6e5663|#958d93|#150510
Midnight|false|Green|#16a34a|#138f41|#16a34a|#000000|#deefe2|#2b6f3a|#e8f3eb|#8e7885|#150510|#6e5663|#958d93|#150510
Midnight|false|Graphite|#636366|#57575a|#636366|#ffffff|#e3e3e5|#4b444a|#ebebed|#8e7885|#150510|#6e5663|#958d93|#150510
Forest|true|Energy|#e05cbe|#e98ad0|#a50685|#fff3f2|#36202f|#f7bcdf|#36202f|#705e69|#bcb3b2|#938c8b|#625f5e|#ddd3d2
Forest|true|Blue|#7aa2ff|#9fbcff|#286cf2|#ffffff|#232b3b|#ccd5f9|#232b3b|#705e69|#bcb3b2|#938c8b|#625f5e|#ddd3d2
Forest|true|Purple|#a78bfa|#c0abfb|#a78bfa|#000000|#2a273a|#dcccf8|#2a273a|#705e69|#bcb3b2|#938c8b|#625f5e|#ddd3d2
Forest|true|Pink|#f472b6|#f799ca|#f472b6|#000000|#39242d|#ffc4db|#39242d|#705e69|#bcb3b2|#938c8b|#625f5e|#ddd3d2
Forest|true|Orange|#fb923c|#fcb173|#fb923c|#000000|#3a291b|#ffd0b3|#3a291b|#705e69|#bcb3b2|#938c8b|#625f5e|#ddd3d2
Forest|true|Green|#4ade80|#7de7a4|#4ade80|#000000|#1f3525|#c6edc7|#1f3525|#705e69|#bcb3b2|#938c8b|#625f5e|#ddd3d2
Forest|true|Graphite|#a0a0a6|#bbbbbf|#a0a0a6|#000000|#2a2a2b|#dad3d5|#2a2a2b|#705e69|#bcb3b2|#938c8b|#625f5e|#ddd3d2
Forest|false|Energy|#a50685|#910575|#a50685|#fff3f2|#f3dbea|#760d5f|#f6e6f0|#8e7985|#150510|#6e5663|#958e92|#150510
Forest|false|Blue|#1d4ed8|#1a45be|#286cf2|#ffffff|#d7e3fa|#233895|#e3ecfb|#8e7985|#150510|#6e5663|#958e92|#150510
Forest|false|Purple|#7c3aed|#6d33d1|#7c3aed|#ffffff|#e5e2fe|#5a2ba3|#edebfe|#8e7985|#150510|#6e5663|#958e92|#150510
Forest|false|Pink|#db2777|#c12269|#db2777|#ffffff|#fddfe6|#991e55|#fde9ed|#8e7985|#150510|#6e5663|#958e92|#150510
Forest|false|Orange|#ea580c|#ce4d0b|#ea580c|#000000|#fee5db|#a33d1e|#feede6|#8e7985|#150510|#6e5663|#958e92|#150510
Forest|false|Green|#16a34a|#138f41|#16a34a|#000000|#def0e0|#2b6f3a|#e7f4e9|#8e7985|#150510|#6e5663|#958e92|#150510
Forest|false|Graphite|#636366|#57575a|#636366|#ffffff|#e3e4e3|#4b444a|#ebeceb|#8e7985|#150510|#6e5663|#958e92|#150510";

        for line in SNAPSHOTS.lines() {
            let parts: Vec<&str> = line.split('|').collect();
            let preset = match parts[0] {
                "Mass" => ThemePreset::Mass,
                "Graphite" => ThemePreset::Graphite,
                "Midnight" => ThemePreset::Midnight,
                "Forest" => ThemePreset::Forest,
                other => panic!("unknown preset {other}"),
            };
            let dark = parts[1] == "true";
            let accent = match parts[2] {
                "Energy" => AccentChoice::Energy,
                "Blue" => AccentChoice::Blue,
                "Purple" => AccentChoice::Purple,
                "Pink" => AccentChoice::Pink,
                "Orange" => AccentChoice::Orange,
                "Green" => AccentChoice::Green,
                "Graphite" => AccentChoice::Graphite,
                other => panic!("unknown accent {other}"),
            };
            let theme = Emc2Theme::resolve(
                &cfg(
                    if dark {
                        AppearanceMode::Dark
                    } else {
                        AppearanceMode::Light
                    },
                    preset,
                    accent,
                ),
                false,
            );
            let actual = [
                hex6(theme.accent),
                hex6(theme.link),
                hex6(theme.primary_fill),
                hex6(theme.primary_ink),
                hex6(theme.accent_soft),
                hex6(theme.accent_ink),
                hex6(theme.selected_card),
                hex6(theme.control_edge),
                hex6(theme.row_read_ink),
                hex6(theme.row_read_preview),
                hex6(theme.disabled_ink),
                hex6(theme.nav_ink),
            ];
            for (actual, expected) in actual.iter().zip(&parts[3..]) {
                assert_eq!(actual.as_str(), *expected, "{line}");
            }
        }
    }

    #[test]
    fn every_preset_and_accent_resolves_with_readable_text() {
        for preset in ThemePreset::ALL {
            for accent in AccentChoice::ALL {
                for appearance in [AppearanceMode::Dark, AppearanceMode::Light] {
                    let theme = Emc2Theme::resolve(&cfg(appearance, preset, accent), false);
                    assert_eq!(theme.is_dark, appearance == AppearanceMode::Dark);
                    assert_eq!(theme.tab_colors.len(), 6);
                    assert_eq!(theme.account_dots.len(), 4);
                    assert!(contrast_ratio(theme.text, theme.surface) >= 7.0);
                    assert!(contrast_ratio(theme.accent_ink, theme.accent_soft) >= 4.5);
                    assert!(contrast_ratio(theme.code_ink, theme.veil) >= 4.5);
                }
            }
        }
    }

    #[test]
    fn selected_custom_theme_and_preview_drive_palette() {
        let dark = emc2_core::generate_palette("#101014", "#ff5500", emc2_core::ThemeScheme::Dark);
        let light =
            emc2_core::generate_palette("#f8f8ff", "#0066cc", emc2_core::ThemeScheme::Light);
        let custom = emc2_core::CustomTheme {
            id: format!("custom:{}", uuid::Uuid::new_v4()),
            name: "Custom".into(),
            palettes: emc2_core::ThemePalettes {
                dark: dark.clone(),
                light: light.clone(),
            },
        };
        let mut cfg = ThemeConfig {
            custom_themes: vec![custom.clone()],
            selected_custom_theme: Some(custom.id.clone()),
            ..ThemeConfig::default()
        };
        let resolved = Emc2Theme::resolve(&cfg, true);
        assert_eq!(resolved.bg, hex(&dark.canvas));
        assert_eq!(resolved.accent, hex(&dark.accent));
        assert_eq!(resolved.link, hex(&dark.link));
        cfg.preview_palette = Some((emc2_core::ThemeScheme::Light, light.clone()));
        let preview = Emc2Theme::resolve(&cfg, true);
        assert!(!preview.is_dark);
        assert_eq!(preview.bg, hex(&light.canvas));
        assert_eq!(preview.accent, hex(&light.accent));
    }

    #[test]
    fn system_and_forced_appearance_resolve() {
        let system = ThemeConfig {
            appearance: AppearanceMode::System,
            ..ThemeConfig::default()
        };
        assert!(Emc2Theme::resolve(&system, true).is_dark);
        assert!(!Emc2Theme::resolve(&system, false).is_dark);
        assert!(
            Emc2Theme::resolve(
                &ThemeConfig {
                    appearance: AppearanceMode::Dark,
                    ..system.clone()
                },
                false
            )
            .is_dark
        );
        assert!(
            !Emc2Theme::resolve(
                &ThemeConfig {
                    appearance: AppearanceMode::Light,
                    ..system.clone()
                },
                true
            )
            .is_dark
        );
    }

    #[test]
    fn avatar_colors_are_deterministic_and_brand_derived() {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), true);
        let first = theme.avatar_colors("Person@example.com");
        assert_eq!(first, theme.avatar_colors("person@example.com"));
        assert_eq!(first, theme.avatar_colors(" person@example.com "));
        let mass = Emc2Theme::resolve(
            &cfg(AppearanceMode::Dark, ThemePreset::Mass, AccentChoice::Blue),
            true,
        );
        assert_ne!(first, mass.avatar_colors("person@example.com"));
    }

    #[test]
    fn account_dots_repeat_in_sidebar_order() {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), true);
        for index in 0..4 {
            assert_eq!(theme.account_dot(index), theme.account_dots[index]);
            assert_eq!(theme.account_dot(index + 4), theme.account_dots[index]);
        }
    }

    #[test]
    fn kit_uses_emc2_tokens_density_type_and_motion() {
        let cfg = ThemeConfig {
            density: Density::Compact,
            font_scale: 1.25,
            ..ThemeConfig::default()
        };
        let theme = Emc2Theme::resolve(&cfg, true);
        assert!((theme.full_width_row_height() - 40.0).abs() < 0.001);
        assert!((theme.card_row_height() - 60.0).abs() < 0.001);
        let kit = theme.to_kit();
        assert_eq!(kit.c.page, theme.frame);
        assert_eq!(kit.c.bg_base, theme.surface);
        assert_eq!(kit.c.bg_deep, theme.sidebar_bg);
        assert_eq!(kit.c.text_base, theme.text);
        assert_eq!(kit.c.text_accent, theme.accent);
        assert_eq!(kit.c.border_focus, theme.accent);
        assert_eq!(kit.c.std_border, theme.control_edge);
        assert_eq!(kit.c.bg_icon_button_contrast, theme.primary_fill);
        assert_eq!(kit.c.submit_fg, theme.primary_ink);
        assert_eq!(kit.c.text_contrast, theme.surface);
        assert_eq!(kit.c.icon_contrast, theme.surface);
        assert_eq!(kit.c.scrim, theme.scrim);
        assert_eq!(kit.radius.sm, RADIUS_CONTROL);
        assert_eq!(kit.radius.md, RADIUS_CARD);
        assert_eq!(kit.radius.lg, RADIUS_DIALOG);
        assert!((kit.ty.ui.size - 13.0 * 1.25).abs() < 0.001);
        assert!(kit.motion.control.duration > 0.01);
    }

    #[test]
    fn light_non_graphite_uses_the_shared_inactive_window_control_token() {
        let theme = Emc2Theme::resolve(
            &cfg(
                AppearanceMode::Light,
                ThemePreset::Forest,
                AccentChoice::Blue,
            ),
            false,
        );
        assert_eq!(hex6(theme.lights_off), "#ded2d5");
    }

    #[test]
    fn layout_constants_match_design_system() {
        assert_eq!(SIDEBAR_WIDTH, 216.0);
        assert_eq!(TOOLBAR_HEIGHT, 52.0);
        assert_eq!(FOOTER_HEIGHT, 42.0);
        assert_eq!(CATEGORY_RAIL_HEIGHT, 44.0);
        assert_eq!(READER_MEASURE, 620.0);
        assert_eq!(RADIUS_CONTROL, 8.0);
        assert_eq!(RADIUS_PANE, 12.0);
        assert_eq!(RADIUS_PRIMARY, 11.0);
    }
}
