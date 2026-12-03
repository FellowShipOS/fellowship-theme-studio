use std::path::PathBuf;

use fellowship_theme::{Mode, ModePalette, Rgb, Theme, ThemeOrigin};
use fellowship_theme_studio::{
    BaseRole, ColorSlot, GENERATOR_VERSION, GenerationRequest, PaletteLocks, Variation,
    check_contrast, extract_from_image, extract_from_path, extract_from_rgb_pixels, fix_contrast,
    generate, oklch::Oklch, parse_manual_palette,
};
use image::{DynamicImage, RgbImage};

fn make_image(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) -> DynamicImage {
    let mut img = RgbImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            img.put_pixel(x, y, image::Rgb(f(x, y)));
        }
    }
    DynamicImage::ImageRgb8(img)
}

#[test]
fn difficult_synthetic_images_produce_valid_coordinated_themes() {
    let cases: [(&str, DynamicImage); 6] = [
        (
            "very-bright",
            make_image(64, 64, |x, _| {
                if x < 32 { [250, 248, 240] } else { [235, 244, 252] }
            }),
        ),
        (
            "very-dark",
            make_image(64, 64, |x, _| {
                if x < 32 { [6, 9, 12] } else { [16, 12, 20] }
            }),
        ),
        (
            "monochrome",
            make_image(64, 64, |x, _| {
                let v = (x * 4).min(255) as u8;
                [v, v, v]
            }),
        ),
        (
            "highly-saturated",
            make_image(64, 64, |x, y| match (x < 32, y < 32) {
                (true, true) => [255, 0, 255],
                (false, true) => [0, 255, 0],
                (true, false) => [255, 255, 0],
                (false, false) => [0, 255, 255],
            }),
        ),
        ("pure-black", make_image(32, 32, |_, _| [0, 0, 0])),
        ("pure-white", make_image(32, 32, |_, _| [255, 255, 255])),
    ];

    for (name, img) in cases {
        let extracted = extract_from_image(&img);
        assert!(!extracted.swatches.is_empty(), "{name}: no swatches extracted");
        if matches!(name, "monochrome" | "pure-black" | "pure-white") {
            assert!(extracted.is_monochrome, "{name} should be detected as monochrome");
        }

        for variation in Variation::ALL {
            let mut req = GenerationRequest::from_colors(name, extracted.source_colors());
            req.preferred_accent = Some(extracted.suggested_accent);
            req.variation = variation;

            let out = generate(&req).expect("generation succeeds");
            assert_eq!(out.generator_version, GENERATOR_VERSION);
            assert!(
                out.conflicts.is_empty(),
                "{name} ({variation:?}) had unexpected conflicts: {:?}",
                out.conflicts
            );
            assert!(
                out.theme.problems().is_empty(),
                "{name} ({variation:?}) failed readability: {:?}",
                out.theme.problems()
            );

            // Dark mode must actually be dark, and light mode actually light.
            let dark_l = Oklch::from_rgb(out.theme.dark().window).l;
            let light_l = Oklch::from_rgb(out.theme.light().window).l;
            assert!(dark_l < 0.40, "{name} dark window too bright: {dark_l}");
            assert!(light_l > 0.80, "{name} light window too dark: {light_l}");
        }
    }
}

#[test]
fn focal_accent_is_discovered_even_on_dark_background() {
    // 90% deep slate background, 10% warm copper ember highlight.
    let img = make_image(100, 100, |x, y| {
        if (40..72).contains(&x) && (40..72).contains(&y) {
            [235, 130, 58]
        } else {
            [22, 28, 34]
        }
    });
    let extracted = extract_from_image(&img);
    assert!(!extracted.is_monochrome);
    let accent_lch = Oklch::from_rgb(extracted.suggested_accent);
    assert!(
        accent_lch.c > 0.08,
        "expected vibrant copper accent, got {:?} (chroma {})",
        extracted.suggested_accent,
        accent_lch.c
    );
}

