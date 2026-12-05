//! Fellowship Theme Studio: standalone desktop app for creating, refining,
//! previewing, saving, and applying coordinated light and dark FellowshipOS themes.

mod control;
mod preview;
mod style;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use fellowship_theme::fonts::px;
use fellowship_theme::{Colours, Mode, Rgb, fonts, icons, wallpaper as wall};
use fellowship_theme_studio::oklch::Oklch;
use fellowship_theme_studio::{
    BUNDLE_EXTENSION, BaseRole, BundlePreview, CliAction, ColorSlot, ExportResources,
    ImportConflict, ImportResolution, PendingAction, PreviewMode, RollbackSnapshot, SourceTab,
    StudioState, Variation, export_bundle, inspect_bundle, install_bundle, parse_cli_args,
    resolved_slot,
};
use iced::keyboard;
use fellowship_focus::{button, text_input};
use iced::widget::{
    checkbox, column, container, image, row, scrollable, slider, space, text,
};
use iced::{Alignment, ContentFit, Element, Font, Length, Size, Subscription, Task, Theme, window};

const FINE_TUNE_COMMON: [&str; 9] = [
    "desktop",
    "surface-sunk",
    "raised",
    "border",
    "muted",
    "accent-text",
    "good",
    "warning",
    "bad",
];

const FINE_TUNE_DARK_ONLY: [&str; 9] = [
    "bar",
    "bar-text",
    "bar-muted",
    "bar-border",
    "bar-hover",
    "bar-pressed",
    "bar-accent",
    "tile-top",
    "tile-bottom",
];

#[derive(Debug, Clone)]
enum Message {
    // Window & global shortcuts
    WindowResized(Size),
    CloseRequested(window::Id),
    Tick,
    KeyPressed(keyboard::Key, keyboard::Modifiers),

    // Top bar & theme collection
    ToggleCollection,
    RequestNewTheme,
    RequestOpenTheme(String),
    DuplicateTheme(String),
    StartRename(String, String),
    RenameInput(String),
    ConfirmRename,
    CancelRename,
    AskDelete(String),
    ConfirmDelete(String),
    CancelDelete,
    Undo,
    Redo,
    Save,
    Apply,
    ApplyDone(Result<String, String>),
    Revert,
    RevertDone(Result<String, String>),
    ToggleClearWallpaperOverride(bool),

    // Unsaved changes guard
    PendingSaveAndContinue,
    PendingDiscardAndContinue,
    PendingCancel,

    // Starting point (Area 1)
    SelectSourceTab(SourceTab),
    PickSourceImage,
    SourceImagePicked(Result<Option<PathBuf>, String>),
    ToggleUseSourceAsWallpaper(bool),
    PickExistingWallpaper(PathBuf),
    ManualPaletteInput(String),
    ApplyManualPalette,
    SelectAccent(Rgb),
    SelectVariation(Variation),
    Regenerate,
    NameChanged(String),
    AuthorChanged(String),

    // Editor (Area 2)
    SelectEditMode(Mode),
    SelectActiveSlot(Option<ColorSlot>),
    BaseHexInput(BaseRole, String),
    ToggleBaseLock(BaseRole),
    SliderL(f32),
    SliderC(f32),
    SliderH(f32),
    PickModeWallpaper(Mode),
    ModeWallpaperPicked(Mode, Result<Option<PathBuf>, String>),
    ClearModeWallpaper(Mode),
    PickLoginWallpaper,
    LoginWallpaperPicked(Result<Option<PathBuf>, String>),
    ClearLoginWallpaper,
    FixContrast,
    ToggleFineTune,
    PinHexInput(String, String),
    TogglePinLock(String),
    ClearPin(String),

    // Preview (Area 3)
    SelectPreviewMode(PreviewMode),

    // Portable packages (Export / Import preview)
    ExportBundle,
    ExportPathPicked(Result<Option<PathBuf>, String>),
    ImportBundle,
    ImportPathPicked(Result<Option<PathBuf>, String>),
    ConfirmImport(ImportResolution),
    CancelImport,
}

struct Banner {
    tone: style::BannerTone,
    text: String,
}

struct App {
    state: StudioState,
    window_width: f32,
    window_id: Option<window::Id>,
    show_collection: bool,
    show_fine_tune: bool,
    use_source_as_wallpaper: bool,
    active_slot: Option<ColorSlot>,
    /// Live text-input buffers keyed by `"dark:window"`, `"light:muted"`, etc.
    hex_inputs: BTreeMap<String, String>,
    renaming: Option<(String, String)>,
    confirm_delete: Option<String>,
    banner: Option<Banner>,
    /// Existing shipped & user wallpapers available in the "Wallpaper" starting tab.
    existing_wallpapers: Vec<(String, PathBuf)>,
    /// Active in-memory import preview (shown before installing a `.fellowship-theme`).
    import_preview: Option<BundlePreview>,
}

impl App {
    fn boot(action: CliAction) -> (Self, Task<Message>) {
        let shipped = fellowship_theme::themes_dir();
        let user = fellowship_theme::user_themes_dir()
            .unwrap_or_else(|| PathBuf::from("/tmp/fellowship-themes"));

        let mut banner = None;
        let mut import_preview = None;
        let mut state = StudioState::new(shipped.clone(), user.clone(), CliAction::NewTheme);
        match action {
            CliAction::EditTheme(ref id) => match state.load_theme_for_edit(id) {
                Ok(Some(text)) => banner = Some(Banner { tone: style::BannerTone::Info, text }),
                Ok(None) => {}
                Err(e) => {
                    banner = Some(Banner {
                        tone: style::BannerTone::Bad,
                        text: format!("Could not open theme {id:?}: {e}"),
                    });
                }
            },
            CliAction::ImportBundle(ref path) => match inspect_bundle(path, &shipped, &user) {
                Ok(preview) => import_preview = Some(preview),
                Err(e) => {
                    banner = Some(Banner {
                        tone: style::BannerTone::Bad,
                        text: format!("Could not open theme package: {e}"),
                    });
                }
            },
            CliAction::NewTheme | CliAction::OpenDefault | CliAction::Help => {}
        }

        let existing_wallpapers = collect_existing_wallpapers(&state);
        let mut app = Self {
            state,
            window_width: 1320.0,
            window_id: None,
            show_collection: false,
            show_fine_tune: false,
            use_source_as_wallpaper: true,
            active_slot: Some(ColorSlot::Base(BaseRole::Accent)),
            hex_inputs: BTreeMap::new(),
            renaming: None,
            confirm_delete: None,
            banner,
            existing_wallpapers,
            import_preview,
        };
        app.sync_hex_inputs();
        (app, window::oldest().map(|_| Message::Tick))
    }

    fn title(&self) -> String {
        let dirty = if self.state.is_dirty() { " •" } else { "" };
        format!("Theme Studio — {}{dirty}", self.state.draft.theme.name)
    }

    fn theme(&self) -> Theme {
        style::app_theme()
    }

    fn hex_key(mode: Mode, slot: &str) -> String {
        format!("{mode}:{slot}")
    }

    fn sync_hex_inputs(&mut self) {
        self.hex_inputs.clear();
        for mode in [Mode::Dark, Mode::Light] {
            let pal = self.state.draft.theme.mode_palette(mode);
            self.hex_inputs.insert(Self::hex_key(mode, "window"), pal.window.hex());
            self.hex_inputs.insert(Self::hex_key(mode, "panel"), pal.panel.hex());
            self.hex_inputs.insert(Self::hex_key(mode, "text"), pal.text.hex());
            self.hex_inputs.insert(Self::hex_key(mode, "accent"), pal.accent.hex());

            let resolved = self.state.draft.theme.colours(mode);
            for (name, rgb) in resolved.named() {
                self.hex_inputs.insert(Self::hex_key(mode, name), rgb.hex());
            }
        }
    }

    fn active_slot_rgb(&self) -> Option<Rgb> {
        let slot = self.active_slot.as_ref()?;
        let mode = self.state.edit_mode;
        match slot {
            ColorSlot::Base(role) => {
                let pal = self.state.draft.theme.mode_palette(mode);
                Some(match role {
                    BaseRole::Window => pal.window,
                    BaseRole::Panel => pal.panel,
                    BaseRole::Text => pal.text,
                    BaseRole::Accent => pal.accent,
                })
            }
            ColorSlot::Pin(name) => {
                let eff_mode = if Colours::is_dark_only(name) {
                    Mode::Dark
                } else {
                    mode
                };
                resolved_slot(&self.state.draft.theme.colours(eff_mode), name)
            }
        }
    }

    fn set_active_slot_rgb(&mut self, rgb: Rgb, coalesce: bool) {
        let Some(slot) = self.active_slot.clone() else {
            return;
        };
        let mode = self.state.edit_mode;
        match slot {
            ColorSlot::Base(role) => {
                self.state.set_base_color(mode, role, rgb, coalesce);
            }
            ColorSlot::Pin(name) => {
                let _ = self.state.set_pin(mode, &name, rgb, coalesce);
            }
        }
        self.sync_hex_inputs();
    }

