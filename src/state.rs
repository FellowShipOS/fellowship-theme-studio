//! Pure Theme Studio state machine: CLI parsing, draft editing, undo/redo
//! history, dirty tracking, shipped-theme copy-on-edit, asset staging, save,
//! apply/revert snapshots, and user theme management.
//!
//! Kept UI-independent so the complete editing workflow can be tested headlessly.

use std::path::{Path, PathBuf};

use fellowship_theme::{
    Collection, Colours, Mode, Rgb, Theme, ThemeOrigin, copy_wallpaper_asset, delete_user_theme_in,
    discover, duplicate_theme, find_by_id, rename_user_theme, save_user_theme, unique_user_id,
    wallpaper as wall,
};

use crate::{
    BaseRole, ContrastWarning, ExtractedPalette, GenerationRequest, LockConflict, PaletteLocks,
    StudioError, Variation, check_contrast, extract_from_path, fix_contrast, generate,
    parse_manual_palette,
};

const MAX_UNDO: usize = 100;

/// Startup action parsed from command-line arguments.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CliAction {
    #[default]
    OpenDefault,
    NewTheme,
    EditTheme(String),
    ImportBundle(PathBuf),
    Help,
}

/// Parse `fellowship-theme-studio` command-line arguments
/// (`--new`, `--edit <id>`, `--import <path>`, `<file.fellowship-theme>`, `--help`).
pub fn parse_cli_args<I, S>(args: I) -> Result<CliAction, StudioError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut it = args.into_iter();
    if let Some(raw) = it.next() {
        let arg = raw.as_ref();
        match arg {
            "--new" | "-n" => return Ok(CliAction::NewTheme),
            "--edit" | "-e" => {
                let id = it
                    .next()
                    .map(|s| s.as_ref().trim().to_string())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| StudioError("--edit requires a theme id".into()))?;
                return Ok(CliAction::EditTheme(id));
            }
            "--import" | "-i" => {
                let path = it
                    .next()
                    .map(|s| s.as_ref().trim().to_string())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| StudioError("--import requires a .fellowship-theme file path".into()))?;
                return Ok(CliAction::ImportBundle(PathBuf::from(path)));
            }
            "--help" | "-h" => return Ok(CliAction::Help),
            other if other.starts_with("--edit=") => {
                let id = other["--edit=".len()..].trim();
                if id.is_empty() {
                    return Err(StudioError("--edit requires a theme id".into()));
                }
                return Ok(CliAction::EditTheme(id.to_string()));
            }
            other if other.starts_with("--import=") => {
                let path = other["--import=".len()..].trim();
                if path.is_empty() {
                    return Err(StudioError(
                        "--import requires a .fellowship-theme file path".into(),
                    ));
                }
                return Ok(CliAction::ImportBundle(PathBuf::from(path)));
            }
            other if !other.starts_with('-')
                && Path::new(other)
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case(crate::BUNDLE_EXTENSION)) =>
            {
                return Ok(CliAction::ImportBundle(PathBuf::from(other)));
            }
            other => {
                return Err(StudioError(format!(
                    "unknown argument {other:?} (expected --new, --edit <id>, --import <file>, or --help)"
                )));
            }
        }
    }
    Ok(CliAction::OpenDefault)
}

/// Preview layout selector in the right-hand preview pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewMode {
    Light,
    Dark,
    #[default]
    Both,
}

/// Starting-point source tab on the left panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SourceTab {
    #[default]
    Image,
    Wallpaper,
    Palette,
}

/// What should happen after the user responds to an unsaved-changes prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingAction {
    CloseWindow,
    NewTheme,
    OpenTheme(String),
}

/// Snapshot captured before clicking Apply so the user can Revert in one click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollbackSnapshot {
    pub previous_theme_id: String,
    pub previous_wallpaper: wall::Choice,
}

