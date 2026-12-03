//! Portable `.fellowship-theme` package export, validation, preview, and safe
//! user-space import.
//!
//! A `.fellowship-theme` file is a gzip-compressed POSIX `ustar` archive
//! containing strictly data and images — never scripts or executables:
//!
//! - `manifest.toml`: bundle format version, theme identity, and optional
//!   recommended font/icon names (installed systems fall back cleanly if absent).
//! - `theme.toml`: canonical Fellowship v1 theme definition.
//! - `wallpapers/<filename>`: optional PNG, JPEG, or WebP images referenced by
//!   `theme.toml`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use fellowship_theme::{
    FORMAT_VERSION, Mode, Theme, ThemeOrigin, discover, find_by_id, fonts, icons,
    reserved_shipped_ids, save_user_theme, unique_user_id, validate_id,
};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use image::ImageFormat;
use serde::{Deserialize, Serialize};

use crate::{ContrastWarning, StudioError, check_contrast};

/// Current portable bundle format version.
pub const BUNDLE_VERSION: u32 = 1;

/// Standard filename extension for portable Fellowship theme packages.
pub const BUNDLE_EXTENSION: &str = "fellowship-theme";

/// Hard safety limits against malformed or hostile archives.
pub const MAX_BUNDLE_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_UNCOMPRESSED_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_TEXT_BYTES: usize = 256 * 1024;
pub const MAX_IMAGE_BYTES: usize = 25 * 1024 * 1024;
const MAX_ENTRIES: usize = 16;

/// Header probe read before strict v1 manifest deserialization.
#[derive(Debug, Deserialize)]
struct ManifestHeader {
    bundle_version: Option<u32>,
}

/// Metadata stored in `manifest.toml` inside a `.fellowship-theme` archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BundleManifest {
    pub bundle_version: u32,
    pub theme_format_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Optional recommended interface font family (referenced by name only;
    /// falls back to the system/session font if not installed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_interface_font: Option<String>,
    /// Optional recommended monospace font family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_monospace_font: Option<String>,
    /// Optional recommended icon set family name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_icon_set: Option<String>,
}

/// Optional font/icon references included in an exported bundle's manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportResources {
    pub interface_font: Option<String>,
    pub monospace_font: Option<String>,
    pub icon_set: Option<String>,
}

/// Conflict detected before installing an imported bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportConflict {
    /// Bundle ID matches a protected shipped theme (e.g. `fellowship`, `silverwater`).
    /// Cannot overwrite; must install under a new ID.
    ReservedShippedId {
        id: String,
        suggested_id: String,
        suggested_name: String,
    },
    /// Bundle ID already exists in the user collection.
    ExistingUserId {
        id: String,
        existing_name: String,
        suggested_id: String,
        suggested_name: String,
    },
    /// Bundle ID is unique, but another installed theme already uses the same display name.
    DuplicateDisplayName {
        name: String,
        existing_id: String,
    },
}

/// An optional font or icon set named by a bundle that isn't installed on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingResource {
    pub kind: &'static str,
    pub requested: String,
    pub fallback: String,
}

/// In-memory preview of a validated `.fellowship-theme` bundle (nothing is
/// written to disk until [`install_bundle`] is called).
#[derive(Debug, Clone)]
pub struct BundlePreview {
    pub source_path: PathBuf,
    pub manifest: BundleManifest,
    pub theme: Theme,
    /// Validated image bytes keyed by wallpaper filename (`dark.jpg`, etc.).
    pub wallpapers: BTreeMap<String, Vec<u8>>,
    pub contrast_warnings: Vec<ContrastWarning>,
    pub conflict: Option<ImportConflict>,
    pub missing_resources: Vec<MissingResource>,
}

/// How the user chooses to install a previewed bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportResolution {
    /// Keep the bundle's own ID and name (refused if ID collides).
    KeepAsIs,
    /// Install as a new personal copy under `new_id` / `new_name`.
    InstallAsCopy { new_id: String, new_name: String },
    /// Explicitly replace an existing user-owned theme with the same ID
    /// (always refused for reserved shipped IDs).
    ReplaceExistingUserTheme,
}

