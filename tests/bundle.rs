use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use fellowship_theme::{BUILTIN_FELLOWSHIP, Mode, ModePalette, Rgb, Theme, ThemeOrigin, find_by_id};
use fellowship_theme_studio::{
    CliAction, ExportResources, ImportConflict, ImportResolution, export_bundle,
    inspect_bundle_with_installed, install_bundle, parse_cli_args,
};
use flate2::Compression;
use flate2::write::GzEncoder;

fn temp_root(name: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "fellowship-bundle-test-{name}-{}-{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn setup_shipped(root: &Path) -> PathBuf {
    let shipped = root.join("shipped");
    fs::create_dir_all(shipped.join("wallpapers")).unwrap();
    fs::write(shipped.join("fellowship.toml"), BUILTIN_FELLOWSHIP).unwrap();
    shipped
}

fn write_png(path: &Path, colour: [u8; 3]) {
    let mut img = image::RgbImage::new(16, 16);
    for p in img.pixels_mut() {
        *p = image::Rgb(colour);
    }
    img.save(path).unwrap();
}

fn sample_theme(id: &str, name: &str) -> Theme {
    let mut dark = ModePalette {
        window: Rgb(0x10, 0x1A, 0x22),
        panel: Rgb(0x1C, 0x2B, 0x36),
        text: Rgb(0xEC, 0xF4, 0xFA),
        accent: Rgb(0x88, 0xC8, 0xE8),
        wallpaper: None,
        pinned: Default::default(),
    };
    dark.pinned.insert("raised".into(), Rgb(0x26, 0x38, 0x45));
    let light = ModePalette {
        window: Rgb(0xF0, 0xF5, 0xF9),
        panel: Rgb(0xFB, 0xFD, 0xFE),
        text: Rgb(0x19, 0x28, 0x33),
        accent: Rgb(0x22, 0x66, 0x8E),
        wallpaper: None,
        pinned: Default::default(),
    };
    Theme::new(
        id.into(),
        name.into(),
        Some("Chris".into()),
        dark,
        light,
        PathBuf::new(),
        ThemeOrigin::User,
    )
    .unwrap()
}

/// Build a raw `.fellowship-theme` gzipped tar archive with custom entries for
/// testing security rejections (path traversal, symlinks, scripts, fake images).
fn write_raw_tar_gz(dest: &Path, entries: &[(&str, u8, &[u8])]) {
    let mut out = Vec::new();
    {
        let mut gz = GzEncoder::new(&mut out, Compression::default());
        for &(name, typeflag, data) in entries {
            let mut header = [0u8; 512];
            header[..name.len()].copy_from_slice(name.as_bytes());
            header[100..108].copy_from_slice(b"0000644\0");
            header[108..116].copy_from_slice(b"0000000\0");
            header[116..124].copy_from_slice(b"0000000\0");
            let size_field = format!("{:011o}\0", data.len());
            header[124..136].copy_from_slice(size_field.as_bytes());
            header[136..148].copy_from_slice(b"00000000000\0");
            header[148..156].copy_from_slice(b"        ");
            header[156] = typeflag;
            header[257..263].copy_from_slice(b"ustar\0");
            header[263..265].copy_from_slice(b"00");
            let sum: u32 = header.iter().map(|&b| b as u32).sum();
            let chk = format!("{sum:06o}\0 ");
            header[148..156].copy_from_slice(chk.as_bytes());
            gz.write_all(&header).unwrap();
            gz.write_all(data).unwrap();
            let rem = data.len() % 512;
            if rem != 0 {
                gz.write_all(&vec![0u8; 512 - rem]).unwrap();
            }
        }
        gz.write_all(&[0u8; 1024]).unwrap();
        gz.finish().unwrap();
    }
    fs::write(dest, out).unwrap();
}

