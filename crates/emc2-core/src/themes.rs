use serde::{Deserialize, Serialize};

pub const MAX_CUSTOM_THEMES: usize = 32;
pub const MAX_THEME_FILE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeScheme {
    Dark,
    Light,
}

impl ThemeScheme {
    pub fn stable_id(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemePalette {
    pub canvas: String,
    pub surface: String,
    pub raised: String,
    pub text: String,
    pub secondary_text: String,
    pub muted_text: String,
    pub accent: String,
    pub link: String,
    pub border: String,
    pub danger: String,
    pub reason: String,
    pub veil: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemePalettes {
    pub dark: ThemePalette,
    pub light: ThemePalette,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomTheme {
    pub id: String,
    pub name: String,
    pub palettes: ThemePalettes,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    format: String,
    version: u32,
    name: String,
    palettes: ThemePalettes,
}

#[derive(Debug, Serialize)]
struct ThemeFileOut<'a> {
    format: &'static str,
    version: u32,
    name: &'a str,
    palettes: &'a ThemePalettes,
}

pub fn normalize_theme_color(value: &str) -> Result<String, &'static str> {
    let Some(hex) = value.strip_prefix('#') else {
        return Err("Use #RGB or #RRGGBB hex colors.");
    };
    if !hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err("Use #RGB or #RRGGBB hex colors.");
    }
    match hex.len() {
        3 => Ok(format!(
            "#{}{}{}{}{}{}",
            &hex[..1],
            &hex[..1],
            &hex[1..2],
            &hex[1..2],
            &hex[2..3],
            &hex[2..3]
        )
        .to_lowercase()),
        6 => Ok(format!("#{hex}").to_lowercase()),
        _ => Err("Use #RGB or #RRGGBB hex colors."),
    }
}

fn validate_palette(palette: &mut ThemePalette) -> Result<(), &'static str> {
    for value in [
        &mut palette.canvas,
        &mut palette.surface,
        &mut palette.raised,
        &mut palette.text,
        &mut palette.secondary_text,
        &mut palette.muted_text,
        &mut palette.accent,
        &mut palette.link,
        &mut palette.border,
        &mut palette.danger,
        &mut palette.reason,
        &mut palette.veil,
    ] {
        *value = normalize_theme_color(value)?;
    }
    Ok(())
}

pub fn validate_theme_name(name: &str) -> Result<String, &'static str> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 48 {
        return Err("Enter a theme name of 1 to 48 characters.");
    }
    Ok(trimmed.to_string())
}

pub fn validate_custom_theme(theme: &mut CustomTheme) -> Result<(), &'static str> {
    theme.name = validate_theme_name(&theme.name)?;
    if !theme.id.starts_with("custom:") || theme.id[7..].parse::<uuid::Uuid>().is_err() {
        return Err("Custom theme ids must be custom UUIDs.");
    }
    validate_palette(&mut theme.palettes.dark)?;
    validate_palette(&mut theme.palettes.light)
}

pub fn validate_theme_library(themes: &[CustomTheme]) -> Result<(), &'static str> {
    if themes.len() > MAX_CUSTOM_THEMES {
        return Err("Keep at most 32 custom themes.");
    }
    let mut ids = std::collections::HashSet::new();
    for theme in themes {
        if !ids.insert(theme.id.as_str()) {
            return Err("Custom theme ids must be unique.");
        }
        let mut copy = theme.clone();
        validate_custom_theme(&mut copy)?;
    }
    Ok(())
}

fn channel(color: &str, offset: usize) -> u8 {
    u8::from_str_radix(&color[offset..offset + 2], 16).unwrap_or(0)
}

fn mix(first: &str, second: &str, amount: f32) -> String {
    let channel = |offset: usize| {
        (channel(first, offset) as f32 * (1.0 - amount) + channel(second, offset) as f32 * amount)
            .round() as u8
    };
    format!("#{:02x}{:02x}{:02x}", channel(1), channel(3), channel(5))
}