impl BundlePreview {
    /// Safe default resolution that never silently overwrites any existing theme.
    pub fn safe_default_resolution(&self) -> ImportResolution {
        match &self.conflict {
            Some(
                ImportConflict::ReservedShippedId {
                    suggested_id,
                    suggested_name,
                    ..
                }
                | ImportConflict::ExistingUserId {
                    suggested_id,
                    suggested_name,
                    ..
                },
            ) => ImportResolution::InstallAsCopy {
                new_id: suggested_id.clone(),
                new_name: suggested_name.clone(),
            },
            Some(ImportConflict::DuplicateDisplayName { .. }) | None => ImportResolution::KeepAsIs,
        }
    }
}

/// Export a theme (plus its referenced wallpaper images and manifest metadata)
/// atomically to a single `.fellowship-theme` file.
pub fn export_bundle(
    theme: &Theme,
    dark_wallpaper_path: Option<&Path>,
    light_wallpaper_path: Option<&Path>,
    login_wallpaper_path: Option<&Path>,
    resources: &ExportResources,
    dest: &Path,
) -> Result<PathBuf, StudioError> {
    theme.validate().map_err(|e| StudioError(e.0))?;

    let mut normalized = theme.clone();
    normalized.origin = ThemeOrigin::User;
    normalized.format_version = FORMAT_VERSION;

    let mut wallpaper_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut stage_asset = |label: &str,
                           preferred_name: Option<String>,
                           src: Option<PathBuf>|
     -> Result<Option<String>, StudioError> {
        let Some(src) = src else {
            return Ok(None);
        };
        if !src.is_file() {
            return Err(StudioError(format!(
                "{label} is missing at {}",
                src.display()
            )));
        }
        let bytes = fs::read(&src)
            .map_err(|e| StudioError(format!("reading {label} {}: {e}", src.display())))?;
        validate_image_bytes(&src, &bytes)?;

        let raw_name = preferred_name
            .or_else(|| {
                src.file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| format!("{label}.png"));
        let mut filename = sanitize_bundle_filename(&raw_name);
        if let Some(existing) = wallpaper_files.get(&filename)
            && existing != &bytes
        {
            let stem = Path::new(&filename)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("wallpaper");
            let ext = Path::new(&filename)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("png");
            filename = format!("{stem}-{label}.{ext}");
        }
        wallpaper_files.insert(filename.clone(), bytes);
        Ok(Some(filename))
    };

    let dark_name = stage_asset(
        "dark",
        normalized.dark().wallpaper.clone(),
        dark_wallpaper_path
            .map(Path::to_path_buf)
            .or_else(|| theme.wallpaper(Mode::Dark)),
    )?;
    normalized
        .set_mode_wallpaper(Mode::Dark, dark_name)
        .map_err(|e| StudioError(e.0))?;

    let light_name = stage_asset(
        "light",
        normalized.light().wallpaper.clone(),
        light_wallpaper_path
            .map(Path::to_path_buf)
            .or_else(|| theme.wallpaper(Mode::Light)),
    )?;
    normalized
        .set_mode_wallpaper(Mode::Light, light_name)
        .map_err(|e| StudioError(e.0))?;

    let login_name = stage_asset(
        "login",
        normalized.login_wallpaper_name().map(str::to_string),
        login_wallpaper_path
            .map(Path::to_path_buf)
            .or_else(|| theme.login_wallpaper()),
    )?;
    normalized
        .set_login_wallpaper(login_name)
        .map_err(|e| StudioError(e.0))?;

    let theme_toml = normalized.to_toml().map_err(|e| StudioError(e.0))?;
    let manifest = BundleManifest {
        bundle_version: BUNDLE_VERSION,
        theme_format_version: normalized.format_version,
        id: normalized.id.clone(),
        name: normalized.name.clone(),
        author: normalized.author.clone(),
        recommended_interface_font: clean_opt(resources.interface_font.as_deref()),
        recommended_monospace_font: clean_opt(resources.monospace_font.as_deref()),
        recommended_icon_set: clean_opt(resources.icon_set.as_deref()),
    };
    let manifest_toml = toml::to_string_pretty(&manifest)
        .map_err(|e| StudioError(format!("serializing bundle manifest: {e}")))?;

    let mut archive_bytes = Vec::new();
    {
        let mut gz = GzEncoder::new(&mut archive_bytes, Compression::default());
        write_ustar_file(&mut gz, "manifest.toml", manifest_toml.as_bytes())?;
        write_ustar_file(&mut gz, "theme.toml", theme_toml.as_bytes())?;
        for (name, bytes) in &wallpaper_files {
            write_ustar_file(&mut gz, &format!("wallpapers/{name}"), bytes)?;
        }
        // Standard tar end-of-archive marker: two 512-byte zero blocks.
        gz.write_all(&[0u8; 1024])
            .map_err(|e| StudioError(format!("finalizing theme bundle: {e}")))?;
        gz.finish()
            .map_err(|e| StudioError(format!("compressing theme bundle: {e}")))?;
    }

    if archive_bytes.len() as u64 > MAX_BUNDLE_BYTES {
        return Err(StudioError(format!(
            "exported bundle exceeds the {} MiB size limit",
            MAX_BUNDLE_BYTES / (1024 * 1024)
        )));
    }

    let final_dest = ensure_bundle_extension(dest);
    atomic_write(&final_dest, &archive_bytes)
        .map_err(|e| StudioError(format!("writing {}: {e}", final_dest.display())))?;
    Ok(final_dest)
}

/// Strictly validate and load a `.fellowship-theme` file into memory for
/// preview before installing. Never executes scripts and never writes to disk.
pub fn inspect_bundle(
    path: &Path,
    shipped_dir: &Path,
    user_dir: &Path,
) -> Result<BundlePreview, StudioError> {
    let mut installed_fonts = fonts::installed_families(false);
    installed_fonts.extend(fonts::installed_families(true));
    let mut installed_icons = Vec::new();
    for (dir_name, info) in icons::installed() {
        installed_icons.push(dir_name);
        installed_icons.push(info.name);
    }
    inspect_bundle_with_installed(
        path,
        shipped_dir,
        user_dir,
        &installed_fonts,
        &installed_icons,
    )
}

/// Testable variant of [`inspect_bundle`] taking explicit lists of installed
/// font families and icon set names.
pub fn inspect_bundle_with_installed(
    path: &Path,
    shipped_dir: &Path,
    user_dir: &Path,
    installed_fonts: &[String],
    installed_icons: &[String],
) -> Result<BundlePreview, StudioError> {
    let meta = fs::metadata(path)
        .map_err(|e| StudioError(format!("could not read {}: {e}", path.display())))?;
    if !meta.is_file() {
        return Err(StudioError(format!("{} is not a file", path.display())));
    }
    if meta.len() > MAX_BUNDLE_BYTES {
        return Err(StudioError(format!(
            "{} is too large ({} bytes; max {} MiB)",
            path.display(),
            meta.len(),
            MAX_BUNDLE_BYTES / (1024 * 1024)
        )));
    }

    let compressed = fs::read(path)
        .map_err(|e| StudioError(format!("could not read {}: {e}", path.display())))?;
    let entries = read_validated_ustar_gz(&compressed)?;

    let manifest_bytes = entries
        .get("manifest.toml")
        .ok_or_else(|| StudioError("theme bundle is missing manifest.toml".into()))?;
    let manifest_text = std::str::from_utf8(manifest_bytes)
        .map_err(|_| StudioError("manifest.toml is not valid UTF-8".into()))?;

    let header: ManifestHeader = toml::from_str(manifest_text)
        .map_err(|e| StudioError(format!("invalid manifest.toml: {e}")))?;
    if let Some(v) = header.bundle_version
        && (v == 0 || v > BUNDLE_VERSION)
    {
        return Err(StudioError(format!(
            "unsupported bundle_version {v} (this Fellowship version supports bundle_version 1)"
        )));
    }
    let manifest: BundleManifest = toml::from_str(manifest_text)
        .map_err(|e| StudioError(format!("invalid manifest.toml: {e}")))?;
    if manifest.bundle_version != BUNDLE_VERSION {
        return Err(StudioError(format!(
            "unsupported bundle_version {} (supported: {BUNDLE_VERSION})",
            manifest.bundle_version
        )));
    }
    if manifest.theme_format_version == 0 || manifest.theme_format_version > FORMAT_VERSION {
        return Err(StudioError(format!(
            "unsupported theme_format_version {} (supported: 1..={FORMAT_VERSION})",
            manifest.theme_format_version
        )));
    }
    validate_id(&manifest.id).map_err(|e| StudioError(e.0))?;

    let theme_bytes = entries
        .get("theme.toml")
        .ok_or_else(|| StudioError("theme bundle is missing theme.toml".into()))?;
    let theme_text = std::str::from_utf8(theme_bytes)
        .map_err(|_| StudioError("theme.toml is not valid UTF-8".into()))?;
    let theme = Theme::parse_str(theme_text, manifest.id.clone(), PathBuf::new(), ThemeOrigin::User)
        .map_err(|e| StudioError(format!("invalid theme.toml: {e}")))?;

    if theme.id != manifest.id {
        return Err(StudioError(format!(
            "manifest id {:?} does not match theme.toml id {:?}",
            manifest.id, theme.id
        )));
    }

    // Validate every wallpaper image in `wallpapers/`.
    let mut wallpapers = BTreeMap::new();
    for (entry_path, bytes) in &entries {
        if let Some(name) = entry_path.strip_prefix("wallpapers/") {
            validate_image_bytes(Path::new(name), bytes)?;
            wallpapers.insert(name.to_string(), bytes.clone());
        }
    }

    // Verify any wallpaper referenced by `theme.toml` is actually present in the bundle.
    for mode in [Mode::Dark, Mode::Light] {
        if let Some(ref name) = theme.mode_palette(mode).wallpaper
            && !wallpapers.contains_key(name)
        {
            return Err(StudioError(format!(
                "theme.toml references {mode} wallpaper {name:?}, which is missing from the bundle"
            )));
        }
    }
    if let Some(name) = theme.login_wallpaper_name()
        && !wallpapers.contains_key(name)
    {
        return Err(StudioError(format!(
            "theme.toml references login_wallpaper {name:?}, which is missing from the bundle"
        )));
    }

    let contrast_warnings = check_contrast(&theme);
    let conflict = detect_conflict(&theme, shipped_dir, user_dir);
    let missing_resources = check_missing_resources(&manifest, installed_fonts, installed_icons);

    Ok(BundlePreview {
        source_path: path.to_path_buf(),
        manifest,
        theme,
        wallpapers,
        contrast_warnings,
        conflict,
        missing_resources,
    })
}

/// Install a validated [`BundlePreview`] into `user_dir` without administrator
/// access, honoring `resolution` so existing themes are never silently overwritten.
pub fn install_bundle(
    preview: &BundlePreview,
    resolution: &ImportResolution,
    shipped_dir: &Path,
    user_dir: &Path,
) -> Result<Theme, StudioError> {
    let reserved = reserved_shipped_ids(shipped_dir);
    let mut theme = preview.theme.clone();
    theme.origin = ThemeOrigin::User;
    theme.order = 99;
    theme.format_version = FORMAT_VERSION;

    match resolution {
        ImportResolution::KeepAsIs => {
            if reserved.contains(&theme.id) {
                return Err(StudioError(format!(
                    "theme id {:?} is reserved for a shipped theme; install as a copy instead",
                    theme.id
                )));
            }
            if find_by_id(&theme.id, shipped_dir, Some(user_dir)).is_ok() {
                return Err(StudioError(format!(
                    "theme id {:?} already exists; choose Install as copy or Replace",
                    theme.id
                )));
            }
        }
        ImportResolution::InstallAsCopy { new_id, new_name } => {
            validate_id(new_id).map_err(|e| StudioError(e.0))?;
            if reserved.contains(new_id) {
                return Err(StudioError(format!(
                    "theme id {new_id:?} is reserved for a shipped theme"
                )));
            }
            if find_by_id(new_id, shipped_dir, Some(user_dir)).is_ok() {
                return Err(StudioError(format!("theme id {new_id:?} already exists")));
            }
            if new_name.trim().is_empty() {
                return Err(StudioError("theme name cannot be empty".into()));
            }
            theme.id = new_id.clone();
            theme.name = new_name.trim().to_string();
        }
        ImportResolution::ReplaceExistingUserTheme => {
            if reserved.contains(&theme.id) {
                return Err(StudioError(format!(
                    "shipped theme {:?} cannot be replaced",
                    theme.id
                )));
            }
        }
    }

    let target_dir = user_dir.join(&theme.id);
    let walls_dir = target_dir.join("wallpapers");
    if !preview.wallpapers.is_empty() {
        fs::create_dir_all(&walls_dir)
            .map_err(|e| StudioError(format!("creating {}: {e}", walls_dir.display())))?;
        for (name, bytes) in &preview.wallpapers {
            atomic_write(&walls_dir.join(name), bytes)
                .map_err(|e| StudioError(format!("writing wallpaper {name}: {e}")))?;
        }
    }

    save_user_theme(&theme, user_dir, shipped_dir).map_err(|e| StudioError(e.0))
}

fn detect_conflict(theme: &Theme, shipped_dir: &Path, user_dir: &Path) -> Option<ImportConflict> {
    let reserved = reserved_shipped_ids(shipped_dir);
    let col = discover(shipped_dir, Some(user_dir));

    if reserved.contains(&theme.id) {
        let suggested_name = format!("{} (Imported)", theme.name);
        let suggested_id = unique_user_id(&theme.id, shipped_dir, user_dir);
        return Some(ImportConflict::ReservedShippedId {
            id: theme.id.clone(),
            suggested_id,
            suggested_name,
        });
    }

    if let Some(existing) = col.themes.iter().find(|t| t.id == theme.id) {
        let suggested_name = format!("{} (Imported)", theme.name);
        let suggested_id = unique_user_id(&theme.id, shipped_dir, user_dir);
        return Some(ImportConflict::ExistingUserId {
            id: theme.id.clone(),
            existing_name: existing.name.clone(),
            suggested_id,
            suggested_name,
        });
    }

    if let Some(existing) = col
        .themes
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(&theme.name))
    {
        return Some(ImportConflict::DuplicateDisplayName {
            name: theme.name.clone(),
            existing_id: existing.id.clone(),
        });
    }

    None
}

