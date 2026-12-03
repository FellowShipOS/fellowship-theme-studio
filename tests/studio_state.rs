use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use fellowship_theme::{BUILTIN_FELLOWSHIP, Mode, Rgb};
use fellowship_theme_studio::{
    BaseRole, CliAction, StudioState, Variation, parse_cli_args,
};

fn temp_root(name: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "fellowship-studio-test-{name}-{}-{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn setup_dirs(root: &std::path::Path) -> (PathBuf, PathBuf) {
    let shipped = root.join("shipped");
    let user = root.join("user");
    fs::create_dir_all(shipped.join("wallpapers")).unwrap();
    fs::create_dir_all(&user).unwrap();
    fs::write(shipped.join("fellowship.toml"), BUILTIN_FELLOWSHIP).unwrap();
    fs::write(shipped.join("wallpapers/fellowship-dark.jpg"), b"shipped-dark-jpg").unwrap();
    fs::write(shipped.join("wallpapers/fellowship-light.jpg"), b"shipped-light-jpg").unwrap();
    (shipped, user)
}

#[test]
fn cli_args_parse_new_edit_and_help() {
    assert_eq!(parse_cli_args::<_, &str>([]).unwrap(), CliAction::OpenDefault);
    assert_eq!(parse_cli_args(["--new"]).unwrap(), CliAction::NewTheme);
    assert_eq!(
        parse_cli_args(["--edit", "silverwater"]).unwrap(),
        CliAction::EditTheme("silverwater".into())
    );
    assert_eq!(
        parse_cli_args(["--edit=ocean-mist"]).unwrap(),
        CliAction::EditTheme("ocean-mist".into())
    );
    assert_eq!(parse_cli_args(["--help"]).unwrap(), CliAction::Help);
    assert!(parse_cli_args(["--edit"]).is_err());
    assert!(parse_cli_args(["--bogus"]).is_err());
}