    fn execute_pending(&mut self, action: PendingAction) -> Task<Message> {
        match action {
            PendingAction::CloseWindow => {
                if let Some(id) = self.window_id {
                    window::close(id)
                } else {
                    iced::exit()
                }
            }
            PendingAction::NewTheme => {
                self.state.start_new_theme();
                self.sync_hex_inputs();
                self.banner = Some(Banner {
                    tone: style::BannerTone::Info,
                    text: "Started a new theme draft.".into(),
                });
                Task::none()
            }
            PendingAction::OpenTheme(id) => match self.state.load_theme_for_edit(&id) {
                Ok(notice) => {
                    self.sync_hex_inputs();
                    self.show_collection = false;
                    self.banner = notice.map(|text| Banner {
                        tone: style::BannerTone::Info,
                        text,
                    });
                    Task::none()
                }
                Err(e) => {
                    self.banner = Some(Banner {
                        tone: style::BannerTone::Bad,
                        text: format!("Couldn't open theme: {e}"),
                    });
                    Task::none()
                }
            },
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WindowResized(size) => {
                self.window_width = size.width;
                Task::none()
            }
            Message::CloseRequested(id) => {
                self.window_id = Some(id);
                if self.state.is_dirty() {
                    self.state.pending_action = Some(PendingAction::CloseWindow);
                    Task::none()
                } else {
                    window::close(id)
                }
            }
            Message::Tick => {
                if fellowship_theme::choices_changed() {
                    let _ = fellowship_theme::reload();
                }
                Task::none()
            }
            Message::KeyPressed(key, mods) => {
                if key == keyboard::Key::Named(keyboard::key::Named::Tab) && !mods.control() && !mods.alt() {
                    return if mods.shift() {
                        fellowship_focus::previous()
                    } else {
                        fellowship_focus::next()
                    };
                }
                if mods.control() {
                    match key.as_ref() {
                        keyboard::Key::Character("z") | keyboard::Key::Character("Z") => {
                            if mods.shift() {
                                return self.update(Message::Redo);
                            } else {
                                return self.update(Message::Undo);
                            }
                        }
                        keyboard::Key::Character("y") | keyboard::Key::Character("Y") => {
                            return self.update(Message::Redo);
                        }
                        keyboard::Key::Character("s") | keyboard::Key::Character("S") => {
                            return self.update(Message::Save);
                        }
                        _ => {}
                    }
                }
                Task::none()
            }

            // ---- Collection & Lifecycle ------------------------------------
            Message::ToggleCollection => {
                self.show_collection = !self.show_collection;
                if self.show_collection {
                    self.state.refresh_collection();
                    self.existing_wallpapers = collect_existing_wallpapers(&self.state);
                }
                Task::none()
            }
            Message::RequestNewTheme => {
                if self.state.is_dirty() {
                    self.state.pending_action = Some(PendingAction::NewTheme);
                    Task::none()
                } else {
                    self.execute_pending(PendingAction::NewTheme)
                }
            }
            Message::RequestOpenTheme(id) => {
                if self.state.is_dirty() {
                    self.state.pending_action = Some(PendingAction::OpenTheme(id));
                    Task::none()
                } else {
                    self.execute_pending(PendingAction::OpenTheme(id))
                }
            }
            Message::DuplicateTheme(id) => match self.state.duplicate_in_collection(&id) {
                Ok(copy) => {
                    self.existing_wallpapers = collect_existing_wallpapers(&self.state);
                    self.banner = Some(Banner {
                        tone: style::BannerTone::Good,
                        text: format!("Duplicated as \"{}\" ({}).", copy.name, copy.id),
                    });
                    Task::none()
                }
                Err(e) => {
                    self.banner = Some(Banner {
                        tone: style::BannerTone::Bad,
                        text: format!("Couldn't duplicate theme: {e}"),
                    });
                    Task::none()
                }
            },
            Message::StartRename(id, current_name) => {
                self.renaming = Some((id, current_name));
                Task::none()
            }
            Message::RenameInput(val) => {
                if let Some((_, name)) = &mut self.renaming {
                    *name = val;
                }
                Task::none()
            }
            Message::ConfirmRename => {
                if let Some((id, new_name)) = self.renaming.take() {
                    match self.state.rename_in_collection(&id, &new_name) {
                        Ok(t) => {
                            self.banner = Some(Banner {
                                tone: style::BannerTone::Good,
                                text: format!("Renamed to \"{}\".", t.name),
                            });
                        }
                        Err(e) => {
                            self.banner = Some(Banner {
                                tone: style::BannerTone::Bad,
                                text: format!("Couldn't rename theme: {e}"),
                            });
                        }
                    }
                }
                Task::none()
            }
            Message::CancelRename => {
                self.renaming = None;
                Task::none()
            }
            Message::AskDelete(id) => {
                self.confirm_delete = Some(id);
                Task::none()
            }
            Message::CancelDelete => {
                self.confirm_delete = None;
                Task::none()
            }
            Message::ConfirmDelete(id) => {
                self.confirm_delete = None;
                let cf = fellowship_theme::choice_file();
                let rf = fellowship_theme::revision_file();
                match self
                    .state
                    .delete_in_collection(&id, cf.as_deref(), rf.as_deref())
                {
                    Ok(outcome) => {
                        self.sync_hex_inputs();
                        self.existing_wallpapers = collect_existing_wallpapers(&self.state);
                        if outcome.fell_back_to_fellowship {
                            self.banner = Some(Banner {
                                tone: style::BannerTone::Info,
                                text: format!(
                                    "Deleted \"{id}\". Because it was active, the desktop switched back to Fellowship."
                                ),
                            });
                            return Task::perform(control::reload_theme(), |r| {
                                Message::ApplyDone(r.map(|()| {
                                    "Deleted active theme and switched back to Fellowship.".into()
                                }))
                            });
                        }
                        self.banner = Some(Banner {
                            tone: style::BannerTone::Good,
                            text: format!("Deleted theme \"{id}\"."),
                        });
                        Task::none()
                    }
                    Err(e) => {
                        self.banner = Some(Banner {
                            tone: style::BannerTone::Bad,
                            text: format!("Couldn't delete theme: {e}"),
                        });
                        Task::none()
                    }
                }
            }

            // ---- Undo / Redo / Save / Apply / Revert -----------------------
            Message::Undo => {
                if self.state.undo() {
                    self.sync_hex_inputs();
                }
                Task::none()
            }
            Message::Redo => {
                if self.state.redo() {
                    self.sync_hex_inputs();
                }
                Task::none()
            }
            Message::Save => match self.state.save_draft() {
                Ok(saved) => {
                    self.sync_hex_inputs();
                    self.existing_wallpapers = collect_existing_wallpapers(&self.state);
                    let warnings = self.state.contrast_warnings().len();
                    let note = if warnings > 0 {
                        format!(
                            "Saved \"{}\" to your collection ({warnings} contrast warning{}). The active desktop was left unchanged until Apply.",
                            saved.name,
                            if warnings == 1 { "" } else { "s" }
                        )
                    } else {
                        format!(
                            "Saved \"{}\" to your collection. The active desktop stays unchanged until Apply.",
                            saved.name
                        )
                    };
                    self.banner = Some(Banner {
                        tone: if warnings > 0 {
                            style::BannerTone::Warning
                        } else {
                            style::BannerTone::Good
                        },
                        text: note,
                    });
                    Task::none()
                }
                Err(e) => {
                    self.banner = Some(Banner {
                        tone: style::BannerTone::Bad,
                        text: format!("Couldn't save theme: {e}"),
                    });
                    Task::none()
                }
            },
            Message::ToggleClearWallpaperOverride(v) => {
                self.state.clear_wallpaper_override_on_apply = v;
                Task::none()
            }
            Message::Apply => {
                // Capture rollback snapshot before the first apply (or when applying a new theme).
                let current_id = fellowship_theme::chosen_id();
                let current_wall = wall::saved();
                if self.state.rollback.is_none()
                    || current_id != self.state.draft.theme.id
                {
                    self.state.rollback = Some(RollbackSnapshot {
                        previous_theme_id: current_id,
                        previous_wallpaper: current_wall.clone(),
                    });
                }

                // Save unsaved edits into the user collection before applying.
                let saved = if !self.state.persisted_on_disk || self.state.is_dirty() {
                    match self.state.save_draft() {
                        Ok(t) => {
                            self.sync_hex_inputs();
                            self.existing_wallpapers = collect_existing_wallpapers(&self.state);
                            t
                        }
                        Err(e) => {
                            self.banner = Some(Banner {
                                tone: style::BannerTone::Bad,
                                text: format!("Couldn't save before applying: {e}"),
                            });
                            return Task::none();
                        }
                    }
                } else {
                    self.state.draft.theme.clone()
                };

                // Explicitly handle an existing custom wallpaper override if requested.
                if self.state.clear_wallpaper_override_on_apply
                    && current_wall.usable_picture().is_some()
                {
                    let cleared = wall::Choice { picture: None, fit: current_wall.fit };
                    if let Err(e) = control::write_wallpaper_choice(&cleared) {
                        self.banner = Some(Banner {
                            tone: style::BannerTone::Bad,
                            text: e,
                        });
                        return Task::none();
                    }
                }

                if let Err(e) = fellowship_theme::apply_choice(&saved.id) {
                    self.banner = Some(Banner {
                        tone: style::BannerTone::Bad,
                        text: format!("Couldn't apply theme: {e}"),
                    });
                    return Task::none();
                }

                let name = saved.name.clone();
                let warn_count = self.state.contrast_warnings().len();
                let wall_note = if !self.state.clear_wallpaper_override_on_apply
                    && current_wall.usable_picture().is_some()
                    && (saved.wallpaper(Mode::Dark).is_some() || saved.wallpaper(Mode::Light).is_some())
                {
                    " Your custom wallpaper override in Settings was kept."
                } else {
                    ""
                };
                let msg = if warn_count > 0 {
                    format!(
                        "Applied \"{name}\" ({warn_count} contrast warning{}).{wall_note} Some apps that style themselves catch up when reopened.",
                        if warn_count == 1 { "" } else { "s" }
                    )
                } else {
                    format!(
                        "Applied \"{name}\".{wall_note} Some apps that style themselves catch up when reopened."
                    )
                };
                Task::perform(control::reload_theme(), move |r| {
                    Message::ApplyDone(r.map(|()| msg))
                })
            }
            Message::ApplyDone(result) => {
                let _ = fellowship_theme::reload();
                self.banner = Some(match result {
                    Ok(text) => Banner { tone: style::BannerTone::Good, text },
                    Err(text) => Banner { tone: style::BannerTone::Warning, text },
                });
                Task::none()
            }
            Message::Revert => {
                let Some(snap) = self.state.rollback.take() else {
                    return Task::none();
                };
                if let Err(e) = control::write_wallpaper_choice(&snap.previous_wallpaper) {
                    self.banner = Some(Banner { tone: style::BannerTone::Bad, text: e });
                    return Task::none();
                }
                if let Err(e) = fellowship_theme::apply_choice(&snap.previous_theme_id) {
                    // Fallback to fellowship if the previous theme was removed.
                    let _ = fellowship_theme::apply_choice("fellowship");
                    self.banner = Some(Banner {
                        tone: style::BannerTone::Warning,
                        text: format!(
                            "Previous theme \"{}\" wasn't available ({e}); restored Fellowship.",
                            snap.previous_theme_id
                        ),
                    });
                }
                let prev = snap.previous_theme_id;
                Task::perform(control::reload_theme(), move |r| {
                    Message::RevertDone(r.map(|()| format!("Restored previous theme \"{prev}\".")))
                })
            }
            Message::RevertDone(result) => {
                let _ = fellowship_theme::reload();
                self.banner = Some(match result {
                    Ok(text) => Banner { tone: style::BannerTone::Info, text },
                    Err(text) => Banner { tone: style::BannerTone::Warning, text },
                });
                Task::none()
            }

            // ---- Unsaved-changes guard -------------------------------------
            Message::PendingSaveAndContinue => {
                let Some(action) = self.state.pending_action.take() else {
                    return Task::none();
                };
                if let Err(e) = self.state.save_draft() {
                    self.banner = Some(Banner {
                        tone: style::BannerTone::Bad,
                        text: format!("Couldn't save before continuing: {e}"),
                    });
                    return Task::none();
                }
                self.execute_pending(action)
            }
            Message::PendingDiscardAndContinue => {
                let Some(action) = self.state.pending_action.take() else {
                    return Task::none();
                };
                self.execute_pending(action)
            }
            Message::PendingCancel => {
                self.state.pending_action = None;
                Task::none()
            }

            // ---- Starting point (Area 1) -----------------------------------
            Message::SelectSourceTab(tab) => {
                self.state.source_tab = tab;
                Task::none()
            }
            Message::PickSourceImage => Task::perform(
                control::choose_image("Choose a starting image"),
                Message::SourceImagePicked,
            ),
            Message::SourceImagePicked(Ok(None)) => Task::none(),
            Message::SourceImagePicked(Err(why)) => {
                self.banner = Some(Banner { tone: style::BannerTone::Bad, text: why });
                Task::none()
            }
            Message::SourceImagePicked(Ok(Some(path))) => {
                match self
                    .state
                    .apply_source_image(&path, self.use_source_as_wallpaper)
                {
                    Ok(()) => {
                        self.sync_hex_inputs();
                        self.banner = Some(Banner {
                            tone: style::BannerTone::Info,
                            text: format!(
                                "Extracted {} swatches from {}.",
                                self.state
                                    .extracted
                                    .as_ref()
                                    .map_or(0, |e| e.swatches.len()),
                                path.file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default()
                            ),
                        });
                    }
                    Err(e) => {
                        self.banner = Some(Banner {
                            tone: style::BannerTone::Bad,
                            text: e.0,
                        });
                    }
                }
                Task::none()
            }
            Message::ToggleUseSourceAsWallpaper(v) => {
                self.use_source_as_wallpaper = v;
                if let Some(path) = self.state.source_image_path.clone() {
                    if v {
                        self.state.set_mode_wallpaper(Mode::Dark, Some(path.clone()));
                        self.state.set_mode_wallpaper(Mode::Light, Some(path));
                    } else {
                        self.state.set_mode_wallpaper(Mode::Dark, None);
                        self.state.set_mode_wallpaper(Mode::Light, None);
                    }
                }
                Task::none()
            }
            Message::PickExistingWallpaper(path) => {
                match self
                    .state
                    .apply_source_image(&path, self.use_source_as_wallpaper)
                {
                    Ok(()) => {
                        self.sync_hex_inputs();
                        self.banner = Some(Banner {
                            tone: style::BannerTone::Info,
                            text: "Generated light and dark palettes from the selected wallpaper."
                                .into(),
                        });
                    }
                    Err(e) => {
                        self.banner = Some(Banner { tone: style::BannerTone::Bad, text: e.0 });
                    }
                }
                Task::none()
            }
            Message::ManualPaletteInput(text) => {
                self.state.manual_palette_input = text;
                Task::none()
            }
            Message::ApplyManualPalette => {
                let input = self.state.manual_palette_input.clone();
                match self.state.apply_manual_palette(&input) {
                    Ok(()) => {
                        self.sync_hex_inputs();
                        self.banner = Some(Banner {
                            tone: style::BannerTone::Info,
                            text: "Generated coordinated light and dark palettes.".into(),
                        });
                    }
                    Err(e) => {
                        self.banner = Some(Banner { tone: style::BannerTone::Bad, text: e.0 });
                    }
                }
                Task::none()
            }
            Message::SelectAccent(rgb) => {
                if let Err(e) = self.state.select_accent(rgb) {
                    self.banner = Some(Banner { tone: style::BannerTone::Bad, text: e.0 });
                } else {
                    self.sync_hex_inputs();
                }
                Task::none()
            }
            Message::SelectVariation(var) => {
                if let Err(e) = self.state.set_variation(var) {
                    self.banner = Some(Banner { tone: style::BannerTone::Bad, text: e.0 });
                } else {
                    self.sync_hex_inputs();
                }
                Task::none()
            }
            Message::Regenerate => {
                if let Err(e) = self.state.regenerate() {
                    self.banner = Some(Banner { tone: style::BannerTone::Bad, text: e.0 });
                } else {
                    self.sync_hex_inputs();
                }
                Task::none()
            }
            Message::NameChanged(name) => {
                self.state.set_name(name);
                Task::none()
            }
            Message::AuthorChanged(author) => {
                self.state.set_author(author);
                Task::none()
            }

            // ---- Editor (Area 2) -------------------------------------------
            Message::SelectEditMode(mode) => {
                self.state.edit_mode = mode;
                Task::none()
            }
            Message::SelectActiveSlot(slot) => {
                self.active_slot = if self.active_slot == slot { None } else { slot };
                Task::none()
            }
            Message::BaseHexInput(role, value) => {
                let mode = self.state.edit_mode;
                self.hex_inputs
                    .insert(Self::hex_key(mode, role.key()), value.clone());
                let normalized = if value.trim().starts_with('#') {
                    value.trim().to_string()
                } else {
                    format!("#{}", value.trim())
                };
                if let Some(rgb) = Rgb::parse(&normalized) {
                    self.state.set_base_color(mode, role, rgb, false);
                    self.sync_hex_inputs();
                }
                Task::none()
            }
            Message::ToggleBaseLock(role) => {
                self.state.toggle_base_lock(self.state.edit_mode, role);
                Task::none()
            }
            Message::SliderL(l) => {
                if let Some(current) = self.active_slot_rgb() {
                    let mut lch = Oklch::from_rgb(current);
                    lch.l = l as f64;
                    self.set_active_slot_rgb(lch.to_rgb_gamut(), true);
                }
                Task::none()
            }
            Message::SliderC(c_val) => {
                if let Some(current) = self.active_slot_rgb() {
                    let mut lch = Oklch::from_rgb(current);
                    lch.c = c_val as f64;
                    self.set_active_slot_rgb(lch.to_rgb_gamut(), true);
                }
                Task::none()
            }
            Message::SliderH(deg) => {
                if let Some(current) = self.active_slot_rgb() {
                    let mut lch = Oklch::from_rgb(current);
                    lch.h = (deg as f64).to_radians();
                    if lch.c < 0.01 {
                        lch.c = 0.06;
                    }
                    self.set_active_slot_rgb(lch.to_rgb_gamut(), true);
                }
                Task::none()
            }
            Message::PickModeWallpaper(mode) => Task::perform(
                control::choose_image("Choose a wallpaper for this mode"),
                move |res| Message::ModeWallpaperPicked(mode, res),
            ),
            Message::ModeWallpaperPicked(_mode, Ok(None)) => Task::none(),
            Message::ModeWallpaperPicked(_mode, Err(why)) => {
                self.banner = Some(Banner { tone: style::BannerTone::Bad, text: why });
                Task::none()
            }
            Message::ModeWallpaperPicked(mode, Ok(Some(path))) => {
                if !wall::is_picture(&path) {
                    self.banner = Some(Banner {
                        tone: style::BannerTone::Bad,
                        text: format!(
                            "{} isn't a supported picture (PNG, JPEG, or WebP).",
                            path.display()
                        ),
                    });
                    return Task::none();
                }
                self.state.set_mode_wallpaper(mode, Some(path));
                Task::none()
            }
            Message::ClearModeWallpaper(mode) => {
                self.state.set_mode_wallpaper(mode, None);
                Task::none()
            }
            Message::PickLoginWallpaper => Task::perform(
                control::choose_image("Choose a login & lock screen background"),
                Message::LoginWallpaperPicked,
            ),
            Message::LoginWallpaperPicked(Ok(None)) => Task::none(),
            Message::LoginWallpaperPicked(Err(why)) => {
                self.banner = Some(Banner { tone: style::BannerTone::Bad, text: why });
                Task::none()
            }
            Message::LoginWallpaperPicked(Ok(Some(path))) => {
                if !wall::is_picture(&path) {
                    self.banner = Some(Banner {
                        tone: style::BannerTone::Bad,
                        text: format!(
                            "{} isn't a supported picture (PNG, JPEG, or WebP).",
                            path.display()
                        ),
                    });
                    return Task::none();
                }
                self.state.set_login_wallpaper(Some(path));
                Task::none()
            }
            Message::ClearLoginWallpaper => {
                self.state.set_login_wallpaper(None);
                Task::none()
            }
            Message::FixContrast => {
                match self.state.fix_contrast_now() {
                    Ok(()) => {
                        self.sync_hex_inputs();
                        if self.state.conflicts.is_empty() {
                            self.banner = Some(Banner {
                                tone: style::BannerTone::Good,
                                text: "Adjusted unlocked colours to meet 4.5:1 readability in both modes."
                                    .into(),
                            });
                        } else {
                            self.banner = Some(Banner {
                                tone: style::BannerTone::Warning,
                                text: "Some contrast warnings remain because locked colours are in the way."
                                    .into(),
                            });
                        }
                    }
                    Err(e) => {
                        self.banner = Some(Banner { tone: style::BannerTone::Bad, text: e.0 });
                    }
                }
                Task::none()
            }
            Message::ToggleFineTune => {
                self.show_fine_tune = !self.show_fine_tune;
                Task::none()
            }
            Message::PinHexInput(slot, value) => {
                let mode = self.state.edit_mode;
                self.hex_inputs
                    .insert(Self::hex_key(mode, &slot), value.clone());
                let normalized = if value.trim().starts_with('#') {
                    value.trim().to_string()
                } else {
                    format!("#{}", value.trim())
                };
                if let Some(rgb) = Rgb::parse(&normalized) {
                    let _ = self.state.set_pin(mode, &slot, rgb, false);
                    self.sync_hex_inputs();
                }
                Task::none()
            }
            Message::TogglePinLock(slot) => {
                self.state.toggle_pin_lock(self.state.edit_mode, &slot);
                self.sync_hex_inputs();
                Task::none()
            }
            Message::ClearPin(slot) => {
                self.state.clear_pin(self.state.edit_mode, &slot);
                self.sync_hex_inputs();
                Task::none()
            }

            // ---- Preview (Area 3) ------------------------------------------
            Message::SelectPreviewMode(pm) => {
                self.state.preview_mode = pm;
                Task::none()
            }

            // ---- Portable packages (Export / Import preview) ---------------
            Message::ExportBundle => {
                let suggested = format!("{}.{BUNDLE_EXTENSION}", self.state.draft.theme.id);
                Task::perform(
                    control::choose_bundle_export_path(suggested),
                    Message::ExportPathPicked,
                )
            }
            Message::ExportPathPicked(Ok(None)) => Task::none(),
            Message::ExportPathPicked(Err(why)) => {
                self.banner = Some(Banner { tone: style::BannerTone::Bad, text: why });
                Task::none()
            }
            Message::ExportPathPicked(Ok(Some(dest))) => {
                let font_choice = fonts::current();
                let icon_choice = icons::current();
                let resources = ExportResources {
                    interface_font: font_choice.interface,
                    monospace_font: font_choice.monospace,
                    icon_set: icon_choice.set,
                };
                match export_bundle(
                    &self.state.draft.theme,
                    self.state.preview_wallpaper(Mode::Dark),
                    self.state.preview_wallpaper(Mode::Light),
                    self.state.preview_login_wallpaper(),
                    &resources,
                    &dest,
                ) {
                    Ok(written) => {
                        self.banner = Some(Banner {
                            tone: style::BannerTone::Good,
                            text: format!("Exported theme package to {}.", written.display()),
                        });
                    }
                    Err(e) => {
                        self.banner = Some(Banner {
                            tone: style::BannerTone::Bad,
                            text: format!("Couldn't export theme package: {e}"),
                        });
                    }
                }
                Task::none()
            }
            Message::ImportBundle => Task::perform(
                control::choose_bundle_to_import(),
                Message::ImportPathPicked,
            ),
            Message::ImportPathPicked(Ok(None)) => Task::none(),
            Message::ImportPathPicked(Err(why)) => {
                self.banner = Some(Banner { tone: style::BannerTone::Bad, text: why });
                Task::none()
            }
            Message::ImportPathPicked(Ok(Some(path))) => {
                match inspect_bundle(&path, &self.state.shipped_dir, &self.state.user_dir) {
                    Ok(preview) => {
                        self.import_preview = Some(preview);
                        self.banner = None;
                    }
                    Err(e) => {
                        self.banner = Some(Banner {
                            tone: style::BannerTone::Bad,
                            text: format!("Couldn't inspect theme package: {e}"),
                        });
                    }
                }
                Task::none()
            }
            Message::ConfirmImport(resolution) => {
                let Some(preview) = self.import_preview.take() else {
                    return Task::none();
                };
                match install_bundle(
                    &preview,
                    &resolution,
                    &self.state.shipped_dir,
                    &self.state.user_dir,
                ) {
                    Ok(installed) => {
                        self.state.refresh_collection();
                        self.existing_wallpapers = collect_existing_wallpapers(&self.state);
                        if !self.state.is_dirty() {
                            let _ = self.state.load_theme_for_edit(&installed.id);
                            self.sync_hex_inputs();
                        }
                        self.banner = Some(Banner {
                            tone: style::BannerTone::Good,
                            text: format!(
                                "Imported \"{}\" ({}) into your theme collection. Choose Apply when you want to activate it.",
                                installed.name, installed.id
                            ),
                        });
                    }
                    Err(e) => {
                        self.import_preview = Some(preview);
                        self.banner = Some(Banner {
                            tone: style::BannerTone::Bad,
                            text: format!("Couldn't install theme package: {e}"),
                        });
                    }
                }
                Task::none()
            }
            Message::CancelImport => {
                self.import_preview = None;
                Task::none()
            }
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            window::resize_events().map(|(_, size)| Message::WindowResized(size)),
            window::close_requests().map(Message::CloseRequested),
            iced::time::every(Duration::from_secs(2)).map(|_| Message::Tick),
            keyboard::listen().filter_map(|event| match event {
                keyboard::Event::KeyPressed { key, modifiers, .. } => {
                    Some(Message::KeyPressed(key, modifiers))
                }
                _ => None,
            }),
        ])
    }

    fn view(&self) -> Element<'_, Message> {
        let mut root = column![self.view_topbar()].spacing(0).height(Length::Fill);

        // Unsaved-changes guard banner.
        if let Some(pending) = &self.state.pending_action {
            let prompt = match pending {
                PendingAction::CloseWindow => "You have unsaved changes. Save before closing?",
                PendingAction::NewTheme => "You have unsaved changes. Save before starting a new theme?",
                PendingAction::OpenTheme(_) => "You have unsaved changes. Save before switching themes?",
            };
            root = root.push(
                container(
                    row![
                        text(prompt).size(px(14.0)),
                        space::horizontal(),
                        button(text("Save").size(px(13.0)))
                            .padding([6, 12])
                            .style(style::primary_button)
                            .on_press(Message::PendingSaveAndContinue),
                        button(text("Discard").size(px(13.0)))
                            .padding([6, 12])
                            .style(style::danger_button)
                            .on_press(Message::PendingDiscardAndContinue),
                        button(text("Cancel").size(px(13.0)))
                            .padding([6, 12])
                            .style(style::secondary_button(false))
                            .on_press(Message::PendingCancel),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([10, 16])
                .width(Length::Fill)
                .style(style::banner(style::BannerTone::Warning)),
            );
        }

        // Revert rollback banner after Apply.
        if let Some(snap) = &self.state.rollback {
            root = root.push(
                container(
                    row![
                        text(format!(
                            "Applied to desktop. Previous theme was \"{}\".",
                            snap.previous_theme_id
                        ))
                        .size(px(13.0)),
                        space::horizontal(),
                        button(text("Revert").size(px(13.0)))
                            .padding([5, 12])
                            .style(style::secondary_button(false))
                            .on_press(Message::Revert),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([8, 16])
                .width(Length::Fill)
                .style(style::banner(style::BannerTone::Info)),
            );
        }

        // Status / feedback banner.
        if let Some(b) = &self.banner {
            root = root.push(
                container(text(&b.text).size(px(13.0)))
                    .padding([8, 16])
                    .width(Length::Fill)
                    .style(style::banner(b.tone)),
            );
        }

        // Dedicated Import Preview view when inspecting a `.fellowship-theme` bundle.
        if let Some(bundle) = &self.import_preview {
            let body = scrollable(self.view_import_preview(bundle).padding(16))
                .height(Length::Fill);
            return container(root.push(body))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(style::root_bg)
                .into();
        }

        // Optional Collection drawer (Rename / Duplicate / Delete / Edit Copy).
        if self.show_collection {
            root = root.push(
                container(self.view_collection())
                    .padding([12, 16])
                    .width(Length::Fill),
            );
        }

        // Main three-area workspace (responsive for narrow windows).
        let starting = container(scrollable(self.view_starting_point().padding(14)))
            .style(style::pane);
        let editor = container(scrollable(self.view_editor().padding(14)))
            .style(style::pane);
        let preview_pane = container(scrollable(self.view_preview_pane().padding(14)))
            .style(style::pane);

        let body: Element<'_, Message> = if self.window_width >= 1060.0 {
            row![
                starting.width(Length::FillPortion(3)).height(Length::Fill),
                editor.width(Length::FillPortion(4)).height(Length::Fill),
                preview_pane.width(Length::FillPortion(5)).height(Length::Fill),
            ]
            .spacing(12)
            .padding(12)
            .height(Length::Fill)
            .into()
        } else {
            scrollable(
                column![
                    starting.width(Length::Fill),
                    editor.width(Length::Fill),
                    preview_pane.width(Length::Fill),
                ]
                .spacing(12)
                .padding(12),
            )
            .height(Length::Fill)
            .into()
        };

        container(root.push(body))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(style::root_bg)
            .into()
    }

    fn view_topbar(&self) -> Element<'_, Message> {
        let badge = if let Some(ref src) = self.state.copied_from_shipped {
            format!("Copy of {src}")
        } else if !self.state.persisted_on_disk {
            "New draft".into()
        } else if self.state.is_dirty() {
            "Unsaved edits".into()
        } else {
            "Saved".into()
        };

        let mut undo_btn = button(text("Undo").size(px(13.0)))
            .padding([6, 10])
            .style(style::secondary_button(false));
        if self.state.can_undo() {
            undo_btn = undo_btn.on_press(Message::Undo);
        }

        let mut redo_btn = button(text("Redo").size(px(13.0)))
            .padding([6, 10])
            .style(style::secondary_button(false));
        if self.state.can_redo() {
            redo_btn = redo_btn.on_press(Message::Redo);
        }

        let bar = row![
            text("Theme Studio")
                .size(px(17.0))
                .font(Font::with_name(fellowship_theme::fonts::TITLE)),
            button(text(if self.show_collection { "Hide Themes" } else { "Themes" }).size(px(13.0)))
                .padding([6, 10])
                .style(style::secondary_button(self.show_collection))
                .on_press(Message::ToggleCollection),
            button(text("New").size(px(13.0)))
                .padding([6, 10])
                .style(style::secondary_button(false))
                .on_press(Message::RequestNewTheme),
            button(text("Import\u{2026}").size(px(13.0)))
                .padding([6, 10])
                .style(style::secondary_button(self.import_preview.is_some()))
                .on_press(Message::ImportBundle),
            button(text("Export\u{2026}").size(px(13.0)))
                .padding([6, 10])
                .style(style::secondary_button(false))
                .on_press(Message::ExportBundle),
            text(format!("{} · {badge}", self.state.draft.theme.name))
                .size(px(13.0))
                .style(style::muted_text),
            space::horizontal(),
            undo_btn,
            redo_btn,
            button(text("Save").size(px(13.0)))
                .padding([6, 14])
                .style(style::secondary_button(false))
                .on_press(Message::Save),
            button(text("Apply").size(px(13.0)))
                .padding([6, 14])
                .style(style::primary_button)
                .on_press(Message::Apply),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .wrap();

        container(bar)
            .padding([10, 14])
            .width(Length::Fill)
            .style(style::topbar)
            .into()
    }

    fn view_import_preview<'a>(&'a self, bundle: &'a BundlePreview) -> iced::widget::Column<'a, Message> {
        let pm = self.state.preview_mode;
        let dark_handle = bundle
            .theme
            .dark()
            .wallpaper
            .as_deref()
            .and_then(|n| bundle.wallpapers.get(n))
            .map(|bytes| image::Handle::from_bytes(bytes.clone()));
        let light_handle = bundle
            .theme
            .light()
            .wallpaper
            .as_deref()
            .and_then(|n| bundle.wallpapers.get(n))
            .map(|bytes| image::Handle::from_bytes(bytes.clone()));

        let mut info = column![
            text(format!("Import theme package: {}", bundle.manifest.name)).size(px(18.0)),
            text(format!(
                "File: {} · ID: {} · Wallpapers: {}",
                bundle
                    .source_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| bundle.source_path.display().to_string()),
                bundle.manifest.id,
                bundle.wallpapers.len()
            ))
            .size(px(12.0))
            .style(style::muted_text),
        ]
        .spacing(6);

        if let Some(ref author) = bundle.manifest.author {
            info = info.push(
                text(format!("Author: {author}"))
                    .size(px(12.0))
                    .style(style::muted_text),
            );
        }

        if let Some(login_wall) = bundle.theme.login_wallpaper_name() {
            info = info.push(
                text(format!("Login & lock screen artwork: {login_wall}"))
                    .size(px(12.0))
                    .style(style::muted_text),
            );
        }

        info = info.push(
            text("Validated as theme data and images only. Installing adds it to your personal collection without changing the desktop until Apply.")
                .size(px(12.0))
                .style(style::muted_text),
        );

        if !bundle.contrast_warnings.is_empty() {
            info = info.push(
                text(format!(
                    "Contrast notice: {} readability warning{} in this package (you can fix them in Studio after importing).",
                    bundle.contrast_warnings.len(),
                    if bundle.contrast_warnings.len() == 1 { "" } else { "s" }
                ))
                .size(px(12.0))
                .style(style::warning_text),
            );
        }

        for miss in &bundle.missing_resources {
            info = info.push(
                text(format!(
                    "Missing optional {}: \"{}\" isn't installed; Fellowship will fall back to \"{}\".",
                    miss.kind, miss.requested, miss.fallback
                ))
                .size(px(12.0))
                .style(style::warning_text),
            );
        }

        let mut actions = row![].spacing(10).align_y(Alignment::Center);
        match &bundle.conflict {
            Some(ImportConflict::ReservedShippedId {
                id,
                suggested_id,
                suggested_name,
            }) => {
                info = info.push(
                    text(format!(
                        "Conflict: ID \"{id}\" belongs to a protected shipped theme and cannot be overwritten. It will be installed as \"{suggested_name}\" ({suggested_id})."
                    ))
                    .size(px(13.0))
                    .style(style::warning_text),
                );
                actions = actions.push(
                    button(text(format!("Install as \"{suggested_name}\"")).size(px(13.0)))
                        .padding([7, 14])
                        .style(style::primary_button)
                        .on_press(Message::ConfirmImport(ImportResolution::InstallAsCopy {
                            new_id: suggested_id.clone(),
                            new_name: suggested_name.clone(),
                        })),
                );
            }
            Some(ImportConflict::ExistingUserId {
                id,
                existing_name,
                suggested_id,
                suggested_name,
            }) => {
                info = info.push(
                    text(format!(
                        "Conflict: you already have a personal theme \"{existing_name}\" with ID \"{id}\". Choose whether to keep both or replace it."
                    ))
                    .size(px(13.0))
                    .style(style::warning_text),
                );
                actions = actions
                    .push(
                        button(text(format!("Install as copy ({suggested_id})")).size(px(13.0)))
                            .padding([7, 14])
                            .style(style::primary_button)
                            .on_press(Message::ConfirmImport(ImportResolution::InstallAsCopy {
                                new_id: suggested_id.clone(),
                                new_name: suggested_name.clone(),
                            })),
                    )
                    .push(
                        button(text("Replace existing").size(px(13.0)))
                            .padding([7, 14])
                            .style(style::danger_button)
                            .on_press(Message::ConfirmImport(
                                ImportResolution::ReplaceExistingUserTheme,
                            )),
                    );
            }
            Some(ImportConflict::DuplicateDisplayName { name, existing_id }) => {
                info = info.push(
                    text(format!(
                        "Note: another theme ({existing_id}) already uses the display name \"{name}\". Their IDs are distinct so both can coexist."
                    ))
                    .size(px(12.0))
                    .style(style::warning_text),
                );
                actions = actions.push(
                    button(text("Install into collection").size(px(13.0)))
                        .padding([7, 14])
                        .style(style::primary_button)
                        .on_press(Message::ConfirmImport(ImportResolution::KeepAsIs)),
                );
            }
            None => {
                actions = actions.push(
                    button(text("Install into collection").size(px(13.0)))
                        .padding([7, 14])
                        .style(style::primary_button)
                        .on_press(Message::ConfirmImport(ImportResolution::KeepAsIs)),
                );
            }
        }
        actions = actions.push(
            button(text("Cancel").size(px(13.0)))
                .padding([7, 14])
                .style(style::secondary_button(false))
                .on_press(Message::CancelImport),
        );

        let mode_bar = row![
            text("Preview").size(px(14.0)),
            space::horizontal(),
            button(text("Dark").size(px(12.0)))
                .padding([5, 10])
                .style(style::secondary_button(pm == PreviewMode::Dark))
                .on_press(Message::SelectPreviewMode(PreviewMode::Dark)),
            button(text("Light").size(px(12.0)))
                .padding([5, 10])
                .style(style::secondary_button(pm == PreviewMode::Light))
                .on_press(Message::SelectPreviewMode(PreviewMode::Light)),
            button(text("Both").size(px(12.0)))
                .padding([5, 10])
                .style(style::secondary_button(pm == PreviewMode::Both))
                .on_press(Message::SelectPreviewMode(PreviewMode::Both)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        column![
            container(column![info, actions.wrap()].spacing(12))
                .padding(14)
                .width(Length::Fill)
                .style(style::pane),
            container(
                column![
                    mode_bar,
                    preview::view_handles(&bundle.theme, pm, dark_handle, light_handle),
                ]
                .spacing(12),
            )
            .padding(14)
            .width(Length::Fill)
            .style(style::pane),
        ]
        .spacing(14)
    }

    fn view_collection(&self) -> Element<'_, Message> {
        let mut list = column![].spacing(8);
        list = list.push(
            text("Theme collection — shipped themes open as personal copies; user themes can be edited, renamed, duplicated, or deleted.")
                .size(px(13.0))
                .style(style::muted_text),
        );

        for problem in &self.state.collection.problems {
            list = list.push(
                text(format!("Skipped {}: {}", problem.path.display(), problem.message))
                    .size(px(12.0))
                    .style(style::warning_text),
            );
        }

        let mut cards = row![].spacing(10);
        for theme in &self.state.collection.themes {
            let p = theme.colours(Mode::Dark);
            let id = theme.id.clone();
            let swatches = row![
                container(space()).width(18).height(12).style(style::swatch_box(p.bg, false)),
                container(space()).width(18).height(12).style(style::swatch_box(p.surface, false)),
                container(space()).width(18).height(12).style(style::swatch_box(p.text, false)),
                container(space()).width(18).height(12).style(style::swatch_box(p.accent, false)),
            ]
            .spacing(4);

            let origin_tag = if theme.is_shipped() { "Shipped" } else { "Personal" };
            let mut card_col = column![
                row![
                    text(&theme.name).size(px(14.0)),
                    space::horizontal(),
                    text(origin_tag).size(px(11.0)).style(style::muted_text),
                ]
                .align_y(Alignment::Center),
                swatches,
            ]
            .spacing(6);

            if let Some((ref rename_id, ref draft_name)) = self.renaming
                && rename_id == &theme.id
            {
                card_col = card_col.push(
                    row![
                        text_input("New name", draft_name)
                            .on_input(Message::RenameInput)
                            .on_submit(Message::ConfirmRename)
                            .size(px(12.0)),
                        button(text("OK").size(px(12.0)))
                            .padding([4, 8])
                            .style(style::primary_button)
                            .on_press(Message::ConfirmRename),
                        button(text("Cancel").size(px(12.0)))
                            .padding([4, 8])
                            .style(style::secondary_button(false))
                            .on_press(Message::CancelRename),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                );
            } else if self.confirm_delete.as_deref() == Some(theme.id.as_str()) {
                card_col = card_col.push(
                    row![
                        text("Delete?").size(px(12.0)).style(style::bad_text),
                        button(text("Yes, delete").size(px(12.0)))
                            .padding([4, 8])
                            .style(style::danger_button)
                            .on_press(Message::ConfirmDelete(id.clone())),
                        button(text("Cancel").size(px(12.0)))
                            .padding([4, 8])
                            .style(style::secondary_button(false))
                            .on_press(Message::CancelDelete),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                );
            } else {
                let mut actions = row![
                    button(text(if theme.is_shipped() { "Edit Copy" } else { "Edit" }).size(px(12.0)))
                        .padding([4, 8])
                        .style(style::secondary_button(false))
                        .on_press(Message::RequestOpenTheme(id.clone())),
                    button(text("Duplicate").size(px(12.0)))
                        .padding([4, 8])
                        .style(style::secondary_button(false))
                        .on_press(Message::DuplicateTheme(id.clone())),
                ]
                .spacing(4);
                if theme.is_user() {
                    actions = actions
                        .push(
                            button(text("Rename").size(px(12.0)))
                                .padding([4, 8])
                                .style(style::secondary_button(false))
                                .on_press(Message::StartRename(id.clone(), theme.name.clone())),
                        )
                        .push(
                            button(text("Delete").size(px(12.0)))
                                .padding([4, 8])
                                .style(style::danger_button)
                                .on_press(Message::AskDelete(id)),
                        );
                }
                card_col = card_col.push(actions.wrap());
            }

            cards = cards.push(
                container(card_col)
                    .padding(10)
                    .width(240)
                    .style(style::sunken),
            );
        }

        list = list.push(cards.wrap().vertical_spacing(10));
        container(list).padding(12).style(style::pane).into()
    }

    fn view_starting_point(&self) -> iced::widget::Column<'_, Message> {
        let mut col = column![
            text("1. Starting point").size(px(16.0)),
            row![
                button(text("Image").size(px(12.0)))
                    .padding([5, 10])
                    .style(style::secondary_button(self.state.source_tab == SourceTab::Image))
                    .on_press(Message::SelectSourceTab(SourceTab::Image)),
                button(text("Wallpaper").size(px(12.0)))
                    .padding([5, 10])
                    .style(style::secondary_button(self.state.source_tab == SourceTab::Wallpaper))
                    .on_press(Message::SelectSourceTab(SourceTab::Wallpaper)),
                button(text("Palette").size(px(12.0)))
                    .padding([5, 10])
                    .style(style::secondary_button(self.state.source_tab == SourceTab::Palette))
                    .on_press(Message::SelectSourceTab(SourceTab::Palette)),
            ]
            .spacing(6),
        ]
        .spacing(12);

        match self.state.source_tab {
            SourceTab::Image => {
                col = col.push(
                    button(text("Choose image…").size(px(13.0)))
                        .padding([7, 12])
                        .style(style::primary_button)
                        .on_press(Message::PickSourceImage),
                );
                col = col.push(
                    checkbox(self.use_source_as_wallpaper)
                        .label("Copy image as theme wallpaper")
                        .on_toggle(Message::ToggleUseSourceAsWallpaper),
                );
                if let Some(path) = &self.state.source_image_path {
                    col = col.push(
                        image(image::Handle::from_path(path))
                            .width(Length::Fill)
                            .height(110)
                            .content_fit(ContentFit::Cover),
                    );
                }
            }
            SourceTab::Wallpaper => {
                col = col.push(
                    text("Extract colours from an existing wallpaper:")
                        .size(px(12.0))
                        .style(style::muted_text),
                );
                col = col.push(
                    checkbox(self.use_source_as_wallpaper)
                        .label("Copy wallpaper into theme assets")
                        .on_toggle(Message::ToggleUseSourceAsWallpaper),
                );
                let mut thumbs = row![].spacing(8);
                for (label, path) in &self.existing_wallpapers {
                    thumbs = thumbs.push(
                        button(
                            column![
                                image(image::Handle::from_path(path))
                                    .width(100)
                                    .height(58)
                                    .content_fit(ContentFit::Cover),
                                text(label).size(px(11.0)),
                            ]
                            .spacing(4),
                        )
                        .padding(4)
                        .style(style::secondary_button(false))
                        .on_press(Message::PickExistingWallpaper(path.clone())),
                    );
                }
                col = col.push(thumbs.wrap().vertical_spacing(8));
            }
            SourceTab::Palette => {
                col = col.push(
                    text("Enter hex colours separated by commas or spaces:")
                        .size(px(12.0))
                        .style(style::muted_text),
                );
                col = col.push(
                    text_input("#183642, #E09F3E, #EAE2B7", &self.state.manual_palette_input)
                        .on_input(Message::ManualPaletteInput)
                        .on_submit(Message::ApplyManualPalette)
                        .size(px(13.0)),
                );
                col = col.push(
                    button(text("Generate from palette").size(px(13.0)))
                        .padding([6, 12])
                        .style(style::primary_button)
                        .on_press(Message::ApplyManualPalette),
                );
            }
        }

        // Extracted / source swatches (click to choose the main accent).
        if !self.state.draft.source_colors.is_empty() {
            let mut swatches = row![].spacing(6);
            for &rgb in &self.state.draft.source_colors {
                let selected = self.state.draft.preferred_accent == Some(rgb);
                swatches = swatches.push(
                    button(
                        container(space())
                            .width(28)
                            .height(28)
                            .style(style::swatch_box(rgb, selected)),
                    )
                    .padding(0)
                    .style(style::secondary_button(false))
                    .on_press(Message::SelectAccent(rgb)),
                );
            }
            col = col.push(
                column![
                    text("Main accent (click a swatch)").size(px(12.0)).style(style::muted_text),
                    swatches.wrap().vertical_spacing(6),
                ]
                .spacing(6),
            );
        }

        // Variation preset + Regenerate.
        let mut var_row = row![].spacing(6);
        for var in Variation::ALL {
            var_row = var_row.push(
                button(text(var.label()).size(px(12.0)))
                    .padding([5, 10])
                    .style(style::secondary_button(self.state.draft.variation == var))
                    .on_press(Message::SelectVariation(var)),
            );
        }
        col = col.push(
            column![
                text("Variation").size(px(12.0)).style(style::muted_text),
                var_row.wrap().vertical_spacing(6),
                text(self.state.draft.variation.description())
                    .size(px(11.0))
                    .style(style::muted_text),
                button(text("Regenerate unlocked").size(px(13.0)))
                    .padding([6, 12])
                    .style(style::secondary_button(false))
                    .on_press(Message::Regenerate),
            ]
            .spacing(6),
        );

        // Theme metadata (Name, Author, ID).
        col = col.push(
            container(
                column![
                    text("Theme details").size(px(14.0)),
                    text("Name").size(px(12.0)).style(style::muted_text),
                    text_input("Theme name", &self.state.draft.theme.name)
                        .on_input(Message::NameChanged)
                        .size(px(13.0)),
                    text("Author (optional)").size(px(12.0)).style(style::muted_text),
                    text_input(
                        "Your name",
                        self.state.draft.theme.author.as_deref().unwrap_or("")
                    )
                    .on_input(Message::AuthorChanged)
                    .size(px(13.0)),
                    text(format!("ID: {}", self.state.draft.theme.id))
                        .size(px(11.0))
                        .style(style::muted_text),
                ]
                .spacing(6),
            )
            .padding(10)
            .width(Length::Fill)
            .style(style::sunken),
        );

        // Explicit custom wallpaper override handling before Apply.
        if wall::saved().usable_picture().is_some()
            && (self.state.draft.dark_wallpaper_path.is_some()
                || self.state.draft.light_wallpaper_path.is_some())
        {
            col = col.push(
                container(
                    column![
                        text("Wallpaper override active in Settings")
                            .size(px(12.0))
                            .style(style::warning_text),
                        checkbox(self.state.clear_wallpaper_override_on_apply)
                            .label("Switch to this theme's wallpaper on Apply")
                            .on_toggle(Message::ToggleClearWallpaperOverride),
                    ]
                    .spacing(6),
                )
                .padding(10)
                .width(Length::Fill)
                .style(style::sunken),
            );
        }

        col
    }

    fn view_editor(&self) -> iced::widget::Column<'_, Message> {
        let mode = self.state.edit_mode;
        let mut col = column![
            row![
                text("2. Editor").size(px(16.0)),
                space::horizontal(),
                button(text("Dark").size(px(12.0)))
                    .padding([5, 10])
                    .style(style::secondary_button(mode == Mode::Dark))
                    .on_press(Message::SelectEditMode(Mode::Dark)),
                button(text("Light").size(px(12.0)))
                    .padding([5, 10])
                    .style(style::secondary_button(mode == Mode::Light))
                    .on_press(Message::SelectEditMode(Mode::Light)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .spacing(12);

        // Four main colours for the active editing mode.
        col = col.push(
            text("Four main colours (click swatch to adjust sliders)")
                .size(px(12.0))
                .style(style::muted_text),
        );
        let pal = self.state.draft.theme.mode_palette(mode);
        let locks = self.state.draft.locks.mode(mode);

        for role in BaseRole::ALL {
            let rgb = match role {
                BaseRole::Window => pal.window,
                BaseRole::Panel => pal.panel,
                BaseRole::Text => pal.text,
                BaseRole::Accent => pal.accent,
            };
            let locked = locks.is_base_locked(role);
            let slot = ColorSlot::Base(role);
            let selected = self.active_slot.as_ref() == Some(&slot);
            let hex_val = self
                .hex_inputs
                .get(&Self::hex_key(mode, role.key()))
                .cloned()
                .unwrap_or_else(|| rgb.hex());

            col = col.push(
                row![
                    button(
                        container(space())
                            .width(28)
                            .height(28)
                            .style(style::swatch_box(rgb, selected)),
                    )
                    .padding(0)
                    .style(style::secondary_button(false))
                    .on_press(Message::SelectActiveSlot(Some(slot))),
                    text(role.label()).size(px(13.0)).width(64),
                    text_input("#000000", &hex_val)
                        .on_input(move |v| Message::BaseHexInput(role, v))
                        .size(px(13.0))
                        .width(96),
                    button(text(if locked { "Locked" } else { "Lock" }).size(px(12.0)))
                        .padding([5, 10])
                        .style(style::secondary_button(locked))
                        .on_press(Message::ToggleBaseLock(role)),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }

        // Inline OKLCH sliders for whichever colour slot is currently selected.
        if let (Some(slot), Some(rgb)) = (&self.active_slot, self.active_slot_rgb()) {
            let lch = Oklch::from_rgb(rgb);
            col = col.push(
                container(
                    column![
                        row![
                            text(format!("Adjusting {mode} {slot}")).size(px(13.0)),
                            space::horizontal(),
                            text(rgb.hex()).size(px(12.0)).style(style::muted_text),
                        ],
                        row![
                            text("Lightness").size(px(11.0)).width(64),
                            slider(0.0_f32..=1.0_f32, lch.l as f32, Message::SliderL).step(0.005_f32),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                        row![
                            text("Chroma").size(px(11.0)).width(64),
                            slider(0.0_f32..=0.32_f32, lch.c as f32, Message::SliderC).step(0.002_f32),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                        row![
                            text("Hue").size(px(11.0)).width(64),
                            slider(0.0_f32..=360.0_f32, lch.hue_degrees() as f32, Message::SliderH)
                                .step(1.0_f32),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    ]
                    .spacing(6),
                )
                .padding(10)
                .width(Length::Fill)
                .style(style::sunken),
            );
        }

        // Per-mode wallpaper control (or solid desktop colour).
        let wall_label = match self.state.preview_wallpaper(mode) {
            Some(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string()),
            None => "Solid desktop colour (no wallpaper)".into(),
        };
        col = col.push(
            container(
                column![
                    text(format!("{mode} mode wallpaper")).size(px(12.0)).style(style::muted_text),
                    text(wall_label).size(px(13.0)),
                    row![
                        button(text("Choose wallpaper…").size(px(12.0)))
                            .padding([5, 10])
                            .style(style::secondary_button(false))
                            .on_press(Message::PickModeWallpaper(mode)),
                        button(text("Solid colour").size(px(12.0)))
                            .padding([5, 10])
                            .style(style::secondary_button(false))
                            .on_press(Message::ClearModeWallpaper(mode)),
                    ]
                    .spacing(6),
                ]
                .spacing(6),
            )
            .padding(10)
            .width(Length::Fill)
            .style(style::sunken),
        );

        // Dedicated login & lock screen background (separate from desktop wallpaper).
        let login_wall_label = match self.state.preview_login_wallpaper() {
            Some(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string()),
            None => "Default Fellowship archway (fallback)".into(),
        };
        col = col.push(
            container(
                column![
                    text("Login & lock screen background")
                        .size(px(12.0))
                        .style(style::muted_text),
                    text(login_wall_label).size(px(13.0)),
                    row![
                        button(text("Choose artwork…").size(px(12.0)))
                            .padding([5, 10])
                            .style(style::secondary_button(false))
                            .on_press(Message::PickLoginWallpaper),
                        button(text("Use Fellowship default").size(px(12.0)))
                            .padding([5, 10])
                            .style(style::secondary_button(false))
                            .on_press(Message::ClearLoginWallpaper),
                    ]
                    .spacing(6),
                ]
                .spacing(6),
            )
            .padding(10)
            .width(Length::Fill)
            .style(style::sunken),
        );

        // Readability & contrast warnings + Fix contrast.
        let warnings = self.state.contrast_warnings();
        if warnings.is_empty() && self.state.conflicts.is_empty() {
            col = col.push(
                container(
                    text("Readability: both modes pass all 4.5:1 WCAG AA checks.")
                        .size(px(12.0))
                        .style(style::good_text),
                )
                .padding(10)
                .width(Length::Fill)
                .style(style::sunken),
            );
        } else {
            let mut warn_col = column![
                row![
                    text(format!("Contrast warnings ({})", warnings.len()))
                        .size(px(13.0))
                        .style(style::warning_text),
                    space::horizontal(),
                    button(text("Fix contrast").size(px(12.0)))
                        .padding([5, 10])
                        .style(style::primary_button)
                        .on_press(Message::FixContrast),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(6);

            if !self.state.conflicts.is_empty() {
                for conflict in &self.state.conflicts {
                    warn_col = warn_col.push(
                        text(&conflict.explanation)
                            .size(px(12.0))
                            .style(style::bad_text),
                    );
                }
            } else {
                for w in &warnings {
                    warn_col = warn_col.push(
                        text(format!(
                            "{} {}: {:.2}:1 (needs {:.1}:1)",
                            w.mode, w.check, w.ratio, w.required
                        ))
                        .size(px(12.0))
                        .style(style::warning_text),
                    );
                }
            }
            warn_col = warn_col.push(
                text("Manual palettes with warnings can still be saved and applied.")
                    .size(px(11.0))
                    .style(style::muted_text),
            );
            col = col.push(
                container(warn_col)
                    .padding(10)
                    .width(Length::Fill)
                    .style(style::sunken),
            );
        }

        // Expandable Fine-tune section for pins.
        col = col.push(
            button(
                text(if self.show_fine_tune {
                    "Hide Fine-tune pins"
                } else {
                    "Fine-tune derived colours (pins)…"
                })
                .size(px(13.0)),
            )
            .padding([6, 10])
            .style(style::secondary_button(self.show_fine_tune))
            .on_press(Message::ToggleFineTune),
        );

        if self.show_fine_tune {
            let resolved = self.state.draft.theme.colours(mode);
            let mut pin_col = column![
                text("Override any derived colour slot. Bar and tile pins apply from Dark mode in both modes.")
                    .size(px(11.0))
                    .style(style::muted_text),
            ]
            .spacing(6);

            let slots: Vec<&str> = if mode == Mode::Dark {
                FINE_TUNE_COMMON
                    .iter()
                    .chain(FINE_TUNE_DARK_ONLY.iter())
                    .copied()
                    .collect()
            } else {
                FINE_TUNE_COMMON.to_vec()
            };

            for slot_name in slots {
                let rgb = resolved_slot(&resolved, slot_name).unwrap_or(Rgb(0, 0, 0));
                let is_pinned = self
                    .state
                    .draft
                    .theme
                    .mode_palette(mode)
                    .pinned
                    .contains_key(slot_name);
                let is_locked = self.state.draft.locks.mode(mode).is_pin_locked(slot_name);
                let cslot = ColorSlot::Pin(slot_name.to_string());
                let selected = self.active_slot.as_ref() == Some(&cslot);
                let hex_val = self
                    .hex_inputs
                    .get(&Self::hex_key(mode, slot_name))
                    .cloned()
                    .unwrap_or_else(|| rgb.hex());

                let mut pin_row = row![
                    button(
                        container(space())
                            .width(22)
                            .height(22)
                            .style(style::swatch_box(rgb, selected)),
                    )
                    .padding(0)
                    .style(style::secondary_button(false))
                    .on_press(Message::SelectActiveSlot(Some(cslot))),
                    text(slot_name).size(px(12.0)).width(88),
                    text_input("#000000", &hex_val)
                        .on_input({
                            let s = slot_name.to_string();
                            move |v| Message::PinHexInput(s.clone(), v)
                        })
                        .size(px(12.0))
                        .width(86),
                    button(text(if is_locked { "Locked" } else { "Lock" }).size(px(11.0)))
                        .padding([4, 8])
                        .style(style::secondary_button(is_locked))
                        .on_press(Message::TogglePinLock(slot_name.to_string())),
                ]
                .spacing(6)
                .align_y(Alignment::Center);

                if is_pinned {
                    pin_row = pin_row.push(
                        button(text("Reset").size(px(11.0)))
                            .padding([4, 8])
                            .style(style::secondary_button(false))
                            .on_press(Message::ClearPin(slot_name.to_string())),
                    );
                }
                pin_col = pin_col.push(pin_row);
            }

            col = col.push(
                container(pin_col)
                    .padding(10)
                    .width(Length::Fill)
                    .style(style::sunken),
            );
        }

        col
    }

    fn view_preview_pane(&self) -> iced::widget::Column<'_, Message> {
        let pm = self.state.preview_mode;
        column![
            row![
                text("3. Preview").size(px(16.0)),
                space::horizontal(),
                button(text("Dark").size(px(12.0)))
                    .padding([5, 10])
                    .style(style::secondary_button(pm == PreviewMode::Dark))
                    .on_press(Message::SelectPreviewMode(PreviewMode::Dark)),
                button(text("Light").size(px(12.0)))
                    .padding([5, 10])
                    .style(style::secondary_button(pm == PreviewMode::Light))
                    .on_press(Message::SelectPreviewMode(PreviewMode::Light)),
                button(text("Both").size(px(12.0)))
                    .padding([5, 10])
                    .style(style::secondary_button(pm == PreviewMode::Both))
                    .on_press(Message::SelectPreviewMode(PreviewMode::Both)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            text("Isolated preview using the same colour rules as the desktop. Edits stay here until Apply.")
                .size(px(12.0))
                .style(style::muted_text),
            preview::view(
                &self.state.draft.theme,
                pm,
                self.state.preview_wallpaper(Mode::Dark),
                self.state.preview_wallpaper(Mode::Light),
            ),
        ]
        .spacing(12)
    }
}

fn collect_existing_wallpapers(state: &StudioState) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for t in &state.collection.themes {
        for mode in [Mode::Dark, Mode::Light] {
            if let Some(p) = t.wallpaper(mode)
                && p.is_file()
                && !out.iter().any(|(_, existing)| existing == &p)
            {
                let label = format!("{} ({mode})", t.name);
                out.push((label, p));
            }
        }
    }
    for p in wall::own_pictures() {
        if !out.iter().any(|(_, existing)| existing == &p) {
            let label = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Picture".into());
            out.push((label, p));
        }
    }
    out
}

fn main() -> iced::Result {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let action = match parse_cli_args(std::env::args().skip(1)) {
        Ok(CliAction::Help) => {
            println!("fellowship-theme-studio [--new | --edit <theme-id> | --import <file.fellowship-theme>]");
            return Ok(());
        }
        Ok(a) => a,
        Err(e) => {
            eprintln!("fellowship-theme-studio: {e}");
            std::process::exit(2);
        }
    };

    let mut win = window::Settings {
        size: Size::new(1320.0, 840.0),
        min_size: Some(Size::new(640.0, 520.0)),
        exit_on_close_request: false,
        ..Default::default()
    };
    win.platform_specific.application_id = "org.fellowship.ThemeStudio".into();

    iced::application(move || App::boot(action.clone()), App::update, App::view)
        .title(App::title)
        .theme(App::theme)
        .settings(iced::Settings {
            default_font: Font::with_name(fellowship_theme::fonts::interface()),
            default_text_size: iced::Pixels(px(15.0)),
            ..Default::default()
        })
        .subscription(App::subscription)
        .window(win)
        .run()
}