fn check_missing_resources(
    manifest: &BundleManifest,
    installed_fonts: &[String],
    installed_icons: &[String],
) -> Vec<MissingResource> {
    let mut missing = Vec::new();
    let has_font = |req: &str| {
        req.eq_ignore_ascii_case(fonts::DESKTOP)
            || req.eq_ignore_ascii_case(fonts::SYSTEM_MONOSPACE)
            || installed_fonts.iter().any(|f| f.eq_ignore_ascii_case(req))
    };
    if let Some(ref f) = manifest.recommended_interface_font
        && !has_font(f)
    {
        missing.push(MissingResource {
            kind: "Interface font",
            requested: f.clone(),
            fallback: fonts::DESKTOP.to_string(),
        });
    }
    if let Some(ref f) = manifest.recommended_monospace_font
        && !has_font(f)
    {
        missing.push(MissingResource {
            kind: "Monospace font",
            requested: f.clone(),
            fallback: fonts::SYSTEM_MONOSPACE.to_string(),
        });
    }
    if let Some(ref icon_set) = manifest.recommended_icon_set
        && !icon_set.eq_ignore_ascii_case(icons::DEFAULT_FAMILY)
        && !installed_icons.iter().any(|i| i.eq_ignore_ascii_case(icon_set))
    {
        missing.push(MissingResource {
            kind: "Icon set",
            requested: icon_set.clone(),
            fallback: icons::DEFAULT_FAMILY.to_string(),
        });
    }
    missing
}