/// Complete undoable state of the current editable theme draft.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftSnapshot {
    pub theme: Theme,
    pub locks: PaletteLocks,
    pub variation: Variation,
    pub source_colors: Vec<Rgb>,
    pub preferred_accent: Option<Rgb>,
    /// Full path to the wallpaper shown in preview for each mode (may point to
    /// an external picture before Save copies it into the user theme folder).
    pub dark_wallpaper_path: Option<PathBuf>,
    pub light_wallpaper_path: Option<PathBuf>,
    /// Optional dedicated login and lock screen background artwork path
    /// (separate from desktop wallpapers; `None` falls back to the default
    /// Fellowship archway background).
    pub login_wallpaper_path: Option<PathBuf>,
}

/// Main editable document state for Theme Studio.
#[derive(Debug, Clone)]
pub struct StudioState {
    pub shipped_dir: PathBuf,
    pub user_dir: PathBuf,
    pub collection: Collection,
    pub draft: DraftSnapshot,
    /// Snapshot of the last saved state (or `None` for a brand-new unsaved draft
    /// that has not yet been written to disk).
    pub saved_snapshot: Option<DraftSnapshot>,
    /// True once the current draft has been saved at least once under `draft.theme.id`.
    pub persisted_on_disk: bool,
    /// Name of the shipped theme this draft was copied from, if any.
    pub copied_from_shipped: Option<String>,
    pub extracted: Option<ExtractedPalette>,
    pub source_image_path: Option<PathBuf>,
    pub manual_palette_input: String,
    pub conflicts: Vec<LockConflict>,
    pub undo_stack: Vec<DraftSnapshot>,
    pub redo_stack: Vec<DraftSnapshot>,
    pub edit_mode: Mode,
    pub preview_mode: PreviewMode,
    pub source_tab: SourceTab,
    pub rollback: Option<RollbackSnapshot>,
    /// When a custom wallpaper override is active in Settings and the theme has
    /// its own wallpaper, whether Apply should switch to the theme's wallpaper.
    pub clear_wallpaper_override_on_apply: bool,
    pub pending_action: Option<PendingAction>,
    pub last_coalesce_key: Option<String>,
}

impl StudioState {
    /// Initialize Studio against explicit shipped and user theme directories.
    pub fn new(shipped_dir: PathBuf, user_dir: PathBuf, action: CliAction) -> Self {
        let collection = discover(&shipped_dir, Some(&user_dir));
        let mut state = Self {
            shipped_dir,
            user_dir,
            collection,
            draft: default_blank_draft("custom-theme", "Custom Theme"),
            saved_snapshot: None,
            persisted_on_disk: false,
            copied_from_shipped: None,
            extracted: None,
            source_image_path: None,
            manual_palette_input: "#192B3B, #9AC8E7, #E9F3FA".to_string(),
            conflicts: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            edit_mode: Mode::Dark,
            preview_mode: PreviewMode::Both,
            source_tab: SourceTab::Image,
            rollback: None,
            clear_wallpaper_override_on_apply: false,
            pending_action: None,
            last_coalesce_key: None,
        };

        match action {
            CliAction::NewTheme
            | CliAction::OpenDefault
            | CliAction::Help
            | CliAction::ImportBundle(_) => {
                state.start_new_theme();
            }
            CliAction::EditTheme(id) => {
                if state.load_theme_for_edit(&id).is_err() {
                    state.start_new_theme();
                }
            }
        }

        state
    }

    /// Reload the discovered shipped + user theme collection from disk.
    pub fn refresh_collection(&mut self) {
        self.collection = discover(&self.shipped_dir, Some(&self.user_dir));
    }

