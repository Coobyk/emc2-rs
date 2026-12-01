use rune::{Color, TextStyle};
use rune_kit::{Kit, PaletteSeed, Radius, StateColors};

pub const SIDEBAR_WIDTH: f32 = 216.0;
pub const TOOLBAR_HEIGHT: f32 = 52.0;
pub const FOOTER_HEIGHT: f32 = 42.0;
pub const CATEGORY_RAIL_HEIGHT: f32 = 44.0;
pub const READER_MEASURE: f32 = 620.0;
pub const RADIUS_CONTROL: f32 = 8.0;
pub const RADIUS_PANE: f32 = 10.0;
pub const RADIUS_PRIMARY: f32 = 11.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppearanceMode {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemePreset {
    #[default]
    Default,
    Graphite,
    Warm,
    Ocean,
    Forest,
    Rose,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AccentChoice {
    #[default]
    Blue,
    Violet,
    Rose,
    Amber,
    Emerald,
    Teal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BackdropMode {
    #[default]
    Off,
    Subtle,
    Glass,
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
            Self::Comfortable => 54.0,
            Self::Compact => 48.0,
        }
    }
}

impl AccentChoice {
    pub fn color(self, dark: bool) -> Color {
        hex(match (self, dark) {
            (Self::Blue, true) => "#7aa2ff",
            (Self::Blue, false) => "#2563eb",
            (Self::Violet, true) => "#a78bfa",
            (Self::Violet, false) => "#7c3aed",
            (Self::Rose, true) => "#fb7185",
            (Self::Rose, false) => "#e11d48",
            (Self::Amber, true) => "#f0b45f",
            (Self::Amber, false) => "#b45309",
            (Self::Emerald, true) => "#4ed39b",
            (Self::Emerald, false) => "#047857",
            (Self::Teal, true) => "#4ac9c0",
            (Self::Teal, false) => "#0f766e",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeConfig {
    pub appearance: AppearanceMode,
    pub preset: ThemePreset,
    pub accent: AccentChoice,
    pub density: Density,
    pub backdrop: BackdropMode,
    pub window_opacity: f32,
    pub reduced_motion: bool,
    pub font_scale: f32,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            appearance: AppearanceMode::System,
            preset: ThemePreset::Default,
            accent: AccentChoice::Blue,
            density: Density::Comfortable,
            backdrop: BackdropMode::Off,
            window_opacity: 0.7,
            reduced_motion: false,
            font_scale: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emc2Theme {
    pub bg: Color,
    pub sidebar_bg: Color,
    pub surface: Color,
    pub raised: Color,
    pub hover: Color,
    pub selected: Color,
    pub selected_soft: Color,
    pub line: Color,
    pub line_subtle: Color,
    pub control_border: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub text_faint: Color,
    pub accent: Color,
    pub accent_soft: Color,
    pub accent_ink: Color,
    pub link: Color,
    pub reason_bg: Color,
    pub reason_ink: Color,
    pub veil: Color,
    pub veil_hover: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub success: Color,
    pub success_soft: Color,
    pub warning: Color,
    pub warning_soft: Color,
    pub skeleton: Color,
    pub skeleton_peak: Color,
    pub code_bg: Color,
    pub code_ink: Color,
    pub tab_colors: [Color; 6],
    pub account_dots: [Color; 4],
    pub is_dark: bool,
    pub density: Density,
    pub font_scale: f32,
    pub reduced_motion: bool,
    pub preset: ThemePreset,
    pub accent_choice: AccentChoice,
    pub backdrop: BackdropMode,
    pub window_opacity: f32,
}

impl Emc2Theme {
    pub fn resolve(cfg: &ThemeConfig, system_dark: bool) -> Self {
        let is_dark = match cfg.appearance {
            AppearanceMode::System => system_dark,
            AppearanceMode::Dark => true,
            AppearanceMode::Light => false,
        };
        let base = base_palette(cfg.preset, is_dark);
        let surface = hex(base.surface);
        let text = hex(base.text);
        let accent = cfg.accent.color(is_dark);
        let accent_soft = mix_oklab(accent, surface, if is_dark { 0.22 } else { 0.16 });
        let accent_ink = accessible_accent_ink(accent, surface, text, is_dark);
        let selected_soft = if cfg.preset == ThemePreset::Graphite && is_dark {
            Color::WHITE.alpha(0.08)
        } else if cfg.preset == ThemePreset::Graphite {
            mix_oklab(accent, surface, 0.08)
        } else {
            accent_soft
        };
        let overlay = if is_dark { Color::WHITE } else { Color::BLACK };
        let reason_ink = hex(base.reason);
        let danger = hex(base.danger);
        let success = hex(base.success);
        let warning = hex(base.warning);
        let status_fill = if is_dark { 0.18 } else { 0.12 };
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

        Self {
            bg: hex(base.bg),
            sidebar_bg: hex(base.sidebar_bg),
            surface,
            raised: hex(base.raised),
            hover: overlay.alpha(if is_dark { 0.06 } else { 0.045 }),
            selected: overlay.alpha(if is_dark { 0.08 } else { 0.06 }),
            selected_soft,
            line: overlay.alpha(if is_dark { 0.10 } else { 0.08 }),
            line_subtle: overlay.alpha(if is_dark { 0.06 } else { 0.05 }),
            control_border: overlay.alpha(if is_dark { 0.14 } else { 0.16 }),
            text,
            text_secondary: hex(base.text_secondary),
            text_muted: hex(base.text_muted),
            text_faint: hex(base.text_faint),
            accent,
            accent_soft,
            accent_ink,
            link: accent,
            reason_bg: mix_oklab(reason_ink, surface, status_fill),
            reason_ink,
            veil: hex(base.veil),
            veil_hover: hex(base.veil_hover),
            danger,
            danger_soft: mix_oklab(danger, surface, status_fill),
            success,
            success_soft: mix_oklab(success, surface, status_fill),
            warning,
            warning_soft: mix_oklab(warning, surface, status_fill),
            skeleton: hex(base.skeleton),
            skeleton_peak: hex(base.skeleton_peak),
            code_bg: hex(base.veil),
            code_ink: accent_ink,
            tab_colors,
            account_dots,
            is_dark,
            density: cfg.density,
            font_scale: cfg.font_scale,
            reduced_motion: cfg.reduced_motion,
            preset: cfg.preset,
            accent_choice: cfg.accent,
            backdrop: cfg.backdrop,
            window_opacity: cfg.window_opacity,
        }
    }

    pub fn to_kit(&self) -> Kit {
        let mut kit = Kit::from_palette(PaletteSeed {
            bg: self.surface,
            fg: self.text,
            accent: self.accent,
        });
        let accent_contrast = contrast_text_on(self.accent);
        kit.dark = self.is_dark;
        kit.c.page = self.bg;
        kit.c.bg_base = self.surface;
        kit.c.bg_deep = self.sidebar_bg;
        kit.c.layer_01 = self.surface;
        kit.c.layer_02 = self.raised;
        kit.c.layer_03 = self.veil;
        kit.c.layer_04 = self.veil_hover;
        kit.c.bg_inverse = self.text;
        kit.c.bg_contrast = self.text;
        kit.c.bg_button_neutral = self.raised;
        kit.c.bg_icon_button_contrast = self.text;
        kit.c.bg_accent = self.accent;
        kit.c.submit_fg = accent_contrast;
        kit.c.submit_icon = accent_contrast;
        kit.c.text_base = self.text;
        kit.c.text_muted = self.text_secondary;
        kit.c.text_faint = self.text_faint;
        kit.c.text_inverse = self.surface;
        kit.c.text_contrast = accent_contrast;
        kit.c.text_accent = self.accent;
        kit.c.icon_base = self.text;
        kit.c.icon_muted = self.text_secondary;
        kit.c.icon_faint = self.text_faint;
        kit.c.icon_inverse = self.surface;
        kit.c.icon_contrast = accent_contrast;
        kit.c.icon_accent = self.accent;
        kit.c.border_muted = self.line_subtle;
        kit.c.border_base = self.line;
        kit.c.border_strong = self.control_border;
        kit.c.border_focus = self.accent;
        kit.c.hover = self.hover;
        kit.c.pressed = self.selected;
        kit.c.surface_base = self.surface;
        kit.c.surface_weak = self.bg;
        kit.c.surface_hover = self.hover;
        kit.c.surface_raised = self.raised;
        kit.c.surface_raised_base = self.raised;
        kit.c.surface_raised_hover = self.veil_hover;
        kit.c.surface_float = self.raised;
        kit.c.surface_disabled = self.veil;
        kit.c.border_weak = self.line_subtle;
        kit.c.border_hover = self.control_border;
        kit.c.border_active = self.accent;
        kit.c.border_disabled = self.line;
        kit.c.text_strong = self.text;
        kit.c.text_weak = self.text_secondary;
        kit.c.text_invert_strong = self.surface;
        kit.c.icon_weaker = self.text_faint;
        kit.c.std_border = self.control_border;
        kit.c.std_icon = self.text_secondary;
        kit.c.std_icon_invert = accent_contrast;
        kit.c.std_icon_strong = self.text;
        kit.c.std_text = self.text;
        kit.c.success = state_colors(self.success, self.success_soft, self.surface);
        kit.c.warning = state_colors(self.warning, self.warning_soft, self.surface);
        kit.c.danger = state_colors(self.danger, self.danger_soft, self.surface);
        kit.c.info = state_colors(self.accent, self.accent_soft, self.surface);
        kit.radius = Radius {
            xs: 4.0,
            sm: RADIUS_CONTROL,
            md: RADIUS_PANE,
            lg: 14.0,
            xl: 22.0,
        };

        let scale = if self.font_scale.is_finite() && self.font_scale > 0.0 {
            self.font_scale
        } else {
            1.0
        };
        kit.ty.ui = scale_type(kit.ty.ui, scale);
        kit.ty.ui_medium = scale_type(kit.ty.ui_medium, scale);
        kit.ty.ui_compact = scale_type(kit.ty.ui_compact, scale);
        kit.ty.small = scale_type(kit.ty.small, scale);
        kit.ty.small_medium = scale_type(kit.ty.small_medium, scale);
        kit.ty.body = scale_type(kit.ty.body, scale);
        kit.ty.body_medium = scale_type(kit.ty.body_medium, scale);
        kit.ty.text_small = scale_type(kit.ty.text_small, scale);
        kit.ty.text_small_medium = scale_type(kit.ty.text_small_medium, scale);
        kit.ty.text_xsmall = scale_type(kit.ty.text_xsmall, scale);
        kit.ty.text_xsmall_medium = scale_type(kit.ty.text_xsmall_medium, scale);
        kit.ty.mono = scale_type(kit.ty.mono, scale);

        if self.reduced_motion {
            let instant = rune::Spring::new(0.01, 0.0);
            kit.motion.control = instant;
            kit.motion.overlay = instant;
            kit.motion.disclosure = instant;
            kit.motion.hover = Some((rune::Anim::INSTANT, rune::Anim::INSTANT));
            kit.motion.press = Some((rune::Anim::INSTANT, rune::Anim::INSTANT));
        }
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
    sidebar_bg: &'static str,
    surface: &'static str,
    raised: &'static str,
    veil: &'static str,
    veil_hover: &'static str,
    text: &'static str,
    text_secondary: &'static str,
    text_muted: &'static str,
    text_faint: &'static str,
    danger: &'static str,
    success: &'static str,
    warning: &'static str,
    reason: &'static str,
    skeleton: &'static str,
    skeleton_peak: &'static str,
}

fn base_palette(preset: ThemePreset, dark: bool) -> BasePalette {
    if dark {
        match preset {
            ThemePreset::Default | ThemePreset::Graphite => BasePalette {
                bg: "#0c0c0e",
                sidebar_bg: "#09090b",
                surface: "#161618",
                raised: "#222226",
                veil: "#2a2a2e",
                veil_hover: "#333338",
                text: "#f5f5f7",
                text_secondary: "#a1a1aa",
                text_muted: "#9a9aa3",
                text_faint: "#8e8e99",
                danger: "#f0a0a0",
                success: "#7bd9a7",
                warning: "#f0c46c",
                reason: "#fcaec2",
                skeleton: "#3b3b41",
                skeleton_peak: "#4a4a51",
            },
            ThemePreset::Warm => BasePalette {
                bg: "#14100d",
                sidebar_bg: "#0e0b09",
                surface: "#1c1815",
                raised: "#26211d",
                veil: "#2e2823",
                veil_hover: "#383129",
                text: "#f7f2ec",
                text_secondary: "#aaa29a",
                text_muted: "#9b938b",
                text_faint: "#8b837b",
                danger: "#f0a0a0",
                success: "#7bd9a7",
                warning: "#f0c46c",
                reason: "#fcaec2",
                skeleton: "#403830",
                skeleton_peak: "#4f463d",
            },
            ThemePreset::Ocean => BasePalette {
                bg: "#081017",
                sidebar_bg: "#050b11",
                surface: "#101a22",
                raised: "#192630",
                veil: "#21303b",
                veil_hover: "#2a3a46",
                text: "#f2f7fa",
                text_secondary: "#9fb0bc",
                text_muted: "#8fa1ad",
                text_faint: "#7f929e",
                danger: "#f0a0a0",
                success: "#7bd9a7",
                warning: "#f0c46c",
                reason: "#fcaec2",
                skeleton: "#32434f",
                skeleton_peak: "#405360",
            },
            ThemePreset::Forest => BasePalette {
                bg: "#040906",
                sidebar_bg: "#020604",
                surface: "#0e0f0e",
                raised: "#1b1e1c",
                veil: "#1b201d",
                veil_hover: "#232a25",
                text: "#f2f7f3",
                text_secondary: "#a0aaa3",
                text_muted: "#929c95",
                text_faint: "#828c85",
                danger: "#f0a0a0",
                success: "#7bd9a7",
                warning: "#f0c46c",
                reason: "#fcaec2",
                skeleton: "#303a33",
                skeleton_peak: "#3d4941",
            },
            ThemePreset::Rose => BasePalette {
                bg: "#150510",
                sidebar_bg: "#0d020a",
                surface: "#1a0914",
                raised: "#26131f",
                veil: "#2c1724",
                veil_hover: "#361d2c",
                text: "#fff3f2",
                text_secondary: "#c4aab5",
                text_muted: "#a68c98",
                text_faint: "#9a8090",
                danger: "#f07c7c",
                success: "#7bd9a7",
                warning: "#f0a45d",
                reason: "#fcaec2",
                skeleton: "#432637",
                skeleton_peak: "#543146",
            },
        }
    } else {
        match preset {
            ThemePreset::Default => BasePalette {
                bg: "#f4f5f7",
                sidebar_bg: "#f4f5f7",
                surface: "#ffffff",
                raised: "#f0f1f4",
                veil: "#e9ebef",
                veil_hover: "#dee1e7",
                text: "#141418",
                text_secondary: "#52525b",
                text_muted: "#6b6b76",
                text_faint: "#7d7d88",
                danger: "#b42318",
                success: "#1c8a4c",
                warning: "#b8610e",
                reason: "#a50685",
                skeleton: "#dee1e7",
                skeleton_peak: "#cfd3da",
            },
            ThemePreset::Graphite => BasePalette {
                bg: "#ebebed",
                sidebar_bg: "#ebebed",
                surface: "#ffffff",
                raised: "#f4f4f5",
                veil: "#ededf0",
                veil_hover: "#e4e4e8",
                text: "#111113",
                text_secondary: "#4a4a52",
                text_muted: "#5c5c64",
                text_faint: "#696972",
                danger: "#b42318",
                success: "#1c8a4c",
                warning: "#b8610e",
                reason: "#a50685",
                skeleton: "#e4e4e8",
                skeleton_peak: "#d7d7dc",
            },
            ThemePreset::Warm => BasePalette {
                bg: "#f2ede7",
                sidebar_bg: "#f2ede7",
                surface: "#fffcfa",
                raised: "#f0e9e2",
                veil: "#e8dfd6",
                veil_hover: "#ddd3c8",
                text: "#1f1914",
                text_secondary: "#5c534b",
                text_muted: "#6e655c",
                text_faint: "#7f766d",
                danger: "#b42318",
                success: "#1c8a4c",
                warning: "#b8610e",
                reason: "#a50685",
                skeleton: "#ddd3c8",
                skeleton_peak: "#cfc4b8",
            },
            ThemePreset::Ocean => BasePalette {
                bg: "#e7eff5",
                sidebar_bg: "#e7eff5",
                surface: "#fbfdff",
                raised: "#edf4f9",
                veil: "#dfe9f0",
                veil_hover: "#d2dfe8",
                text: "#111a22",
                text_secondary: "#475967",
                text_muted: "#5c6c7a",
                text_faint: "#70808e",
                danger: "#b42318",
                success: "#1c8a4c",
                warning: "#b8610e",
                reason: "#a50685",
                skeleton: "#d2dfe8",
                skeleton_peak: "#c2d0db",
            },
            ThemePreset::Forest => BasePalette {
                bg: "#dfeae3",
                sidebar_bg: "#dfeae3",
                surface: "#fdfefd",
                raised: "#edf4ef",
                veil: "#e0ebe4",
                veil_hover: "#d2e0d7",
                text: "#111a15",
                text_secondary: "#4b5a50",
                text_muted: "#5e6e63",
                text_faint: "#718175",
                danger: "#b42318",
                success: "#1c8a4c",
                warning: "#b8610e",
                reason: "#a50685",
                skeleton: "#d2e0d7",
                skeleton_peak: "#c2d2c7",
            },
            ThemePreset::Rose => BasePalette {
                bg: "#f8e8e8",
                sidebar_bg: "#f8e8e8",
                surface: "#fff3f2",
                raised: "#fffaf9",
                veil: "#ecd9db",
                veil_hover: "#e3cdd0",
                text: "#150510",
                text_secondary: "#5a4350",
                text_muted: "#6e5663",
                text_faint: "#7a6170",
                danger: "#c93434",
                success: "#1c8a4c",
                warning: "#b8610e",
                reason: "#a50685",
                skeleton: "#e3cdd0",
                skeleton_peak: "#d6bdc2",
            },
        }
    }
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
            (hex("#511c46"), hex("#fcaec2")),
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

fn hex(value: &str) -> Color {
    rune::color::hex(value).expect("theme colors are valid hex")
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

fn accessible_accent_ink(accent: Color, surface: Color, text: Color, dark: bool) -> Color {
    let preferred = mix_oklab(accent, text, if dark { 0.38 } else { 0.70 });
    let fill = mix_oklab(accent, surface, if dark { 0.22 } else { 0.16 });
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

fn contrast_text_on(fill: Color) -> Color {
    if contrast_ratio(Color::BLACK, fill) >= contrast_ratio(Color::WHITE, fill) {
        Color::BLACK
    } else {
        Color::WHITE
    }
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

    #[test]
    fn dark_default_matches_graphite_design_tokens() {
        let theme = Emc2Theme::resolve(&ThemeConfig::default(), true);
        assert!(theme.is_dark);
        assert_eq!(hex6(theme.bg), "#0c0c0e");
        assert_eq!(hex6(theme.sidebar_bg), "#09090b");
        assert_eq!(hex6(theme.surface), "#161618");
        assert_eq!(hex6(theme.raised), "#222226");
        assert_eq!(hex6(theme.text), "#f5f5f7");
        assert_eq!(hex6(theme.text_secondary), "#a1a1aa");
        assert_eq!(hex6(theme.text_muted), "#9a9aa3");
        assert_eq!(hex6(theme.text_faint), "#8e8e99");
        assert_eq!(hex6(theme.accent), "#7aa2ff");
        assert_eq!(hex6(theme.reason_ink), "#fcaec2");
        assert_eq!(hex6(theme.veil), "#2a2a2e");
        assert_eq!(hex6(theme.veil_hover), "#333338");
        assert!((theme.hover.a - 0.06).abs() < 0.001);
        assert!((theme.selected.a - 0.08).abs() < 0.001);
        assert!((theme.line.a - 0.10).abs() < 0.001);
        assert!((theme.line_subtle.a - 0.06).abs() < 0.001);
        assert!((theme.control_border.a - 0.14).abs() < 0.001);
    }

    #[test]
    fn light_default_matches_calm_neutral_tokens() {
        let cfg = ThemeConfig {
            appearance: AppearanceMode::Light,
            ..ThemeConfig::default()
        };
        let theme = Emc2Theme::resolve(&cfg, true);
        assert!(!theme.is_dark);
        assert_eq!(hex6(theme.bg), "#f4f5f7");
        assert_eq!(hex6(theme.sidebar_bg), "#f4f5f7");
        assert_eq!(hex6(theme.surface), "#ffffff");
        assert_eq!(hex6(theme.raised), "#f0f1f4");
        assert_eq!(hex6(theme.text), "#141418");
        assert_eq!(hex6(theme.text_secondary), "#52525b");
        assert_eq!(hex6(theme.text_muted), "#6b6b76");
        assert_eq!(hex6(theme.accent), "#2563eb");
    }

    #[test]
    fn every_preset_resolves_in_both_appearances() {
        let presets = [
            ThemePreset::Default,
            ThemePreset::Graphite,
            ThemePreset::Warm,
            ThemePreset::Ocean,
            ThemePreset::Forest,
            ThemePreset::Rose,
        ];
        for preset in presets {
            for appearance in [AppearanceMode::Dark, AppearanceMode::Light] {
                let cfg = ThemeConfig {
                    preset,
                    appearance,
                    ..ThemeConfig::default()
                };
                let theme = Emc2Theme::resolve(&cfg, false);
                assert_eq!(theme.is_dark, appearance == AppearanceMode::Dark);
                assert_eq!(theme.tab_colors.len(), 6);
                assert_eq!(theme.account_dots.len(), 4);
                assert!(contrast_ratio(theme.text, theme.surface) >= 7.0);
                assert!(contrast_ratio(theme.accent_ink, theme.accent_soft) >= 4.5);
            }
        }
    }

    #[test]
    fn system_and_forced_appearance_resolve() {
        let system = ThemeConfig::default();
        assert!(Emc2Theme::resolve(&system, true).is_dark);
        assert!(!Emc2Theme::resolve(&system, false).is_dark);
        assert!(
            Emc2Theme::resolve(
                &ThemeConfig {
                    appearance: AppearanceMode::Dark,
                    ..system
                },
                false
            )
            .is_dark
        );
        assert!(
            !Emc2Theme::resolve(
                &ThemeConfig {
                    appearance: AppearanceMode::Light,
                    ..system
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
        let graphite = Emc2Theme::resolve(
            &ThemeConfig {
                preset: ThemePreset::Graphite,
                ..ThemeConfig::default()
            },
            true,
        );
        assert_ne!(first, graphite.avatar_colors("person@example.com"));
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
            reduced_motion: true,
            ..ThemeConfig::default()
        };
        let theme = Emc2Theme::resolve(&cfg, true);
        assert_eq!(theme.density.full_width_row_height(), 32.0);
        assert_eq!(theme.density.card_height(), 48.0);
        let kit = theme.to_kit();
        assert_eq!(kit.c.page, theme.bg);
        assert_eq!(kit.c.bg_base, theme.surface);
        assert_eq!(kit.c.bg_deep, theme.sidebar_bg);
        assert_eq!(kit.c.text_base, theme.text);
        assert_eq!(kit.c.text_accent, theme.accent);
        assert_eq!(kit.c.border_focus, theme.accent);
        assert_eq!(kit.c.std_border, theme.control_border);
        assert_eq!(kit.radius.sm, RADIUS_CONTROL);
        assert_eq!(kit.radius.md, RADIUS_PANE);
        assert!((kit.ty.ui.size - 13.0 * 1.25).abs() < 0.001);
        assert!(kit.motion.control.duration <= 0.01);
    }

    #[test]
    fn layout_constants_match_design_system() {
        assert_eq!(SIDEBAR_WIDTH, 216.0);
        assert_eq!(TOOLBAR_HEIGHT, 52.0);
        assert_eq!(FOOTER_HEIGHT, 42.0);
        assert_eq!(CATEGORY_RAIL_HEIGHT, 44.0);
        assert_eq!(READER_MEASURE, 620.0);
        assert_eq!(RADIUS_CONTROL, 8.0);
        assert_eq!(RADIUS_PANE, 10.0);
        assert_eq!(RADIUS_PRIMARY, 11.0);
    }
}
