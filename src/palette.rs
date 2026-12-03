//! Coordinated light & dark theme generation, colour locks, conflict
//! diagnostics, and minimal-change contrast fixing.
//!
//! Runs locally with deterministic OKLCH colour math (no AI service, no
//! randomness). Given the same inputs, [`GENERATOR_VERSION`], variation, and
//! locks, [`generate`] always produces identical results.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use fellowship_theme::{Colours, Mode, ModePalette, Rgb, Theme, ThemeOrigin, slugify_id, validate_id};

use crate::StudioError;
use crate::oklch::{Oklch, hue_distance};

/// Version of the palette generator algorithm, for repeatability tracking.
pub const GENERATOR_VERSION: u32 = 1;

/// Minimum WCAG AA contrast ratio enforced by `fellowship-theme::Theme::problems`.
pub const MIN_CONTRAST: f64 = 4.5;

/// Style variation offered alongside an extracted or manually entered palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Variation {
    /// Quiet, low-chroma tinted neutrals with a calm accent.
    Subtle,
    /// Atmospheric Fellowship balance: distinctly tinted surfaces and clear accent.
    #[default]
    Balanced,
    /// Richer tinted surfaces and a more vivid accent while preserving readability.
    Colorful,
}

impl Variation {
    pub const ALL: [Variation; 3] = [Variation::Subtle, Variation::Balanced, Variation::Colorful];

    pub fn label(self) -> &'static str {
        match self {
            Variation::Subtle => "Subtle",
            Variation::Balanced => "Balanced",
            Variation::Colorful => "Colorful",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Variation::Subtle => "Softly tinted surfaces and a calmer accent",
            Variation::Balanced => "Coordinated surfaces and a clear, readable accent",
            Variation::Colorful => "Richer tinted surfaces and a more vivid accent",
        }
    }
}

/// The four primary editable colour roles per mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BaseRole {
    Window,
    Panel,
    Text,
    Accent,
}

impl BaseRole {
    pub const ALL: [BaseRole; 4] = [
        BaseRole::Window,
        BaseRole::Panel,
        BaseRole::Text,
        BaseRole::Accent,
    ];

    pub fn key(self) -> &'static str {
        match self {
            BaseRole::Window => "window",
            BaseRole::Panel => "panel",
            BaseRole::Text => "text",
            BaseRole::Accent => "accent",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BaseRole::Window => "Window",
            BaseRole::Panel => "Panel",
            BaseRole::Text => "Text",
            BaseRole::Accent => "Accent",
        }
    }
}

/// Any editable colour role in a mode: one of the four main roles or a
/// Fine-tune pin override.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ColorSlot {
    Base(BaseRole),
    Pin(String),
}

impl ColorSlot {
    pub fn key(&self) -> &str {
        match self {
            ColorSlot::Base(role) => role.key(),
            ColorSlot::Pin(name) => name.as_str(),
        }
    }
}

impl fmt::Display for ColorSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

/// Locked colours for one mode that must be preserved verbatim during regeneration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModeLocks {
    pub window: Option<Rgb>,
    pub panel: Option<Rgb>,
    pub text: Option<Rgb>,
    pub accent: Option<Rgb>,
    pub pinned: BTreeMap<String, Rgb>,
}

impl ModeLocks {
    pub fn base(&self, role: BaseRole) -> Option<Rgb> {
        match role {
            BaseRole::Window => self.window,
            BaseRole::Panel => self.panel,
            BaseRole::Text => self.text,
            BaseRole::Accent => self.accent,
        }
    }

    pub fn set_base(&mut self, role: BaseRole, rgb: Option<Rgb>) {
        match role {
            BaseRole::Window => self.window = rgb,
            BaseRole::Panel => self.panel = rgb,
            BaseRole::Text => self.text = rgb,
            BaseRole::Accent => self.accent = rgb,
        }
    }

    pub fn is_base_locked(&self, role: BaseRole) -> bool {
        self.base(role).is_some()
    }

    pub fn is_pin_locked(&self, slot: &str) -> bool {
        self.pinned.contains_key(slot)
    }
}

/// Locked colours across both modes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaletteLocks {
    pub dark: ModeLocks,
    pub light: ModeLocks,
}

impl PaletteLocks {
    pub fn mode(&self, mode: Mode) -> &ModeLocks {
        match mode {
            Mode::Dark => &self.dark,
            Mode::Light => &self.light,
        }
    }

    pub fn mode_mut(&mut self, mode: Mode) -> &mut ModeLocks {
        match mode {
            Mode::Dark => &mut self.dark,
            Mode::Light => &mut self.light,
        }
    }

    pub fn lock_base(&mut self, mode: Mode, role: BaseRole, rgb: Rgb) {
        self.mode_mut(mode).set_base(role, Some(rgb));
    }

    pub fn unlock_base(&mut self, mode: Mode, role: BaseRole) {
        self.mode_mut(mode).set_base(role, None);
    }