    /// Whether the current draft differs from what was last saved (or has edits
    /// on a newly started draft).
    pub fn is_dirty(&self) -> bool {
        match &self.saved_snapshot {
            Some(saved) => saved != &self.draft,
            None => true,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Current readability warnings on the draft theme (`Theme::problems()`).
    pub fn contrast_warnings(&self) -> Vec<ContrastWarning> {
        check_contrast(&self.draft.theme)
    }

    /// Resolved preview wallpaper path for `mode`, if any.
    pub fn preview_wallpaper(&self, mode: Mode) -> Option<&Path> {
        match mode {
            Mode::Dark => self.draft.dark_wallpaper_path.as_deref(),
            Mode::Light => self.draft.light_wallpaper_path.as_deref(),
        }
    }

    /// Resolved login/lock screen background artwork path, if a custom one is set.
    pub fn preview_login_wallpaper(&self) -> Option<&Path> {
        self.draft.login_wallpaper_path.as_deref()
    }

    /// Start a fresh generated theme draft without touching disk.
    pub fn start_new_theme(&mut self) {
        let id = unique_user_id("custom-theme", &self.shipped_dir, &self.user_dir);
        let name = if id == "custom-theme" {
            "Custom Theme".to_string()
        } else {
            format!("Custom Theme {}", id.trim_start_matches("custom-theme-"))
        };
        let draft = default_blank_draft(&id, &name);
        self.draft = draft.clone();
        // A fresh untouched draft isn't dirty until the user edits or generates something.
        self.saved_snapshot = Some(draft);
        self.persisted_on_disk = false;
        self.copied_from_shipped = None;
        self.extracted = None;
        self.source_image_path = None;
        self.conflicts.clear();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.pending_action = None;
        self.last_coalesce_key = None;
    }

    /// Open a shipped or user theme for editing.
    ///
    /// Editing a shipped theme always forks into a personal copy draft with a
    /// new unique user ID; the shipped theme stays read-only and untouched.
    pub fn load_theme_for_edit(&mut self, id: &str) -> Result<Option<String>, StudioError> {
        let loaded = find_by_id(id, &self.shipped_dir, Some(&self.user_dir))
            .map_err(|e| StudioError(e.0))?;
        let dark_wall = loaded.wallpaper(Mode::Dark).filter(|p| p.is_file());
        let light_wall = loaded.wallpaper(Mode::Light).filter(|p| p.is_file());
        let login_wall = loaded.login_wallpaper().filter(|p| p.is_file());
        let source_colors = vec![
            loaded.dark().window,
            loaded.dark().panel,
            loaded.dark().accent,
            loaded.light().accent,
        ];

        let (theme, persisted, copied_from, notice) = if loaded.is_shipped() {
            let new_name = format!("{} Copy", loaded.name);
            let new_id = unique_user_id(&new_name, &self.shipped_dir, &self.user_dir);
            let mut copy = loaded.clone();
            copy.id = new_id;
            copy.name = new_name;
            copy.order = 99;
            copy.origin = ThemeOrigin::User;
            (
                copy,
                false,
                Some(loaded.name.clone()),
                Some(format!(
                    "Editing a personal copy of {}. The shipped theme stays protected.",
                    loaded.name
                )),
            )
        } else {
            (loaded, true, None, None)
        };

        let snap = DraftSnapshot {
            preferred_accent: Some(theme.dark().accent),
            theme,
            locks: PaletteLocks::default(),
            variation: Variation::Balanced,
            source_colors,
            dark_wallpaper_path: dark_wall,
            light_wallpaper_path: light_wall,
            login_wallpaper_path: login_wall,
        };

        self.draft = snap.clone();
        self.saved_snapshot = if persisted { Some(snap) } else { None };
        self.persisted_on_disk = persisted;
        self.copied_from_shipped = copied_from;
        self.extracted = None;
        self.source_image_path = None;
        self.conflicts.clear();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.pending_action = None;
        self.last_coalesce_key = None;
        Ok(notice)
    }

    fn push_undo(&mut self, coalesce_key: Option<&str>) {
        if let Some(key) = coalesce_key
            && self.last_coalesce_key.as_deref() == Some(key)
            && !self.undo_stack.is_empty()
        {
            self.redo_stack.clear();
            return;
        }
        self.undo_stack.push(self.draft.clone());
        if self.undo_stack.len() > MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.last_coalesce_key = coalesce_key.map(str::to_string);
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(self.draft.clone());
        self.draft = prev;
        self.conflicts.clear();
        self.last_coalesce_key = None;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(self.draft.clone());
        self.draft = next;
        self.conflicts.clear();
        self.last_coalesce_key = None;
        true
    }

    /// Extract colours from a local image file and regenerate both modes.
    /// If `use_as_wallpaper` is true, also stage the image as both modes'
    /// wallpaper (copied into the theme's assets on Save).
    pub fn apply_source_image(
        &mut self,
        path: &Path,
        use_as_wallpaper: bool,
    ) -> Result<(), StudioError> {
        let extracted = extract_from_path(path)?;
        self.push_undo(None);
        self.source_image_path = Some(path.to_path_buf());
        self.draft.source_colors = extracted.source_colors();
        self.draft.preferred_accent = Some(extracted.suggested_accent);
        if use_as_wallpaper {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string);
            self.draft.dark_wallpaper_path = Some(path.to_path_buf());
            self.draft.light_wallpaper_path = Some(path.to_path_buf());
            let _ = self.draft.theme.set_mode_wallpaper(Mode::Dark, name.clone());
            let _ = self.draft.theme.set_mode_wallpaper(Mode::Light, name);
        }
        self.extracted = Some(extracted);
        self.regenerate_inner()
    }

    /// Parse a manually entered palette string and regenerate both modes.
    pub fn apply_manual_palette(&mut self, input: &str) -> Result<(), StudioError> {
        let colors = parse_manual_palette(input)?;
        self.push_undo(None);
        self.manual_palette_input = input.to_string();
        self.draft.source_colors = colors.clone();
        self.draft.preferred_accent = colors.first().copied();
        self.extracted = None;
        self.regenerate_inner()
    }

    /// Select one of the extracted or manual colours as the main accent and regenerate.
    pub fn select_accent(&mut self, accent: Rgb) -> Result<(), StudioError> {
        self.push_undo(None);
        self.draft.preferred_accent = Some(accent);
        if !self.draft.source_colors.contains(&accent) {
            self.draft.source_colors.push(accent);
        }
        self.regenerate_inner()
    }

    /// Change the generator variation (`Subtle`, `Balanced`, `Colorful`) and regenerate.
    pub fn set_variation(&mut self, variation: Variation) -> Result<(), StudioError> {
        if self.draft.variation == variation {
            return Ok(());
        }
        self.push_undo(None);
        self.draft.variation = variation;
        self.regenerate_inner()
    }

    /// Regenerate all unlocked colours from the current source palette, accent,
    /// variation, and locks.
    pub fn regenerate(&mut self) -> Result<(), StudioError> {
        self.push_undo(None);
        self.regenerate_inner()
    }

    fn regenerate_inner(&mut self) -> Result<(), StudioError> {
        let req = GenerationRequest {
            id: self.draft.theme.id.clone(),
            name: self.draft.theme.name.clone(),
            author: self.draft.theme.author.clone(),
            source_colors: self.draft.source_colors.clone(),
            preferred_accent: self.draft.preferred_accent,
            variation: self.draft.variation,
            locks: self.draft.locks.clone(),
            dark_wallpaper: self.draft.theme.dark().wallpaper.clone(),
            light_wallpaper: self.draft.theme.light().wallpaper.clone(),
        };
        let login_wall = self.draft.theme.login_wallpaper_name().map(str::to_string);
        let out = generate(&req)?;
        self.draft.theme = out.theme;
        if login_wall.is_some() {
            let _ = self.draft.theme.set_login_wallpaper(login_wall);
        }
        self.conflicts = out.conflicts;
        Ok(())
    }

    /// Run `fix_contrast` on the current draft, preserving all locked colours.
    pub fn fix_contrast_now(&mut self) -> Result<(), StudioError> {
        self.push_undo(None);
        let out = fix_contrast(&self.draft.theme, &self.draft.locks)?;
        self.draft.theme = out.theme;
        self.conflicts = out.conflicts;
        Ok(())
    }

    /// Update one of the four main colours for `mode`.
    pub fn set_base_color(
        &mut self,
        mode: Mode,
        role: BaseRole,
        rgb: Rgb,
        coalesce: bool,
    ) {
        let current = match role {
            BaseRole::Window => self.draft.theme.mode_palette(mode).window,
            BaseRole::Panel => self.draft.theme.mode_palette(mode).panel,
            BaseRole::Text => self.draft.theme.mode_palette(mode).text,
            BaseRole::Accent => self.draft.theme.mode_palette(mode).accent,
        };
        if current == rgb {
            return;
        }
        let key = format!("base-{mode}-{}", role.key());
        self.push_undo(coalesce.then_some(key.as_str()));
        let pal = self.draft.theme.mode_palette_mut(mode);
        match role {
            BaseRole::Window => pal.window = rgb,
            BaseRole::Panel => pal.panel = rgb,
            BaseRole::Text => pal.text = rgb,
            BaseRole::Accent => pal.accent = rgb,
        }
        // Keep lock value synced if this role is currently locked.
        if self.draft.locks.mode(mode).is_base_locked(role) {
            self.draft.locks.lock_base(mode, role, rgb);
        }
        self.conflicts.clear();
    }

    /// Toggle lock on one of the four main colours for `mode`.
    pub fn toggle_base_lock(&mut self, mode: Mode, role: BaseRole) {
        self.push_undo(None);
        if self.draft.locks.mode(mode).is_base_locked(role) {
            self.draft.locks.unlock_base(mode, role);
        } else {
            let pal = self.draft.theme.mode_palette(mode);
            let rgb = match role {
                BaseRole::Window => pal.window,
                BaseRole::Panel => pal.panel,
                BaseRole::Text => pal.text,
                BaseRole::Accent => pal.accent,
            };
            self.draft.locks.lock_base(mode, role, rgb);
        }
    }

    /// Set a Fine-tune pin override for `slot` in `mode`.
    pub fn set_pin(
        &mut self,
        mode: Mode,
        slot: &str,
        rgb: Rgb,
        coalesce: bool,
    ) -> Result<(), StudioError> {
        if !Colours::is_valid_pin(slot) {
            return Err(StudioError(format!("{slot:?} is not a valid theme colour slot")));
        }
        let target_mode = if Colours::is_dark_only(slot) {
            Mode::Dark
        } else {
            mode
        };
        if self.draft.theme.mode_palette(target_mode).pinned.get(slot) == Some(&rgb) {
            return Ok(());
        }
        let key = format!("pin-{target_mode}-{slot}");
        self.push_undo(coalesce.then_some(key.as_str()));
        self.draft
            .theme
            .mode_palette_mut(target_mode)
            .pinned
            .insert(slot.to_string(), rgb);
        if self.draft.locks.mode(target_mode).is_pin_locked(slot) {
            self.draft.locks.lock_pin(target_mode, slot, rgb);
        }
        self.conflicts.clear();
        Ok(())
    }

    /// Clear a Fine-tune pin override so the slot returns to its derived value.
    pub fn clear_pin(&mut self, mode: Mode, slot: &str) {
        let target_mode = if Colours::is_dark_only(slot) {
            Mode::Dark
        } else {
            mode
        };
        let had_pin = self.draft.theme.mode_palette(target_mode).pinned.contains_key(slot);
        let had_lock = self.draft.locks.mode(target_mode).is_pin_locked(slot);
        if !had_pin && !had_lock {
            return;
        }
        self.push_undo(None);
        self.draft.theme.mode_palette_mut(target_mode).pinned.remove(slot);
        self.draft.locks.unlock_pin(target_mode, slot);
        self.conflicts.clear();
    }

    /// Toggle lock on a Fine-tune pin slot (pinning its current resolved colour
    /// when locking).
    pub fn toggle_pin_lock(&mut self, mode: Mode, slot: &str) {
        if !Colours::is_valid_pin(slot) {
            return;
        }
        let target_mode = if Colours::is_dark_only(slot) {
            Mode::Dark
        } else {
            mode
        };
        self.push_undo(None);
        if self.draft.locks.mode(target_mode).is_pin_locked(slot) {
            self.draft.locks.unlock_pin(target_mode, slot);
        } else {
            let resolved = resolved_slot(&self.draft.theme.colours(target_mode), slot);
            if let Some(rgb) = resolved {
                self.draft
                    .theme
                    .mode_palette_mut(target_mode)
                    .pinned
                    .insert(slot.to_string(), rgb);
                self.draft.locks.lock_pin(target_mode, slot, rgb);
            }
        }
    }

    /// Stage a wallpaper file for one mode (copied into the theme's assets on Save),
    /// or `None` for a solid desktop colour.
    pub fn set_mode_wallpaper(&mut self, mode: Mode, path: Option<PathBuf>) {
        self.push_undo(None);
        let filename = path
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_string);
        match mode {
            Mode::Dark => self.draft.dark_wallpaper_path = path,
            Mode::Light => self.draft.light_wallpaper_path = path,
        }
        let _ = self.draft.theme.set_mode_wallpaper(mode, filename);
    }