#[test]
fn export_preview_and_import_preserves_colors_and_wallpapers() {
    let root = temp_root("roundtrip");
    let shipped = setup_shipped(&root);
    let user_a = root.join("user-a");
    let user_b = root.join("user-b");
    fs::create_dir_all(&user_a).unwrap();
    fs::create_dir_all(&user_b).unwrap();

    let dark_png = root.join("night.png");
    let light_png = root.join("day.png");
    let login_png = root.join("gate.png");
    write_png(&dark_png, [18, 28, 42]);
    write_png(&light_png, [220, 232, 245]);
    write_png(&login_png, [28, 36, 26]);

    let theme = sample_theme("fjord-mist", "Fjord Mist");
    let resources = ExportResources {
        interface_font: Some("Missing Custom Sans".into()),
        monospace_font: Some("Monospace".into()),
        icon_set: Some("MissingIcons".into()),
    };

    let bundle_path = export_bundle(
        &theme,
        Some(&dark_png),
        Some(&light_png),
        Some(&login_png),
        &resources,
        &root.join("fjord-mist"),
    )
    .unwrap();
    assert_eq!(
        bundle_path.extension().and_then(|e| e.to_str()),
        Some("fellowship-theme")
    );

    // Inspect on a fresh machine (`user_b`) where recommended font/icons are absent.
    let preview = inspect_bundle_with_installed(
        &bundle_path,
        &shipped,
        &user_b,
        &["Noto Sans".into()],
        &["Papirus".into()],
    )
    .unwrap();
    assert!(preview.conflict.is_none());
    assert!(preview.contrast_warnings.is_empty());
    assert_eq!(preview.wallpapers.len(), 3);
    assert_eq!(preview.theme.login_wallpaper_name(), Some("gate.png"));
    assert_eq!(preview.missing_resources.len(), 2);
    assert!(preview
        .missing_resources
        .iter()
        .any(|m| m.requested == "Missing Custom Sans"));
    assert!(preview
        .missing_resources
        .iter()
        .any(|m| m.requested == "MissingIcons"));

    // Preview must not have written anything into `user_b`.
    assert!(!user_b.join("fjord-mist").exists());

    let installed = install_bundle(&preview, &ImportResolution::KeepAsIs, &shipped, &user_b).unwrap();
    assert_eq!(installed.id, "fjord-mist");
    assert_eq!(installed.colours(Mode::Dark), theme.colours(Mode::Dark));
    assert_eq!(installed.colours(Mode::Light), theme.colours(Mode::Light));
    assert!(installed.wallpaper(Mode::Dark).unwrap().is_file());
    assert!(installed.wallpaper(Mode::Light).unwrap().is_file());
    assert!(installed.login_wallpaper().unwrap().is_file());

    let reloaded = find_by_id("fjord-mist", &shipped, Some(&user_b)).unwrap();
    assert_eq!(reloaded.colours(Mode::Dark), theme.colours(Mode::Dark));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn import_conflicts_never_silently_overwrite_shipped_or_user_themes() {
    let root = temp_root("conflicts");
    let shipped = setup_shipped(&root);
    let user = root.join("user");
    fs::create_dir_all(&user).unwrap();

    // 1. Export a bundle with a normal ID, install once, then inspect again -> ExistingUserId conflict.
    let theme = sample_theme("harbor-blue", "Harbor Blue");
    let bundle_path = export_bundle(
        &theme,
        None,
        None,
        None,
        &ExportResources::default(),
        &root.join("harbor.fellowship-theme"),
    )
    .unwrap();
    let first = inspect_bundle_with_installed(&bundle_path, &shipped, &user, &[], &[]).unwrap();
    install_bundle(&first, &ImportResolution::KeepAsIs, &shipped, &user).unwrap();

    let second = inspect_bundle_with_installed(&bundle_path, &shipped, &user, &[], &[]).unwrap();
    assert!(matches!(second.conflict, Some(ImportConflict::ExistingUserId { .. })));
    // KeepAsIs refuses to silently overwrite!
    assert!(install_bundle(&second, &ImportResolution::KeepAsIs, &shipped, &user).is_err());
    // Safe default installs as copy (`harbor-blue-2`), keeping both!
    let copy = install_bundle(&second, &second.safe_default_resolution(), &shipped, &user).unwrap();
    assert_eq!(copy.id, "harbor-blue-2");
    // Explicit replace updates existing user theme cleanly.
    let replaced = install_bundle(
        &second,
        &ImportResolution::ReplaceExistingUserTheme,
        &shipped,
        &user,
    )
    .unwrap();
    assert_eq!(replaced.id, "harbor-blue");

    // 2. Bundle claiming reserved shipped ID `fellowship`.
    let shipped_clone = sample_theme("fellowship", "Fellowship Remix");
    let shipped_bundle = export_bundle(
        &shipped_clone,
        None,
        None,
        None,
        &ExportResources::default(),
        &root.join("remix.fellowship-theme"),
    )
    .unwrap();
    let preview = inspect_bundle_with_installed(&shipped_bundle, &shipped, &user, &[], &[]).unwrap();
    assert!(matches!(preview.conflict, Some(ImportConflict::ReservedShippedId { .. })));
    assert!(install_bundle(&preview, &ImportResolution::KeepAsIs, &shipped, &user).is_err());
    assert!(install_bundle(
        &preview,
        &ImportResolution::ReplaceExistingUserTheme,
        &shipped,
        &user
    )
    .is_err());
    let imported =
        install_bundle(&preview, &preview.safe_default_resolution(), &shipped, &user).unwrap();
    assert_ne!(imported.id, "fellowship");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn hostile_and_invalid_archives_are_rejected() {
    let root = temp_root("security");
    let shipped = setup_shipped(&root);
    let user = root.join("user");
    fs::create_dir_all(&user).unwrap();

    let valid_manifest = b"bundle_version = 1\ntheme_format_version = 1\nid = \"safe\"\nname = \"Safe\"\n";
    let valid_theme = b"format_version = 1\nid = \"safe\"\nname = \"Safe\"\n\
        [dark]\nwindow = \"#101010\"\npanel = \"#202020\"\ntext = \"#ffffff\"\naccent = \"#88bbdd\"\n\
        [light]\nwindow = \"#f0f0f0\"\npanel = \"#ffffff\"\ntext = \"#111111\"\naccent = \"#225588\"\n";

    // 1. Path traversal rejected.
    let traversal = root.join("traversal.fellowship-theme");
    write_raw_tar_gz(
        &traversal,
        &[
            ("manifest.toml", b'0', valid_manifest),
            ("theme.toml", b'0', valid_theme),
            ("../pwned.txt", b'0', b"nope"),
        ],
    );
    let err = inspect_bundle_with_installed(&traversal, &shipped, &user, &[], &[]).unwrap_err();
    assert!(err.0.contains("unsafe archive path"), "{err}");

    // 2. Symlink rejected.
    let symlink = root.join("symlink.fellowship-theme");
    write_raw_tar_gz(
        &symlink,
        &[
            ("manifest.toml", b'0', valid_manifest),
            ("theme.toml", b'0', valid_theme),
            ("wallpapers/link.png", b'2', b""),
        ],
    );
    let err = inspect_bundle_with_installed(&symlink, &shipped, &user, &[], &[]).unwrap_err();
    assert!(err.0.contains("unsafe or unsupported archive entry type"), "{err}");

    // 3. Script file rejected.
    let script = root.join("script.fellowship-theme");
    write_raw_tar_gz(
        &script,
        &[
            ("manifest.toml", b'0', valid_manifest),
            ("theme.toml", b'0', valid_theme),
            ("install.sh", b'0', b"#!/bin/sh\necho pwn\n"),
        ],
    );
    let err = inspect_bundle_with_installed(&script, &shipped, &user, &[], &[]).unwrap_err();
    assert!(err.0.contains("disallowed file"), "{err}");

    // 4. Disguised non-image payload under `wallpapers/fake.png` rejected.
    let fake_img = root.join("fake-img.fellowship-theme");
    write_raw_tar_gz(
        &fake_img,
        &[
            ("manifest.toml", b'0', valid_manifest),
            ("theme.toml", b'0', valid_theme),
            ("wallpapers/fake.png", b'0', b"#!/bin/sh\nrm -rf /\n"),
        ],
    );
    let err = inspect_bundle_with_installed(&fake_img, &shipped, &user, &[], &[]).unwrap_err();
    assert!(err.0.contains("not a valid PNG, JPEG, or WebP"), "{err}");

    // 5. Unsupported future bundle_version rejected cleanly.
    let future = root.join("future.fellowship-theme");
    write_raw_tar_gz(
        &future,
        &[
            (
                "manifest.toml",
                b'0',
                b"bundle_version = 2\nfuture_field = true\ntheme_format_version = 1\nid = \"safe\"\nname = \"Safe\"\n",
            ),
            ("theme.toml", b'0', valid_theme),
        ],
    );
    let err = inspect_bundle_with_installed(&future, &shipped, &user, &[], &[]).unwrap_err();
    assert!(err.0.contains("unsupported bundle_version 2"), "{err}");

    // 6. Missing referenced wallpaper rejected.
    let missing_wall = root.join("missing-wall.fellowship-theme");
    let theme_with_wall = b"format_version = 1\nid = \"safe\"\nname = \"Safe\"\n\
        [dark]\nwindow = \"#101010\"\npanel = \"#202020\"\ntext = \"#ffffff\"\naccent = \"#88bbdd\"\nwallpaper = \"gone.png\"\n\
        [light]\nwindow = \"#f0f0f0\"\npanel = \"#ffffff\"\ntext = \"#111111\"\naccent = \"#225588\"\n";
    write_raw_tar_gz(
        &missing_wall,
        &[
            ("manifest.toml", b'0', valid_manifest),
            ("theme.toml", b'0', theme_with_wall),
        ],
    );
    let err = inspect_bundle_with_installed(&missing_wall, &shipped, &user, &[], &[]).unwrap_err();
    assert!(err.0.contains("missing from the bundle"), "{err}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cli_parses_import_flag_and_double_clicked_bundle_path() {
    assert_eq!(
        parse_cli_args(["--import", "/tmp/ocean.fellowship-theme"]).unwrap(),
        CliAction::ImportBundle(PathBuf::from("/tmp/ocean.fellowship-theme"))
    );
    assert_eq!(
        parse_cli_args(["--import=/tmp/ocean.fellowship-theme"]).unwrap(),
        CliAction::ImportBundle(PathBuf::from("/tmp/ocean.fellowship-theme"))
    );
    assert_eq!(
        parse_cli_args(["/home/chris/Downloads/sunset.fellowship-theme"]).unwrap(),
        CliAction::ImportBundle(PathBuf::from("/home/chris/Downloads/sunset.fellowship-theme"))
    );
    assert!(parse_cli_args(["--import"]).is_err());
}