    pub fn lock_pin(&mut self, mode: Mode, slot: impl Into<String>, rgb: Rgb) {
        let slot = slot.into();
        let target_mode = if Colours::is_dark_only(&slot) {
            Mode::Dark
        } else {
            mode
        };
        self.mode_mut(target_mode).pinned.insert(slot, rgb);
    }

    pub fn unlock_pin(&mut self, mode: Mode, slot: &str) {
        let target_mode = if Colours::is_dark_only(slot) {
            Mode::Dark
        } else {
            mode
        };
        self.mode_mut(target_mode).pinned.remove(slot);
    }
}

/// Input to coordinated light/dark theme generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationRequest {
    pub id: String,
    pub name: String,
    pub author: Option<String>,
    /// Extracted image swatches or manually entered palette colours.
    pub source_colors: Vec<Rgb>,
    /// User-chosen main accent (defaults to the strongest candidate in `source_colors`).
    pub preferred_accent: Option<Rgb>,
    pub variation: Variation,
    pub locks: PaletteLocks,
    pub dark_wallpaper: Option<String>,
    pub light_wallpaper: Option<String>,
}

impl GenerationRequest {
    /// Build a request from source colours with sensible defaults.
    pub fn from_colors(name: impl Into<String>, source_colors: Vec<Rgb>) -> Self {
        let name = name.into();
        let id = slugify_id(&name);
        Self {
            id,
            name,
            author: None,
            source_colors,
            preferred_accent: None,
            variation: Variation::Balanced,
            locks: PaletteLocks::default(),
            dark_wallpaper: None,
            light_wallpaper: None,
        }
    }
}

/// One locked colour that is blocking a readability requirement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedRole {
    pub mode: Mode,
    pub slot: ColorSlot,
    pub rgb: Rgb,
}

/// Explanation of a readability failure caused by conflicting colour locks.
#[derive(Debug, Clone, PartialEq)]
pub struct LockConflict {
    pub mode: Mode,
    pub check: String,
    pub ratio: f64,
    pub required: f64,
    pub blocking_locks: Vec<LockedRole>,
    pub explanation: String,
}

/// Structured contrast warning matching `fellowship_theme::Theme::problems()`.
#[derive(Debug, Clone, PartialEq)]
pub struct ContrastWarning {
    pub mode: Mode,
    pub check: &'static str,
    pub fg_slot: &'static str,
    pub bg_slot: &'static str,
    pub fg: Rgb,
    pub bg: Rgb,
    pub ratio: f64,
    pub required: f64,
}

/// Result of generating or contrast-fixing a theme.
#[derive(Debug, Clone, PartialEq)]
pub struct GenerationOutput {
    pub generator_version: u32,
    pub theme: Theme,
    /// Non-empty only when user-locked colours prevent satisfying every
    /// readability check in `Theme::problems()`.
    pub conflicts: Vec<LockConflict>,
}

/// Parse a manual palette string containing one or more `#RRGGBB` (or `RRGGBB`)
/// hex colours separated by whitespace, commas, or semicolons.
pub fn parse_manual_palette(input: &str) -> Result<Vec<Rgb>, StudioError> {
    let mut colors = Vec::new();
    for raw in input.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let with_hash = if token.starts_with('#') {
            token.to_string()
        } else {
            format!("#{token}")
        };
        let rgb = Rgb::parse(&with_hash).ok_or_else(|| {
            StudioError(format!("{token:?} is not a valid #RRGGBB hex colour"))
        })?;
        colors.push(rgb);
    }
    if colors.is_empty() {
        return Err(StudioError(
            "enter at least one #RRGGBB colour to generate a palette".into(),
        ));
    }
    Ok(colors)
}

/// Run the exact same 10 WCAG AA 4.5:1 checks per mode as [`Theme::problems`],
/// returning structured details for Studio's editor UI and conflict diagnostics.
pub fn check_contrast(theme: &Theme) -> Vec<ContrastWarning> {
    let mut warnings = Vec::new();
    for mode in [Mode::Light, Mode::Dark] {
        let c = theme.colours(mode);
        for (check, fg_slot, bg_slot, fg, bg) in contrast_pairs(c) {
            let ratio = fg.contrast(bg);
            if ratio < MIN_CONTRAST {
                warnings.push(ContrastWarning {
                    mode,
                    check,
                    fg_slot,
                    bg_slot,
                    fg,
                    bg,
                    ratio,
                    required: MIN_CONTRAST,
                });
            }
        }
    }
    warnings
}