    /// Stage a dedicated login and lock screen background image (copied into
    /// the theme's assets on Save), or `None` to fall back to the default
    /// Fellowship archway background.
    pub fn set_login_wallpaper(&mut self, path: Option<PathBuf>) {
        self.push_undo(None);
        let filename = path
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_string);
        self.draft.login_wallpaper_path = path;
        let _ = self.draft.theme.set_login_wallpaper(filename);
    }

    /// Update the display name (and, while unsaved for the first time, update
    /// the draft's slug ID to match while avoiding reserved/existing IDs).
    pub fn set_name(&mut self, name: String) {
        if self.draft.theme.name == name {
            return;
        }
        self.push_undo(Some("name"));
        self.draft.theme.name = name.clone();
        if !self.persisted_on_disk && !name.trim().is_empty() {
            self.draft.theme.id = unique_user_id(&name, &self.shipped_dir, &self.user_dir);
        }
    }

    /// Update optional author metadata.
    pub fn set_author(&mut self, author: String) {
        let next = (!author.trim().is_empty()).then_some(author);
        if self.draft.theme.author == next {
            return;
        }
        self.push_undo(Some("author"));
        self.draft.theme.author = next;
    }

    /// Save the current draft into the user collection atomically, copying any
    /// staged wallpaper pictures into `<user_dir>/<id>/wallpapers/`.
    ///
    /// Leaves the active desktop appearance completely untouched until Apply.
    pub fn save_draft(&mut self) -> Result<Theme, StudioError> {
        let trimmed_name = self.draft.theme.name.trim().to_string();
        if trimmed_name.is_empty() {
            return Err(StudioError("Enter a theme name before saving.".into()));
        }

        // Guarantee a valid non-reserved ID for new drafts.
        if !self.persisted_on_disk {
            let reserved = fellowship_theme::reserved_shipped_ids(&self.shipped_dir);
            if reserved.contains(&self.draft.theme.id) {
                self.draft.theme.id =
                    unique_user_id(&trimmed_name, &self.shipped_dir, &self.user_dir);
            }
        }

        let target_dir = self.user_dir.join(&self.draft.theme.id);

        // Copy staged wallpapers into `<user_dir>/<id>/wallpapers/` so they travel with the theme.
        let mut dark_copied: Option<String> = None;
        if let Some(src) = self.draft.dark_wallpaper_path.clone() {
            let copied = copy_wallpaper_asset(&src, &target_dir, &[])
                .map_err(|e| StudioError(e.0))?;
            self.draft
                .theme
                .set_mode_wallpaper(Mode::Dark, Some(copied.clone()))
                .map_err(|e| StudioError(e.0))?;
            dark_copied = Some(copied);
        } else {
            self.draft
                .theme
                .set_mode_wallpaper(Mode::Dark, None)
                .map_err(|e| StudioError(e.0))?;
        }

        let mut light_copied: Option<String> = None;
        if let Some(src) = self.draft.light_wallpaper_path.clone() {
            let preserve: Vec<&str> = dark_copied.as_deref().into_iter().collect();
            let copied = copy_wallpaper_asset(&src, &target_dir, &preserve)
                .map_err(|e| StudioError(e.0))?;
            self.draft
                .theme
                .set_mode_wallpaper(Mode::Light, Some(copied.clone()))
                .map_err(|e| StudioError(e.0))?;
            light_copied = Some(copied);
        } else {
            self.draft
                .theme
                .set_mode_wallpaper(Mode::Light, None)
                .map_err(|e| StudioError(e.0))?;
        }

        if let Some(src) = self.draft.login_wallpaper_path.clone() {
            let preserve: Vec<&str> = [dark_copied.as_deref(), light_copied.as_deref()]
                .into_iter()
                .flatten()
                .collect();
            let copied = copy_wallpaper_asset(&src, &target_dir, &preserve)
                .map_err(|e| StudioError(e.0))?;
            self.draft
                .theme
                .set_login_wallpaper(Some(copied))
                .map_err(|e| StudioError(e.0))?;
        } else {
            self.draft
                .theme
                .set_login_wallpaper(None)
                .map_err(|e| StudioError(e.0))?;
        }

        let saved = save_user_theme(&self.draft.theme, &self.user_dir, &self.shipped_dir)
            .map_err(|e| StudioError(e.0))?;

        self.draft.dark_wallpaper_path = saved.wallpaper(Mode::Dark);
        self.draft.light_wallpaper_path = saved.wallpaper(Mode::Light);
        self.draft.login_wallpaper_path = saved.login_wallpaper();
        self.draft.theme = saved.clone();
        self.saved_snapshot = Some(self.draft.clone());
        self.persisted_on_disk = true;
        self.copied_from_shipped = None;
        self.last_coalesce_key = None;
        self.refresh_collection();
        Ok(saved)
    }

    /// Rename an existing user theme in the collection (preserving its stable ID).
    pub fn rename_in_collection(&mut self, id: &str, new_name: &str) -> Result<Theme, StudioError> {
        let renamed = rename_user_theme(id, new_name, &self.user_dir, &self.shipped_dir)
            .map_err(|e| StudioError(e.0))?;
        if self.persisted_on_disk && self.draft.theme.id == id {
            self.draft.theme.name = renamed.name.clone();
            if let Some(saved) = &mut self.saved_snapshot {
                saved.theme.name = renamed.name.clone();
            }
        }
        self.refresh_collection();
        Ok(renamed)
    }

    /// Duplicate a shipped or user theme into the user collection.
    pub fn duplicate_in_collection(&mut self, source_id: &str) -> Result<Theme, StudioError> {
        let source = find_by_id(source_id, &self.shipped_dir, Some(&self.user_dir))
            .map_err(|e| StudioError(e.0))?;
        let new_name = format!("{} Copy", source.name);
        let copy = duplicate_theme(source_id, None, &new_name, &self.shipped_dir, &self.user_dir)
            .map_err(|e| StudioError(e.0))?;
        self.refresh_collection();
        Ok(copy)
    }

    /// Delete a user theme. If it was the active theme, switches `choice_file`
    /// back to `fellowship` and bumps `revision_file`.
    pub fn delete_in_collection(
        &mut self,
        id: &str,
        choice_file: Option<&Path>,
        revision_file: Option<&Path>,
    ) -> Result<fellowship_theme::DeleteOutcome, StudioError> {
        let outcome = delete_user_theme_in(
            id,
            &self.shipped_dir,
            &self.user_dir,
            choice_file,
            revision_file,
        )
        .map_err(|e| StudioError(e.0))?;
        self.refresh_collection();
        if self.persisted_on_disk && self.draft.theme.id == id {
            self.start_new_theme();
        }
        Ok(outcome)
    }
}