// ---- Strict POSIX ustar + gzip reader & writer -----------------------------

fn write_ustar_file<W: Write>(w: &mut W, name: &str, data: &[u8]) -> Result<(), StudioError> {
    if name.len() > 99 || !name.is_ascii() {
        return Err(StudioError(format!(
            "archive entry name {name:?} is too long or non-ASCII"
        )));
    }
    let mut header = [0u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    let size_field = format!("{:011o}\0", data.len());
    header[124..136].copy_from_slice(size_field.as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[148..156].copy_from_slice(b"        ");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");

    let checksum: u32 = header.iter().map(|&b| b as u32).sum();
    let chk_field = format!("{checksum:06o}\0 ");
    header[148..156].copy_from_slice(chk_field.as_bytes());

    w.write_all(&header)
        .map_err(|e| StudioError(format!("writing archive header for {name}: {e}")))?;
    w.write_all(data)
        .map_err(|e| StudioError(format!("writing archive payload for {name}: {e}")))?;
    let rem = data.len() % 512;
    if rem != 0 {
        let pad = [0u8; 512];
        w.write_all(&pad[..512 - rem])
            .map_err(|e| StudioError(format!("writing archive padding for {name}: {e}")))?;
    }
    Ok(())
}

fn read_validated_ustar_gz(compressed: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, StudioError> {
    let gz = GzDecoder::new(compressed);
    let mut raw = Vec::new();
    gz.take(MAX_UNCOMPRESSED_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|e| StudioError(format!("invalid or corrupt theme bundle archive: {e}")))?;
    if raw.len() as u64 > MAX_UNCOMPRESSED_BYTES {
        return Err(StudioError(format!(
            "theme bundle exceeds the {} MiB uncompressed safety limit",
            MAX_UNCOMPRESSED_BYTES / (1024 * 1024)
        )));
    }

    let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut pos = 0usize;

    while pos + 512 <= raw.len() {
        let header = &raw[pos..pos + 512];
        pos += 512;
        if header.iter().all(|&b| b == 0) {
            break;
        }
        verify_ustar_checksum(header)?;

        let name = parse_ustar_name(header)?;
        let size = parse_ustar_octal(&header[124..136])?;
        let typeflag = header[156];

        match typeflag {
            b'5' => {
                // Allow only an explicit `wallpapers` directory entry with zero payload.
                let trimmed = name.trim_end_matches('/');
                if trimmed != "wallpapers" || size != 0 {
                    return Err(StudioError(format!(
                        "disallowed directory entry {name:?} in theme bundle"
                    )));
                }
                continue;
            }
            b'0' | b'\0' => {}
            other => {
                return Err(StudioError(format!(
                    "unsafe or unsupported archive entry type {:?} for {name:?} (only regular data and image files are allowed)",
                    other as char
                )));
            }
        }

        if entries.len() >= MAX_ENTRIES {
            return Err(StudioError(format!(
                "theme bundle contains too many files (max {MAX_ENTRIES})"
            )));
        }

        validate_archive_entry_path(&name)?;
        let limit = if name.starts_with("wallpapers/") {
            MAX_IMAGE_BYTES
        } else {
            MAX_TEXT_BYTES
        };
        if size > limit {
            return Err(StudioError(format!(
                "archive entry {name:?} is too large ({size} bytes; max {limit})"
            )));
        }

        let end = pos
            .checked_add(size)
            .ok_or_else(|| StudioError("archive entry size overflow".into()))?;
        if end > raw.len() {
            return Err(StudioError(format!(
                "archive entry {name:?} is truncated"
            )));
        }
        let payload = raw[pos..end].to_vec();
        let padded = (size + 511) & !511;
        pos = pos
            .checked_add(padded)
            .ok_or_else(|| StudioError("archive offset overflow".into()))?;

        if entries.insert(name.clone(), payload).is_some() {
            return Err(StudioError(format!(
                "duplicate archive entry {name:?} in theme bundle"
            )));
        }
    }

    Ok(entries)
}

fn verify_ustar_checksum(header: &[u8]) -> Result<(), StudioError> {
    let expected = parse_ustar_octal(&header[148..156])?;
    let mut actual: usize = 0;
    for (i, &b) in header.iter().enumerate() {
        actual += if (148..156).contains(&i) {
            b' ' as usize
        } else {
            b as usize
        };
    }
    if actual != expected {
        return Err(StudioError(
            "theme bundle archive header checksum mismatch".into(),
        ));
    }
    Ok(())
}

fn parse_ustar_name(header: &[u8]) -> Result<String, StudioError> {
    let raw_name = &header[..100];
    let name_len = raw_name.iter().position(|&b| b == 0).unwrap_or(raw_name.len());
    let name = std::str::from_utf8(&raw_name[..name_len])
        .map_err(|_| StudioError("archive entry path is not valid UTF-8".into()))?;

    let raw_prefix = &header[345..500];
    let prefix_len = raw_prefix
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(raw_prefix.len());
    if prefix_len > 0 {
        let prefix = std::str::from_utf8(&raw_prefix[..prefix_len])
            .map_err(|_| StudioError("archive entry prefix is not valid UTF-8".into()))?;
        Ok(format!("{prefix}/{name}"))
    } else {
        Ok(name.to_string())
    }
}

fn parse_ustar_octal(field: &[u8]) -> Result<usize, StudioError> {
    let text = std::str::from_utf8(field)
        .map_err(|_| StudioError("invalid octal header field in archive".into()))?
        .trim_matches(|c: char| c == '\0' || c == ' ');
    if text.is_empty() {
        return Ok(0);
    }
    usize::from_str_radix(text, 8)
        .map_err(|_| StudioError(format!("invalid octal number {text:?} in archive header")))
}

fn validate_archive_entry_path(name: &str) -> Result<(), StudioError> {
    if name.is_empty() || name.contains('\0') || name.contains('\\') || name.starts_with('/') {
        return Err(StudioError(format!(
            "unsafe archive path {name:?} rejected"
        )));
    }
    for comp in Path::new(name).components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(StudioError(format!(
                "unsafe archive path {name:?} rejected"
            )));
        }
    }
    if name == "manifest.toml" || name == "theme.toml" {
        return Ok(());
    }
    if let Some(rest) = name.strip_prefix("wallpapers/") {
        if rest.is_empty() || rest.contains('/') || rest.starts_with('.') {
            return Err(StudioError(format!(
                "unsafe wallpaper path {name:?} rejected"
            )));
        }
        let ext = Path::new(rest)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            return Err(StudioError(format!(
                "unsupported file type {name:?}: theme packages may contain only theme data and PNG, JPEG, or WebP wallpapers"
            )));
        }
        return Ok(());
    }
    Err(StudioError(format!(
        "disallowed file {name:?}: theme packages may contain only manifest.toml, theme.toml, and wallpapers/*"
    )))
}