#[test]
fn editing_shipped_theme_forks_personal_copy_and_preserves_shipped() {
    let root = temp_root("shipped-fork");
    let (shipped, user) = setup_dirs(&root);

    let mut state = StudioState::new(
        shipped.clone(),
        user.clone(),
        CliAction::EditTheme("fellowship".into()),
    );
    assert_eq!(state.copied_from_shipped.as_deref(), Some("Fellowship"));
    assert_ne!(state.draft.theme.id, "fellowship");
    assert!(state.draft.theme.is_user());
    assert!(state.is_dirty(), "unsaved copy of shipped theme starts dirty");

    let saved = state.save_draft().unwrap();
    assert_ne!(saved.id, "fellowship");
    assert!(saved.is_user());
    assert!(!state.is_dirty());
    assert!(saved.wallpaper(Mode::Dark).unwrap().is_file());
    assert!(saved.wallpaper(Mode::Light).unwrap().is_file());
    assert_eq!(
        fs::read_to_string(shipped.join("fellowship.toml")).unwrap(),
        BUILTIN_FELLOWSHIP
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn undo_redo_coalescing_and_dirty_state() {
    let root = temp_root("undo-redo");
    let (shipped, user) = setup_dirs(&root);
    let mut state = StudioState::new(shipped, user, CliAction::NewTheme);
    assert!(!state.is_dirty());

    let orig_accent = state.draft.theme.dark().accent;

    // Coalesced slider drag creates a single undo entry.
    state.set_base_color(Mode::Dark, BaseRole::Accent, Rgb(0x80, 0xAA, 0xCC), true);
    state.set_base_color(Mode::Dark, BaseRole::Accent, Rgb(0x90, 0xBB, 0xDD), true);
    state.set_base_color(Mode::Dark, BaseRole::Accent, Rgb(0xA0, 0xCC, 0xEE), true);
    assert_eq!(state.undo_stack.len(), 1);
    assert!(state.is_dirty());

    // Undo returns to original accent and clears dirty flag.
    assert!(state.undo());
    assert_eq!(state.draft.theme.dark().accent, orig_accent);
    assert!(!state.is_dirty());

    // Redo restores the dragged accent.
    assert!(state.redo());
    assert_eq!(state.draft.theme.dark().accent, Rgb(0xA0, 0xCC, 0xEE));
    assert!(state.is_dirty());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn image_extraction_locks_manual_warnings_fix_contrast_and_save_workflow() {
    let root = temp_root("workflow");
    let (shipped, user) = setup_dirs(&root);
    let mut state = StudioState::new(shipped.clone(), user.clone(), CliAction::NewTheme);

    // Create a real PNG image to extract from and copy as wallpaper.
    let img_path = root.join("sunset.png");
    let mut img = image::RgbImage::new(48, 48);
    for y in 0..48 {
        for x in 0..48 {
            let px = if y < 24 { [32, 48, 72] } else { [224, 148, 84] };
            img.put_pixel(x, y, image::Rgb(px));
        }
    }
    img.save(&img_path).unwrap();

    state.apply_source_image(&img_path, true).unwrap();
    assert!(state.extracted.is_some());
    assert!(state.contrast_warnings().is_empty());

    // Lock dark accent, switch variation, and regenerate -> lock is preserved.
    let locked_accent = Rgb(0xE0, 0x94, 0x54);
    state.set_base_color(Mode::Dark, BaseRole::Accent, locked_accent, false);
    state.toggle_base_lock(Mode::Dark, BaseRole::Accent);
    state.set_variation(Variation::Colorful).unwrap();
    assert_eq!(state.draft.theme.dark().accent, locked_accent);
    assert!(state.contrast_warnings().is_empty());

    // Deliberately make manual text unreadable -> warnings appear, save is STILL allowed.
    state.set_base_color(Mode::Dark, BaseRole::Text, state.draft.theme.dark().panel, false);
    assert!(!state.contrast_warnings().is_empty());

    state.set_name("Sunset Harbor".into());
    state.set_author("Chris".into());
    let saved_with_warn = state.save_draft().unwrap();
    assert_eq!(saved_with_warn.id, "sunset-harbor");
    assert_eq!(saved_with_warn.author.as_deref(), Some("Chris"));
    // Wallpaper was copied into `<user>/sunset-harbor/wallpapers/sunset.png`.
    let copied_wall = saved_with_warn.wallpaper(Mode::Dark).unwrap();
    assert!(copied_wall.starts_with(user.join("sunset-harbor/wallpapers")));
    assert!(copied_wall.is_file());

    // Fix contrast repairs unlocked text and clears all warnings.
    let login_img = root.join("login-gate.png");
    image::RgbImage::from_pixel(32, 32, image::Rgb([24, 38, 28]))
        .save(&login_img)
        .unwrap();
    state.set_login_wallpaper(Some(login_img));
    state.fix_contrast_now().unwrap();
    assert!(state.conflicts.is_empty());
    assert!(state.contrast_warnings().is_empty());
    assert_eq!(state.draft.theme.dark().accent, locked_accent);
    let saved_with_login = state.save_draft().unwrap();
    assert!(saved_with_login.login_wallpaper().unwrap().is_file());

    // Rename, duplicate, and delete with active-theme fallback.
    let renamed = state.rename_in_collection("sunset-harbor", "Harbor Dusk").unwrap();
    assert_eq!(renamed.id, "sunset-harbor");
    assert_eq!(renamed.name, "Harbor Dusk");
    assert!(renamed.login_wallpaper().unwrap().is_file());

    let dup = state.duplicate_in_collection("sunset-harbor").unwrap();
    assert_ne!(dup.id, "sunset-harbor");
    assert!(dup.wallpaper(Mode::Dark).unwrap().is_file());
    assert!(dup.login_wallpaper().unwrap().is_file());

    let choice = root.join("choice");
    let rev = root.join("rev");
    fs::write(&choice, "sunset-harbor\n").unwrap();
    let outcome = state
        .delete_in_collection("sunset-harbor", Some(&choice), Some(&rev))
        .unwrap();
    assert!(outcome.was_active);
    assert!(outcome.fell_back_to_fellowship);
    assert_eq!(fs::read_to_string(&choice).unwrap().trim(), "fellowship");

    let _ = fs::remove_dir_all(&root);
}