fn luminance(color: &str) -> f32 {
    fn linear(value: u8) -> f32 {
        let value = value as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    linear(channel(color, 1)) * 0.2126
        + linear(channel(color, 3)) * 0.7152
        + linear(channel(color, 5)) * 0.0722
}

pub fn contrast_ratio(first: &str, second: &str) -> f32 {
    let a = luminance(first);
    let b = luminance(second);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn generate_palette(canvas: &str, accent: &str, scheme: ThemeScheme) -> ThemePalette {
    let background = normalize_theme_color(canvas).unwrap_or_else(|_| "#000000".into());
    let highlight = normalize_theme_color(accent).unwrap_or_else(|_| "#286cf2".into());
    let light_scheme = scheme == ThemeScheme::Light;
    let surface = mix(
        &background,
        "#ffffff",
        if light_scheme { 0.75 } else { 0.045 },
    );
    let surface_luminance = luminance(&surface);
    let light = (surface_luminance + 0.05) / (luminance("#1d1d1f") + 0.05)
        > 1.05 / (surface_luminance + 0.05);
    let text = if light { "#1d1d1f" } else { "#ffffff" };
    ThemePalette {
        canvas: background,
        accent: highlight.clone(),
        surface: surface.clone(),
        raised: mix(&surface, text, if light { 0.025 } else { 0.06 }),
        text: text.into(),
        secondary_text: mix(&surface, text, if light { 0.8 } else { 0.65 }),
        muted_text: mix(&surface, text, if light { 0.65 } else { 0.55 }),
        link: mix(&highlight, text, if light { 0.12 } else { 0.28 }),
        border: mix(&surface, text, if light { 0.16 } else { 0.12 }),
        danger: if light { "#c93434" } else { "#f07c7c" }.into(),
        reason: if light { "#a50685" } else { "#fcaec2" }.into(),
        veil: mix(&surface, text, if light { 0.2 } else { 0.1 }),
    }
}

pub fn parse_theme_file(text: &str) -> Result<(String, ThemePalettes), String> {
    if text.len() > MAX_THEME_FILE_BYTES {
        return Err("Theme files must be 64 KB or smaller.".into());
    }
    let file: ThemeFile =
        serde_json::from_str(text).map_err(|_| "Choose a valid JSON theme file.".to_string())?;
    if file.format != "emc2-theme" || file.version != 1 {
        return Err("Use an Emc² version 1 theme with a name, light and dark palettes, and hex colors (#RGB or #RRGGBB).".into());
    }
    let name = validate_theme_name(&file.name).map_err(|error| error.to_string())?;
    let mut theme = CustomTheme {
        id: format!("custom:{}", uuid::Uuid::nil()),
        name: name.clone(),
        palettes: file.palettes,
    };
    validate_palette(&mut theme.palettes.dark).map_err(str::to_string)?;
    validate_palette(&mut theme.palettes.light).map_err(str::to_string)?;
    Ok((name, theme.palettes))
}

pub fn serialize_theme_file(theme: &CustomTheme) -> Result<String, &'static str> {
    let mut copy = theme.clone();
    validate_custom_theme(&mut copy)?;
    serde_json::to_string_pretty(&ThemeFileOut {
        format: "emc2-theme",
        version: 1,
        name: &copy.name,
        palettes: &copy.palettes,
    })
    .map(|mut text| {
        text.push('\n');
        text
    })
    .map_err(|_| "The theme could not be exported.")
}

pub fn unique_theme_name(name: &str, themes: &[CustomTheme]) -> String {
    let names: std::collections::HashSet<String> = themes
        .iter()
        .map(|theme| theme.name.to_lowercase())
        .collect();
    let base: String = name.chars().take(48).collect();
    let mut candidate = base.clone();
    let mut copy = 2;
    while names.contains(&candidate.to_lowercase()) {
        let suffix = format!(" ({copy})");
        let prefix: String = name.chars().take(48 - suffix.chars().count()).collect();
        candidate = format!("{prefix}{suffix}");
        copy += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_normalize_and_generation_matches_reference_cases() {
        assert_eq!(normalize_theme_color("#aBc").unwrap(), "#aabbcc");
        assert_eq!(normalize_theme_color("#A1B2C3").unwrap(), "#a1b2c3");
        assert!(normalize_theme_color("red").is_err());
        let palette = generate_palette("#101014", "#286cf2", ThemeScheme::Dark);
        assert_eq!(palette.canvas, "#101014");
        assert_eq!(palette.accent, "#286cf2");
        assert_eq!(palette.text, "#ffffff");
        assert!(contrast_ratio(&palette.text, &palette.surface) >= 4.5);
    }

    #[test]
    fn theme_names_get_unique_suffixes() {
        let theme = CustomTheme {
            id: format!("custom:{}", uuid::Uuid::new_v4()),
            name: "My theme".into(),
            palettes: ThemePalettes {
                dark: generate_palette("#101014", "#286cf2", ThemeScheme::Dark),
                light: generate_palette("#ffffff", "#286cf2", ThemeScheme::Light),
            },
        };
        assert_eq!(unique_theme_name("My theme", &[theme]), "My theme (2)");
    }

    #[test]
    fn theme_file_round_trip_and_validation() {
        let palettes = ThemePalettes {
            dark: generate_palette("#101014", "#286cf2", ThemeScheme::Dark),
            light: generate_palette("#ffffff", "#286cf2", ThemeScheme::Light),
        };
        let theme = CustomTheme {
            id: format!("custom:{}", uuid::Uuid::new_v4()),
            name: "Example".into(),
            palettes,
        };
        let text = serialize_theme_file(&theme).unwrap();
        let (name, imported) = parse_theme_file(&text).unwrap();
        assert_eq!(name, "Example");
        assert_eq!(imported, theme.palettes);
        assert!(parse_theme_file("{}").is_err());
    }
}