fn validate_image_bytes(path: &Path, bytes: &[u8]) -> Result<(), StudioError> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(StudioError(format!(
            "{} exceeds the {} MiB image size limit",
            path.display(),
            MAX_IMAGE_BYTES / (1024 * 1024)
        )));
    }
    let fmt = image::guess_format(bytes).map_err(|_| {
        StudioError(format!(
            "{} is not a valid PNG, JPEG, or WebP image",
            path.display()
        ))
    })?;
    if !matches!(fmt, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP) {
        return Err(StudioError(format!(
            "{} has unsupported image format {fmt:?} (only PNG, JPEG, and WebP are allowed)",
            path.display()
        )));
    }
    image::load_from_memory_with_format(bytes, fmt).map_err(|e| {
        StudioError(format!(
            "{} could not be decoded as an image: {e}",
            path.display()
        ))
    })?;
    Ok(())
}

fn sanitize_bundle_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_start_matches('.');
    if cleaned.is_empty() || cleaned.len() > 80 {
        "wallpaper.png".to_string()
    } else {
        cleaned.to_string()
    }
}

fn ensure_bundle_extension(path: &Path) -> PathBuf {
    let has_ext = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(BUNDLE_EXTENSION));
    if has_ext {
        path.to_path_buf()
    } else {
        let mut s = path.as_os_str().to_os_string();
        s.push(".");
        s.push(BUNDLE_EXTENSION);
        PathBuf::from(s)
    }
}

fn clean_opt(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other(format!("{} has no parent directory", path.display())))?;
    fs::create_dir_all(parent)?;

    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("bundle");
    let tmp = parent.join(format!(".{name}.tmp.{}.{seq}", std::process::id()));

    let res = (|| -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}