fn contrast_pairs(c: Colours) -> [(&'static str, &'static str, &'static str, Rgb, Rgb); 10] {
    [
        ("text on panel", "text", "surface", c.text, c.surface),
        ("text on window", "text", "bg", c.text, c.bg),
        ("muted on panel", "muted", "surface", c.muted, c.surface),
        ("muted on window", "muted", "bg", c.muted, c.bg),
        ("accent text on accent", "accent-text", "accent", c.accent_text, c.accent),
        ("taskbar text", "bar-text", "bar", c.bar_text, c.bar),
        ("taskbar muted", "bar-muted", "bar", c.bar_muted, c.bar),
        ("good on panel", "good", "surface", c.good, c.surface),
        ("warning on panel", "warning", "surface", c.warning, c.surface),
        ("bad on panel", "bad", "surface", c.bad, c.surface),
    ]
}

/// Generate a coordinated light and dark Fellowship [`Theme`] from extracted or
/// manually entered source colours, respecting all locks and validating both
/// modes against [`Theme::problems`].
pub fn generate(req: &GenerationRequest) -> Result<GenerationOutput, StudioError> {
    let id = if validate_id(&req.id).is_ok() {
        req.id.clone()
    } else {
        slugify_id(&req.name)
    };
    let name = {
        let t = req.name.trim();
        if t.is_empty() {
            "Custom Theme".to_string()
        } else {
            t.to_string()
        }
    };

    if req.source_colors.is_empty() && req.preferred_accent.is_none() {
        return Err(StudioError(
            "at least one source colour or preferred accent is required".into(),
        ));
    }

    let (accent_lch, surface_lch, is_monochrome) = analyze_source(&req.source_colors, req.preferred_accent);

    let mut dark = build_initial_mode(
        Mode::Dark,
        accent_lch,
        surface_lch,
        is_monochrome,
        req.variation,
        &req.locks.dark,
        req.dark_wallpaper.clone(),
    );
    let mut light = build_initial_mode(
        Mode::Light,
        accent_lch,
        surface_lch,
        is_monochrome,
        req.variation,
        &req.locks.light,
        req.light_wallpaper.clone(),
    );

    // Solve readability constraints while preserving every locked colour.
    solve_mode_readability(Mode::Dark, &mut dark, &req.locks.dark, surface_lch.h, is_monochrome);
    solve_mode_readability(Mode::Light, &mut light, &req.locks.light, surface_lch.h, is_monochrome);

    let theme = Theme::new(
        id,
        name,
        req.author.clone(),
        dark,
        light,
        PathBuf::new(),
        ThemeOrigin::User,
    )
    .map_err(|e| StudioError(e.0))?;

    let conflicts = diagnose_conflicts(&theme, &req.locks);
    Ok(GenerationOutput {
        generator_version: GENERATOR_VERSION,
        theme,
        conflicts,
    })
}

/// Minimally adjust unlocked colours in an existing (typically manually edited)
/// theme so both modes pass [`Theme::problems`], preserving every locked role.
/// Any failure blocked by locked colours is returned in [`GenerationOutput::conflicts`].
pub fn fix_contrast(theme: &Theme, locks: &PaletteLocks) -> Result<GenerationOutput, StudioError> {
    let mut dark = theme.dark().clone();
    let mut light = theme.light().clone();

    // Ensure locked colours are applied verbatim first.
    apply_locks_to_palette(&mut dark, &locks.dark, Mode::Dark);
    apply_locks_to_palette(&mut light, &locks.light, Mode::Light);

    let dark_lch = Oklch::from_rgb(dark.window);
    let light_lch = Oklch::from_rgb(light.window);
    let dark_mono = dark_lch.c < 0.015 && Oklch::from_rgb(dark.accent).c < 0.025;
    let light_mono = light_lch.c < 0.015 && Oklch::from_rgb(light.accent).c < 0.025;

    solve_mode_readability(Mode::Dark, &mut dark, &locks.dark, dark_lch.h, dark_mono);
    solve_mode_readability(Mode::Light, &mut light, &locks.light, light_lch.h, light_mono);

    let mut fixed = Theme::new(
        theme.id.clone(),
        theme.name.clone(),
        theme.author.clone(),
        dark,
        light,
        theme.dir().to_path_buf(),
        theme.origin,
    )
    .map_err(|e| StudioError(e.0))?;
    if let Some(login_wall) = theme.login_wallpaper_name() {
        fixed
            .set_login_wallpaper(Some(login_wall.to_string()))
            .map_err(|e| StudioError(e.0))?;
    }

    let conflicts = diagnose_conflicts(&fixed, locks);
    Ok(GenerationOutput {
        generator_version: GENERATOR_VERSION,
        theme: fixed,
        conflicts,
    })
}

fn apply_locks_to_palette(palette: &mut ModePalette, locks: &ModeLocks, mode: Mode) {
    if let Some(rgb) = locks.window {
        palette.window = rgb;
    }
    if let Some(rgb) = locks.panel {
        palette.panel = rgb;
    }
    if let Some(rgb) = locks.text {
        palette.text = rgb;
    }
    if let Some(rgb) = locks.accent {
        palette.accent = rgb;
    }
    for (slot, &rgb) in &locks.pinned {
        if Colours::is_valid_pin(slot) && (mode == Mode::Dark || !Colours::is_dark_only(slot)) {
            palette.pinned.insert(slot.clone(), rgb);
        }
    }
}

/// Analyze source colours to pick an accent seed and an atmospheric surface
/// hue seed, plus detect monochrome inputs.
fn analyze_source(source: &[Rgb], preferred_accent: Option<Rgb>) -> (Oklch, Oklch, bool) {
    let lchs: Vec<Oklch> = source.iter().map(|&rgb| Oklch::from_rgb(rgb)).collect();
    let pref = preferred_accent.map(Oklch::from_rgb);

    let max_chroma = lchs
        .iter()
        .chain(pref.iter())
        .map(|c| c.c)
        .fold(0.0f64, f64::max);
    let is_monochrome = max_chroma < 0.025;

    let accent = pref.unwrap_or_else(|| {
        lchs.iter()
            .copied()
            .max_by(|a, b| {
                let score = |x: Oklch| {
                    let l_fit = 1.0 - ((x.l - 0.58).abs() / 0.58).clamp(0.0, 1.0);
                    if is_monochrome {
                        l_fit
                    } else {
                        (x.c / 0.18).min(1.25) * 0.72 + l_fit * 0.28
                    }
                };
                score(*a).total_cmp(&score(*b))
            })
            .unwrap_or(Oklch { l: 0.65, c: 0.0, h: 0.0 })
    });

    // Pick a complementary/atmospheric surface hue: prefer a calmer or distinct
    // hue from the source if one exists; otherwise harmonize with the accent hue.
    let surface = if is_monochrome {
        Oklch { l: 0.5, c: 0.0, h: 0.0 }
    } else {
        lchs.iter()
            .copied()
            .filter(|c| c.c >= 0.02)
            .max_by(|a, b| {
                let score = |x: Oklch| {
                    // Reward colours that aren't hyper-neon and sit comfortably as an atmosphere.
                    let calm_chroma = 1.0 - ((x.c - 0.075).abs() / 0.18).clamp(0.0, 1.0);
                    let sep = (hue_distance(x.h, accent.h) / std::f64::consts::PI).min(0.65);
                    calm_chroma * 0.6 + sep * 0.4
                };
                score(*a).total_cmp(&score(*b))
            })
            .unwrap_or(accent)
    };

    (accent, surface, is_monochrome)
}

fn build_initial_mode(
    mode: Mode,
    accent_seed: Oklch,
    surface_seed: Oklch,
    is_monochrome: bool,
    variation: Variation,
    locks: &ModeLocks,
    wallpaper: Option<String>,
) -> ModePalette {
    let (win_c, pan_c, txt_c, acc_c_base) = match (mode, variation) {
        (Mode::Dark, Variation::Subtle) => (0.010, 0.014, 0.008, 0.078),
        (Mode::Dark, Variation::Balanced) => (0.022, 0.030, 0.012, 0.118),
        (Mode::Dark, Variation::Colorful) => (0.038, 0.048, 0.016, 0.155),
        (Mode::Light, Variation::Subtle) => (0.007, 0.005, 0.010, 0.078),
        (Mode::Light, Variation::Balanced) => (0.016, 0.011, 0.018, 0.118),
        (Mode::Light, Variation::Colorful) => (0.028, 0.020, 0.026, 0.155),
    };

    let surf_h = surface_seed.h;
    let acc_h = accent_seed.h;

    let (win_l, pan_l, txt_l, acc_l): (f64, f64, f64, f64) = match mode {
        Mode::Dark => (0.215, 0.285, 0.945, 0.755),
        Mode::Light => (0.938, 0.978, 0.245, 0.465),
    };

    let scale_c = |target: f64| if is_monochrome { 0.0 } else { target };
    // Preserve some of the source accent's relative vibrancy without letting
    // neon or grey inputs break harmony.
    let acc_c = if is_monochrome {
        0.0
    } else {
        let clamped_seed = accent_seed.c.clamp(0.055, 0.20);
        (acc_c_base * 0.72 + clamped_seed * 0.28).clamp(0.055, 0.19)
    };

    let window = locks.window.unwrap_or_else(|| {
        Oklch { l: win_l, c: scale_c(win_c), h: surf_h }.to_rgb_gamut()
    });
    let panel = locks.panel.unwrap_or_else(|| {
        // If window is locked, lift/nudge panel gently from window's lightness so
        // surfaces remain clearly separated and on the same side of light/dark.
        if let Some(locked_win) = locks.window {
            let wl = Oklch::from_rgb(locked_win);
            let next_l = if wl.l < 0.5 {
                (wl.l + 0.07).min(0.46)
            } else {
                (wl.l + 0.04).min(0.985)
            };
            Oklch { l: next_l, c: wl.c.min(scale_c(pan_c).max(wl.c)), h: wl.h }.to_rgb_gamut()
        } else {
            Oklch { l: pan_l, c: scale_c(pan_c), h: surf_h }.to_rgb_gamut()
        }
    });
    let text = locks.text.unwrap_or_else(|| {
        let prefer_light_text = prefer_light_foreground(window, panel, mode);
        let l = if prefer_light_text { txt_l.max(0.94) } else { txt_l.min(0.24) };
        Oklch { l, c: scale_c(txt_c), h: surf_h }.to_rgb_gamut()
    });
    let accent = locks.accent.unwrap_or_else(|| {
        Oklch { l: acc_l, c: acc_c, h: acc_h }.to_rgb_gamut()
    });

    let mut pinned = BTreeMap::new();
    for (slot, &rgb) in &locks.pinned {
        if Colours::is_valid_pin(slot) && (mode == Mode::Dark || !Colours::is_dark_only(slot)) {
            pinned.insert(slot.clone(), rgb);
        }
    }

    ModePalette { window, panel, text, accent, wallpaper, pinned }
}

fn prefer_light_foreground(window: Rgb, panel: Rgb, mode: Mode) -> bool {
    let dark_score = Rgb(0, 0, 0).contrast(window).min(Rgb(0, 0, 0).contrast(panel));
    let light_score = Rgb(255, 255, 255)
        .contrast(window)
        .min(Rgb(255, 255, 255).contrast(panel));
    if (light_score - dark_score).abs() < 0.2 {
        mode == Mode::Dark
    } else {
        light_score > dark_score
    }
}

/// Adjust unlocked colours in `palette` so every check in `Theme::problems()`
/// for `mode` passes >= 4.5:1 whenever mathematically possible under `locks`.
fn solve_mode_readability(
    mode: Mode,
    palette: &mut ModePalette,
    locks: &ModeLocks,
    surface_hue: f64,
    is_monochrome: bool,
) {
    let muted_share = if mode == Mode::Light { 0.22 } else { 0.30 };

    // 1. Ensure text & muted read >= 4.5:1 on both panel (surface) and window (bg).
    //    First align unlocked window/panel if text is locked so they sit on a
    //    readable side of text.
    if locks.is_base_locked(BaseRole::Text) {
        let txt = palette.text;
        if !locks.is_base_locked(BaseRole::Panel)
            && !text_and_muted_readable(txt, palette.panel, palette.panel, muted_share)
        {
            palette.panel = tune_bg_for_text(palette.panel, txt, muted_share, mode);
        }
        if !locks.is_base_locked(BaseRole::Window)
            && !text_and_muted_readable(txt, palette.panel, palette.window, muted_share)
        {
            palette.window = tune_bg_for_text(palette.window, txt, muted_share, mode);
        }
    }

    // If text is unlocked, adjust its OKLCH lightness minimally to read on both
    // effective surface and bg (including derived muted!).
    if !locks.is_base_locked(BaseRole::Text) {
        let eff_surface = palette.pinned.get("surface").copied().unwrap_or(palette.panel);
        let eff_bg = palette.pinned.get("bg").copied().unwrap_or(palette.window);
        if !text_and_muted_readable(palette.text, eff_surface, eff_bg, muted_share)
            && let Some(better) =
                find_readable_text(palette.text, eff_surface, eff_bg, palette.panel, muted_share, mode)
        {
            palette.text = better;
        }
    }

    // If panel or window is unlocked and text+muted still don't read on them
    // (for example, window was locked bright in dark mode while panel was dark),
    // align the unlocked surface toward the locked one.
    let eff_text = palette.pinned.get("text").copied().unwrap_or(palette.text);
    if !locks.is_base_locked(BaseRole::Panel) {
        let eff_bg = palette.pinned.get("bg").copied().unwrap_or(palette.window);
        if !text_and_muted_readable(eff_text, palette.panel, eff_bg, muted_share) {
            palette.panel = tune_bg_for_text(palette.panel, eff_text, muted_share, mode);
            if !locks.is_base_locked(BaseRole::Text) {
                let eff_surface = palette.pinned.get("surface").copied().unwrap_or(palette.panel);
                if let Some(better) =
                    find_readable_text(palette.text, eff_surface, eff_bg, palette.panel, muted_share, mode)
                {
                    palette.text = better;
                }
            }
        }
    }
    if !locks.is_base_locked(BaseRole::Window) {
        let eff_surface = palette.pinned.get("surface").copied().unwrap_or(palette.panel);
        if !text_and_muted_readable(eff_text, eff_surface, palette.window, muted_share) {
            palette.window = tune_bg_for_text(palette.window, eff_text, muted_share, mode);
            if !locks.is_base_locked(BaseRole::Text) {
                let eff_bg = palette.pinned.get("bg").copied().unwrap_or(palette.window);
                if let Some(better) =
                    find_readable_text(palette.text, eff_surface, eff_bg, palette.panel, muted_share, mode)
                {
                    palette.text = better;
                }
            }
        }
    }

    // If text is still failing via a pinned `text` slot (from manual fix_contrast)
    // and that pin isn't locked, adjust or remove it.
    if !locks.is_pin_locked("text") && palette.pinned.contains_key("text") {
        let eff_surface = palette.pinned.get("surface").copied().unwrap_or(palette.panel);
        let eff_bg = palette.pinned.get("bg").copied().unwrap_or(palette.window);
        if let Some(pin_txt) = palette.pinned.get("text").copied()
            && (pin_txt.contrast(eff_surface) < MIN_CONTRAST || pin_txt.contrast(eff_bg) < MIN_CONTRAST)
            && let Some(better) = find_readable_foreground(pin_txt, &[eff_surface, eff_bg], mode)
        {
            palette.pinned.insert("text".into(), better);
        }
    }

    // 2. Ensure `muted` reads >= 4.5:1 on both surface and bg.
    {
        let eff_surface = palette.pinned.get("surface").copied().unwrap_or(palette.panel);
        let eff_bg = palette.pinned.get("bg").copied().unwrap_or(palette.window);
        let derived_muted = palette.text.mix(palette.panel, muted_share);
        let eff_muted = palette.pinned.get("muted").copied().unwrap_or(derived_muted);
        if !locks.is_pin_locked("muted")
            && (eff_muted.contrast(eff_surface) < MIN_CONTRAST
                || eff_muted.contrast(eff_bg) < MIN_CONTRAST)
            && let Some(better) = find_readable_foreground(eff_muted, &[eff_surface, eff_bg], mode)
        {
            palette.pinned.insert("muted".into(), better);
        }
    }

    // 3. Ensure `accent_text` on `accent` reads >= 4.5:1.
    //    Default accent_text = window (dark) or panel (light).
    {
        let eff_accent = palette.pinned.get("accent").copied().unwrap_or(palette.accent);
        let default_accent_text = match mode {
            Mode::Dark => palette.window,
            Mode::Light => palette.panel,
        };
        let eff_accent_text = palette
            .pinned
            .get("accent-text")
            .copied()
            .unwrap_or(default_accent_text);

        if eff_accent_text.contrast(eff_accent) < MIN_CONTRAST {
            // Try tuning unlocked base `accent` first so we don't need an extra pin.
            if !locks.is_base_locked(BaseRole::Accent)
                && !locks.is_pin_locked("accent")
                && let Some(better_accent) =
                    find_readable_foreground(palette.accent, &[eff_accent_text], mode)
            {
                palette.accent = better_accent;
                if !locks.is_pin_locked("accent") {
                    palette.pinned.remove("accent");
                }
            }
            // Re-check; if accent was locked (or still below 4.5), pin `accent-text` if unlocked.
            let eff_accent = palette.pinned.get("accent").copied().unwrap_or(palette.accent);
            let default_accent_text = match mode {
                Mode::Dark => palette.window,
                Mode::Light => palette.panel,
            };
            let eff_accent_text = palette
                .pinned
                .get("accent-text")
                .copied()
                .unwrap_or(default_accent_text);
            if eff_accent_text.contrast(eff_accent) < MIN_CONTRAST
                && !locks.is_pin_locked("accent-text")
            {
                let seed = Oklch {
                    l: if Oklch::from_rgb(eff_accent).l > 0.55 { 0.16 } else { 0.96 },
                    c: if is_monochrome { 0.0 } else { 0.012 },
                    h: surface_hue,
                }
                .to_rgb_gamut();
                if let Some(better_at) = find_readable_foreground(seed, &[eff_accent], mode) {
                    palette.pinned.insert("accent-text".into(), better_at);
                }
            }
        }
    }

    // 4. Dark-only taskbar checks (`bar-text` and `bar-muted` on `bar`).
    if mode == Mode::Dark {
        let eff_bar = palette.pinned.get("bar").copied().unwrap_or(palette.window);
        let eff_bar_text = palette.pinned.get("bar-text").copied().unwrap_or(palette.text);
        if eff_bar_text.contrast(eff_bar) < MIN_CONTRAST && !locks.is_pin_locked("bar-text")
            && let Some(better) = find_readable_foreground(eff_bar_text, &[eff_bar], Mode::Dark)
        {
            palette.pinned.insert("bar-text".into(), better);
        }
        let derived_bar_muted = palette.text.mix(palette.window, 0.30);
        let eff_bar_muted = palette
            .pinned
            .get("bar-muted")
            .copied()
            .unwrap_or(derived_bar_muted);
        if eff_bar_muted.contrast(eff_bar) < MIN_CONTRAST && !locks.is_pin_locked("bar-muted")
            && let Some(better) = find_readable_foreground(eff_bar_muted, &[eff_bar], Mode::Dark)
        {
            palette.pinned.insert("bar-muted".into(), better);
        }
    }

    // 5. Status colours (`good`, `warning`, `bad` on `surface`).
    //    `fellowship-theme` pulls them toward `text`, which can fall short if
    //    `surface` and `text` were manually pinned or closely spaced. Fix any
    //    unlocked status slot.
    let eff_surface = palette.pinned.get("surface").copied().unwrap_or(palette.panel);
    let temp_theme = Theme::new(
        "probe".into(),
        "Probe".into(),
        None,
        palette.clone(),
        palette.clone(),
        PathBuf::new(),
        ThemeOrigin::User,
    );
    if let Ok(t) = temp_theme {
        let c = t.colours(mode);
        for (slot, val) in [("good", c.good), ("warning", c.warning), ("bad", c.bad)] {
            if val.contrast(eff_surface) < MIN_CONTRAST && !locks.is_pin_locked(slot)
                && let Some(better) = find_readable_foreground(val, &[eff_surface], mode)
            {
                palette.pinned.insert(slot.into(), better);
            }
        }
    }
}

fn text_and_muted_readable(text: Rgb, surface: Rgb, bg: Rgb, muted_share: f64) -> bool {
    let muted = text.mix(surface, muted_share);
    text.contrast(surface) >= MIN_CONTRAST
        && text.contrast(bg) >= MIN_CONTRAST
        && muted.contrast(surface) >= MIN_CONTRAST
        && muted.contrast(bg) >= MIN_CONTRAST
}

/// Find the closest-lightness OKLCH adjustment to `seed` that keeps `text` and
/// derived `muted = mix(text, panel, muted_share)` >= 4.5:1 on both `surface` and `bg`.
fn find_readable_text(
    seed: Rgb,
    surface: Rgb,
    bg: Rgb,
    panel: Rgb,
    muted_share: f64,
    mode: Mode,
) -> Option<Rgb> {
    let base = Oklch::from_rgb(seed);
    let mut best: Option<(f64, Rgb)> = None;

    for step in 0..=200 {
        let l = step as f64 / 200.0;
        let candidate = Oklch { l, c: base.c, h: base.h }.to_rgb_gamut();
        let muted = candidate.mix(panel, muted_share);
        if candidate.contrast(surface) >= MIN_CONTRAST
            && candidate.contrast(bg) >= MIN_CONTRAST
            && muted.contrast(surface) >= MIN_CONTRAST
            && muted.contrast(bg) >= MIN_CONTRAST
        {
            let penalty = (l - base.l).abs() + mode_direction_bias(l, mode);
            if best.is_none_or(|(b, _)| penalty < b) {
                best = Some((penalty, candidate));
            }
        }
    }

    if best.is_some() {
        return best.map(|(_, rgb)| rgb);
    }

    // If chromatic text couldn't reach 4.5:1, try neutral achromatic text (pure white/black edge).
    [Rgb(255, 255, 255), Rgb(0, 0, 0)]
        .into_iter()
        .find(|&candidate| {
            candidate.contrast(surface) >= MIN_CONTRAST && candidate.contrast(bg) >= MIN_CONTRAST
        })
}

/// Find the closest OKLCH lightness adjustment to `seed` that achieves >= 4.5:1
/// against every colour in `against`.
fn find_readable_foreground(seed: Rgb, against: &[Rgb], mode: Mode) -> Option<Rgb> {
    let base = Oklch::from_rgb(seed);
    let mut best: Option<(f64, Rgb)> = None;

    for step in 0..=200 {
        let l = step as f64 / 200.0;
        let candidate = Oklch { l, c: base.c, h: base.h }.to_rgb_gamut();
        if against.iter().all(|&bg| candidate.contrast(bg) >= MIN_CONTRAST) {
            let penalty = (l - base.l).abs() + mode_direction_bias(l, mode) * 0.25;
            if best.is_none_or(|(b, _)| penalty < b) {
                best = Some((penalty, candidate));
            }
        }
    }
    if best.is_some() {
        return best.map(|(_, rgb)| rgb);
    }

    // Fallback: reduce chroma to neutral to reach full white/black gamut.
    for step in 0..=200 {
        let l = step as f64 / 200.0;
        let candidate = Oklch { l, c: 0.0, h: 0.0 }.to_rgb_gamut();
        if against.iter().all(|&bg| candidate.contrast(bg) >= MIN_CONTRAST) {
            let penalty = (l - base.l).abs();
            if best.is_none_or(|(b, _)| penalty < b) {
                best = Some((penalty, candidate));
            }
        }
    }
    best.map(|(_, rgb)| rgb)
}

/// Tune an unlocked background (`panel` or `window`) to satisfy both `text` and
/// derived `muted` against `text`.
fn tune_bg_for_text(seed: Rgb, text: Rgb, muted_share: f64, mode: Mode) -> Rgb {
    let base = Oklch::from_rgb(seed);
    let mut best: Option<(f64, Rgb)> = None;

    for step in 0..=200 {
        let l = step as f64 / 200.0;
        let candidate = Oklch { l, c: base.c, h: base.h }.to_rgb_gamut();
        let muted = text.mix(candidate, muted_share);
        if text.contrast(candidate) >= MIN_CONTRAST && muted.contrast(candidate) >= MIN_CONTRAST {
            let penalty = (l - base.l).abs() + bg_direction_bias(l, mode);
            if best.is_none_or(|(b, _)| penalty < b) {
                best = Some((penalty, candidate));
            }
        }
    }

    if let Some((_, rgb)) = best {
        return rgb;
    }

    // Fallback: pick whichever of near-black or near-white maximizes contrast with `text`.
    let black = Rgb(0, 0, 0);
    let white = Rgb(255, 255, 255);
    if text.contrast(black) >= text.contrast(white) {
        black
    } else {
        white
    }
}

fn mode_direction_bias(l: f64, mode: Mode) -> f64 {
    match mode {
        Mode::Dark => if l >= 0.55 { 0.0 } else { 0.05 },
        Mode::Light => if l <= 0.45 { 0.0 } else { 0.05 },
    }
}

fn bg_direction_bias(l: f64, mode: Mode) -> f64 {
    match mode {
        Mode::Dark => if l <= 0.45 { 0.0 } else { 0.05 },
        Mode::Light => if l >= 0.55 { 0.0 } else { 0.05 },
    }
}

/// Map any remaining contrast failures from `check_contrast(theme)` to the
/// specific locked colours preventing a readable result.
fn diagnose_conflicts(theme: &Theme, locks: &PaletteLocks) -> Vec<LockConflict> {
    let warnings = check_contrast(theme);
    let mut conflicts = Vec::new();

    for w in warnings {
        let mut blocking = Vec::new();
        collect_locks_for_slot(w.mode, w.fg_slot, locks, &mut blocking);
        collect_locks_for_slot(w.mode, w.bg_slot, locks, &mut blocking);

        // Deduplicate while preserving deterministic order.
        let mut unique: Vec<LockedRole> = Vec::new();
        for b in blocking {
            if !unique.iter().any(|u| u.mode == b.mode && u.slot == b.slot) {
                unique.push(b);
            }
        }

        let explanation = if unique.is_empty() {
            format!(
                "{} {}: contrast is {:.2}:1 (needs {:.1}:1)",
                w.mode, w.check, w.ratio, w.required
            )
        } else {
            let names: Vec<String> = unique
                .iter()
                .map(|b| format!("{} {} ({})", b.mode, b.slot, b.rgb.hex()))
                .collect();
            format!(
                "{} {}: contrast is {:.2}:1 (needs {:.1}:1), blocked by locked {}",
                w.mode,
                w.check,
                w.ratio,
                w.required,
                names.join(" and ")
            )
        };

        conflicts.push(LockConflict {
            mode: w.mode,
            check: w.check.to_string(),
            ratio: w.ratio,
            required: w.required,
            blocking_locks: unique,
            explanation,
        });
    }

    conflicts
}

fn collect_locks_for_slot(
    mode: Mode,
    slot: &str,
    locks: &PaletteLocks,
    out: &mut Vec<LockedRole>,
) {
    let effective_mode = if Colours::is_dark_only(slot) {
        Mode::Dark
    } else {
        mode
    };
    let ml = locks.mode(effective_mode);

    if let Some(&rgb) = ml.pinned.get(slot) {
        out.push(LockedRole {
            mode: effective_mode,
            slot: ColorSlot::Pin(slot.to_string()),
            rgb,
        });
        return;
    }

    let add_base = |role: BaseRole, m: Mode, out: &mut Vec<LockedRole>| {
        if let Some(rgb) = locks.mode(m).base(role) {
            out.push(LockedRole { mode: m, slot: ColorSlot::Base(role), rgb });
        }
    };

    match slot {
        "bg" | "desktop" => add_base(BaseRole::Window, mode, out),
        "surface" => add_base(BaseRole::Panel, mode, out),
        "text" => add_base(BaseRole::Text, mode, out),
        "muted" => {
            add_base(BaseRole::Text, mode, out);
            add_base(BaseRole::Panel, mode, out);
        }
        "accent" => add_base(BaseRole::Accent, mode, out),
        "accent-text" => match mode {
            Mode::Dark => add_base(BaseRole::Window, Mode::Dark, out),
            Mode::Light => add_base(BaseRole::Panel, Mode::Light, out),
        },
        "bar" => add_base(BaseRole::Window, Mode::Dark, out),
        "bar-text" => add_base(BaseRole::Text, Mode::Dark, out),
        "bar-muted" => {
            add_base(BaseRole::Text, Mode::Dark, out);
            add_base(BaseRole::Window, Mode::Dark, out);
        }
        "good" | "warning" | "bad" => {
            add_base(BaseRole::Accent, mode, out);
            add_base(BaseRole::Text, mode, out);
            add_base(BaseRole::Panel, mode, out);
        }
        _ => {}
    }
}