/// Look up any named slot in resolved [`Colours`].
pub fn resolved_slot(c: &Colours, slot: &str) -> Option<Rgb> {
    c.named().into_iter().find(|(n, _)| *n == slot).map(|(_, rgb)| rgb)
}

fn default_blank_draft(id: &str, name: &str) -> DraftSnapshot {
    let source = vec![Rgb(0x19, 0x2B, 0x3B), Rgb(0x9A, 0xC8, 0xE7), Rgb(0xE9, 0xF3, 0xFA)];
    let req = GenerationRequest {
        id: id.to_string(),
        name: name.to_string(),
        author: None,
        source_colors: source.clone(),
        preferred_accent: Some(Rgb(0x9A, 0xC8, 0xE7)),
        variation: Variation::Balanced,
        locks: PaletteLocks::default(),
        dark_wallpaper: None,
        light_wallpaper: None,
    };
    let out = generate(&req).expect("default seed palette always generates cleanly");
    DraftSnapshot {
        theme: out.theme,
        locks: PaletteLocks::default(),
        variation: Variation::Balanced,
        source_colors: source,
        preferred_accent: Some(Rgb(0x9A, 0xC8, 0xE7)),
        dark_wallpaper_path: None,
        light_wallpaper_path: None,
        login_wallpaper_path: None,
    }
}