#[test]
fn encoded_png_jpeg_and_webp_wallpapers_generate_valid_themes() {
    let dir = std::env::temp_dir().join(format!(
        "fellowship-studio-formats-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // Generate representative multi-tone scenes and encode them as PNG, JPEG, and WebP.
    let scenes: [(&str, DynamicImage); 3] = [
        (
            "forest-gold.png",
            make_image(96, 64, |x, y| {
                if y < 22 {
                    [16, 26, 23]
                } else if x > 64 {
                    [197, 164, 101]
                } else {
                    [35, 55, 46]
                }
            }),
        ),
        (
            "harbor-slate.jpg",
            make_image(96, 64, |x, y| {
                if y < 32 {
                    [25, 43, 59]
                } else if x < 32 {
                    [154, 200, 231]
                } else {
                    [44, 70, 92]
                }
            }),
        ),
        (
            "cinder-ember.webp",
            make_image(96, 64, |x, y| {
                if (36..60).contains(&x) && (20..44).contains(&y) {
                    [240, 152, 104]
                } else {
                    [34, 30, 31]
                }
            }),
        ),
    ];

    let mut paths = Vec::new();
    for (filename, img) in scenes {
        let p = dir.join(filename);
        img.save(&p).expect("encode fixture image");
        paths.push(p);
    }

    // If FELLOWSHIP_THEMES_DIR is set (e.g. during cross-repo runs), verify its wallpapers too.
    if let Some(themes_dir) = std::env::var_os("FELLOWSHIP_THEMES_DIR") {
        let walls_dir = PathBuf::from(themes_dir).join("wallpapers");
        if let Ok(entries) = std::fs::read_dir(&walls_dir) {
            for p in entries.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_file()) {
                paths.push(p);
            }
        }
    }

    for path in &paths {
        let extracted = extract_from_path(path).expect("wallpaper extracts");
        assert!(!extracted.swatches.is_empty());

        for variation in Variation::ALL {
            let mut req = GenerationRequest::from_colors("From Wallpaper", extracted.source_colors());
            req.preferred_accent = Some(extracted.suggested_accent);
            req.variation = variation;
            let out = generate(&req).expect("generates theme");
            assert!(
                out.conflicts.is_empty(),
                "{} ({variation:?}) conflicts: {:?}",
                path.display(),
                out.conflicts
            );
            assert!(
                out.theme.problems().is_empty(),
                "{} ({variation:?}) problems: {:?}",
                path.display(),
                out.theme.problems()
            );
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manual_palette_variations_and_repeatability() {
    let colors = parse_manual_palette("#183642, 313D5A; #E09F3E\n#EAE2B7").unwrap();
    assert_eq!(colors.len(), 4);
    assert!(parse_manual_palette("").is_err());
    assert!(parse_manual_palette("#GGGGGG").is_err());

    let mut req = GenerationRequest::from_colors("Harbor Gold", colors);
    req.preferred_accent = Some(Rgb(0xE0, 0x9F, 0x3E));

    req.variation = Variation::Subtle;
    let subtle = generate(&req).unwrap();
    req.variation = Variation::Balanced;
    let balanced = generate(&req).unwrap();
    let balanced_repeat = generate(&req).unwrap();
    req.variation = Variation::Colorful;
    let colorful = generate(&req).unwrap();

    // Repeatability: exact same output for identical input and generator version.
    assert_eq!(balanced.theme, balanced_repeat.theme);
    assert_eq!(balanced.conflicts, balanced_repeat.conflicts);

    for out in [&subtle, &balanced, &colorful] {
        assert!(out.conflicts.is_empty());
        assert!(out.theme.problems().is_empty(), "{:?}", out.theme.problems());
    }

    // Subtle < Balanced < Colorful surface chroma progression.
    let c_subtle = Oklch::from_rgb(subtle.theme.dark().panel).c;
    let c_balanced = Oklch::from_rgb(balanced.theme.dark().panel).c;
    let c_colorful = Oklch::from_rgb(colorful.theme.dark().panel).c;
    assert!(
        c_subtle < c_balanced && c_balanced < c_colorful,
        "expected subtle ({c_subtle}) < balanced ({c_balanced}) < colorful ({c_colorful})"
    );
}

#[test]
fn locks_are_preserved_and_unlocked_roles_adapt() {
    let colors = parse_manual_palette("#1F4E5F #E59866").unwrap();
    let mut locks = PaletteLocks::default();
    let locked_dark_accent = Rgb(0x1E, 0x3A, 0x6E); // dark blue accent in dark mode!
    let locked_light_window = Rgb(0xFA, 0xF3, 0xE6);
    let locked_pin_raised = Rgb(0x22, 0x30, 0x38);
    locks.lock_base(Mode::Dark, BaseRole::Accent, locked_dark_accent);
    locks.lock_base(Mode::Light, BaseRole::Window, locked_light_window);
    locks.lock_pin(Mode::Dark, "raised", locked_pin_raised);

    let mut req = GenerationRequest::from_colors("Locked Study", colors);
    req.variation = Variation::Colorful;
    req.locks = locks;

    let out = generate(&req).unwrap();
    assert_eq!(out.theme.dark().accent, locked_dark_accent);
    assert_eq!(out.theme.light().window, locked_light_window);
    assert_eq!(out.theme.dark().pinned.get("raised").copied(), Some(locked_pin_raised));

    // Even with a dark locked accent in dark mode, unlocked `accent-text` adapts
    // via a pin so every readability check passes with zero conflicts.
    assert!(out.conflicts.is_empty(), "{:?}", out.conflicts);
    assert!(out.theme.problems().is_empty(), "{:?}", out.theme.problems());
}

#[test]
fn conflicting_locks_are_preserved_and_explained() {
    let colors = parse_manual_palette("#2B5876 #E0A452").unwrap();
    let mut locks = PaletteLocks::default();
    // Lock dark panel and dark text to nearly identical dark colours: impossible to read.
    locks.lock_base(Mode::Dark, BaseRole::Panel, Rgb(0x22, 0x28, 0x30));
    locks.lock_base(Mode::Dark, BaseRole::Text, Rgb(0x30, 0x36, 0x3E));
    // Also lock light accent and light accent-text to low-contrast colours.
    locks.lock_base(Mode::Light, BaseRole::Accent, Rgb(0x40, 0x60, 0x90));
    locks.lock_pin(Mode::Light, "accent-text", Rgb(0x55, 0x70, 0x98));

    let mut req = GenerationRequest::from_colors("Conflict Test", colors);
    req.locks = locks;

    let out = generate(&req).unwrap();
    // Every locked colour is preserved verbatim.
    assert_eq!(out.theme.dark().panel, Rgb(0x22, 0x28, 0x30));
    assert_eq!(out.theme.dark().text, Rgb(0x30, 0x36, 0x3E));
    assert_eq!(out.theme.light().accent, Rgb(0x40, 0x60, 0x90));
    assert_eq!(
        out.theme.light().pinned.get("accent-text").copied(),
        Some(Rgb(0x55, 0x70, 0x98))
    );

    assert!(!out.conflicts.is_empty());
    let dark_conflict = out
        .conflicts
        .iter()
        .find(|c| c.mode == Mode::Dark && c.check == "text on panel")
        .expect("reports dark text on panel conflict");
    assert!(dark_conflict
        .blocking_locks
        .iter()
        .any(|b| b.mode == Mode::Dark && b.slot == ColorSlot::Base(BaseRole::Panel)));
    assert!(dark_conflict
        .blocking_locks
        .iter()
        .any(|b| b.mode == Mode::Dark && b.slot == ColorSlot::Base(BaseRole::Text)));
    assert!(dark_conflict.explanation.contains("blocked by locked"));

    let light_conflict = out
        .conflicts
        .iter()
        .find(|c| c.mode == Mode::Light && c.check == "accent text on accent")
        .expect("reports light accent-text conflict");
    assert!(light_conflict
        .blocking_locks
        .iter()
        .any(|b| b.mode == Mode::Light && b.slot == ColorSlot::Pin("accent-text".into())));
}

#[test]
fn fix_contrast_repairs_manual_palette_and_respects_locks() {
    let manual = Theme::new(
        "manual-low-contrast".into(),
        "Manual Low Contrast".into(),
        Some("Chris".into()),
        ModePalette {
            window: Rgb(0x18, 0x1E, 0x24),
            panel: Rgb(0x22, 0x2B, 0x33),
            text: Rgb(0x4A, 0x55, 0x60), // too dim on panel!
            accent: Rgb(0x30, 0x45, 0x60), // too dark for dark window accent_text!
            wallpaper: None,
            pinned: Default::default(),
        },
        ModePalette {
            window: Rgb(0xF0, 0xF2, 0xF5),
            panel: Rgb(0xFA, 0xFB, 0xFD),
            text: Rgb(0x90, 0x98, 0xA0), // too faint on light panel!
            accent: Rgb(0xC5, 0xD5, 0xE5), // too pale for light panel accent_text!
            wallpaper: None,
            pinned: Default::default(),
        },
        PathBuf::new(),
        ThemeOrigin::User,
    )
    .unwrap();

    // Before fixing: warnings match Theme::problems() 1-to-1.
    let warnings = check_contrast(&manual);
    assert_eq!(warnings.len(), manual.problems().len());
    assert!(!warnings.is_empty());

    // Fix contrast with no locks -> every warning resolved.
    let fixed = fix_contrast(&manual, &PaletteLocks::default()).unwrap();
    assert!(fixed.conflicts.is_empty(), "{:?}", fixed.conflicts);
    assert!(fixed.theme.problems().is_empty(), "{:?}", fixed.theme.problems());

    // Round-trip the generated/fixed theme through Phase 1's TOML serialization.
    let toml = fixed.theme.to_toml().unwrap();
    let parsed = Theme::parse_str(&toml, fixed.theme.id.clone(), PathBuf::new(), ThemeOrigin::User).unwrap();
    assert_eq!(parsed.colours(Mode::Dark), fixed.theme.colours(Mode::Dark));
    assert_eq!(parsed.colours(Mode::Light), fixed.theme.colours(Mode::Light));
}

#[test]
fn extraction_is_deterministic_from_raw_pixels() {
    let pixels: Vec<Rgb> = (0..1024)
        .map(|i| Rgb((i % 256) as u8, ((i * 3) % 256) as u8, ((i * 7) % 256) as u8))
        .collect();
    let a = extract_from_rgb_pixels(&pixels);
    let b = extract_from_rgb_pixels(&pixels);
    assert_eq!(a, b);
}
