# Fellowship Theme Studio Development Plan

# Purpose and agreed direction

Fellowship Theme Studio will be a standalone desktop app that lets anyone create a coordinated light and dark theme from an image or a palette. Themes will apply across Fellowship apps and supported GTK and Qt applications.

The first release will complete the whole journey: choose an image or palette, generate both modes, refine the colors, preview, name, save, apply, export, and import. Color generation will run locally without an AI service.

Agreed product choices:

- A standalone app, accessible from the launcher and through Create a theme… and Edit theme… in Settings → Personalization.

- Light and dark are two coordinated versions of one theme.

- Preview edits remain inside Studio until Apply is chosen.

- Save adds a theme to the collection; Apply changes the desktop.

- GTK and Qt integration is part of the first release.

- Fonts, icons, corners, and transparency extend the editor after the core color workflow is complete.

- Editor exposes four main colors per mode (`window`, `panel`, `text`, `accent`) with an expandable Fine-tune section for derived pins.

- Manual palettes show contrast warnings with a one-click **Fix contrast** action while still allowing Save and Apply; generated palettes pass WCAG AA 4.5:1 checks in both modes or explain which locks are in the way.

- User themes support Rename (preserving stable ID), Duplicate, and Delete (switching back to Fellowship if active); shipped IDs stay reserved.

- Saving edits to the active theme leaves the running desktop untouched until Apply; reapplying the same theme ID refreshes colors and replaced same-filename wallpapers; Apply offers a **Revert** banner.

- Greeter stays on its last shipped theme when a custom theme is applied; the lock screen follows the user's applied theme.

- Palette-only themes draw a solid desktop color; chosen wallpapers are copied into the theme's assets so they travel with `.fellowship-theme` bundles.

- CLI supports `--new`, `--edit <id>`, `--import <file>`, and opening `.fellowship-theme` files directly into the import preview.

Status: Phases 1 through 5 implemented and unit/integration tested (2026-12-02); live graphical session checks with real GTK and Qt applications remain before first release. Phase 6 remains future work.

# Existing foundation

Fellowship already has a shared theme library with paired light and dark palettes, derived colors, optional exact color overrides, wallpapers, contrast checks, and live theme reloading. The compositor already contains GTK and Qt appearance integration.

Build on these existing components:

- `fellowship-theme` (in fellowship-libs since 2026-12-02): theme loading, color derivation, validation, mode selection, and wallpaper handling.

- `crates/fellowship-settings/src/appearance.rs`: theme selection and application.

- `crates/fellowship-comp/src/appearance.rs`: GTK and Qt appearance integration.

- `themes/README.md`: current theme format and readability rules.

The main gaps are user-theme discovery, writing editable theme definitions, image-to-palette generation, the Studio interface, and portable theme packages. Existing theme files must continue to work.

Corners and transparency currently include fixed styling values across components. Making those theme-controlled requires broader work and belongs after the first release.

# User experience

1. Choose an image, select an existing wallpaper, or enter a palette.

2. Review extracted colors and choose the main accent.

3. Generate coordinated light and dark versions.

4. Refine colors, lock favorites, and regenerate unlocked choices.

5. Preview Light, Dark, or Both.

6. Name the theme and save it.

7. Apply it to the desktop or export it for sharing.

The workspace has three areas:

| Area | Purpose |
| --- | --- |
| Starting point | Source image, extracted colors, or manually entered palette |
| Editor | Color roles, mode selection, locks, undo, and redo |
| Preview | Sample windows, menus, buttons, notifications, top bar, and dock |

The preview should use the same resolved colors as the desktop. It should distinguish Fellowship samples from actual GTK and Qt behavior. Applications that control their own appearance may adopt only part of the theme.

Closing with unsaved edits offers Save or Discard. Editing a shipped theme creates a personal copy.

# Implementation phases

## Phase 1 Theme foundation

Extend the shared theme library so Studio, Settings, and the desktop use the same theme rules.

- Discover user-owned themes alongside shipped themes.

- Introduce stable identities, names, author metadata, and a format version while retaining existing-file compatibility.

- Add serialization and atomic saving.

- Preserve the built-in fallback.

- Report a broken user theme individually without hiding the rest of the collection.

- Keep shipped themes protected; save edited copies into the user collection.

**Completion:** a manually created user theme appears in Settings, survives a save/load round trip, and applies correctly in both modes.

## Phase 2 Palette generation

Accept an image or a manually entered palette.

- Extract representative colors locally from an image.

- Let the person select the accent.

- Generate backgrounds, surfaces, text, borders, selections, and status colors for each mode.

- Check final derived colors against Fellowship’s existing readability rules.

- Offer a small set of variations, such as subtle, balanced, and colorful.

- Preserve locked colors during regeneration and explain conflicts when locked choices prevent readable results.

- Produce repeatable results from the same input, generator version, and settings.

Light and dark should retain the source palette’s character while using independently designed brightness and contrast.

**Completion:** varied source images produce valid, coordinated light and dark themes, including very bright, very dark, monochrome, and highly saturated inputs.

## Phase 3 Standalone Studio app

Build with the existing Rust and Iced stack, sharing theme parsing and generation with the theme library.

- Implement the starting-point, editor, and preview areas.

- Add image selection, manual colors, role editing, color locks, and regeneration.

- Provide Light, Dark, and Both preview modes.

- Add undo and redo, naming, Save, Apply, and unsaved-change handling.

- Keep preview rendering isolated from active desktop appearance.

**Completion:** a person can create, refine, and save a theme without manually editing theme files or unintentionally changing the desktop.

## Phase 4 Desktop and toolkit integration

- Add launcher integration and Create a theme… and Edit theme… links from Personalization.

- Refresh the Settings theme collection when themes are added or changed.

- Apply through the existing appearance mechanism.

- Verify generated palettes in Fellowship apps and representative GTK and Qt applications.

- Preserve unrelated application settings and existing appearance overrides.

- Offer restoration of the previously applied appearance.

- Keep automatic light/dark scheduling working.

- Handle an existing wallpaper override explicitly so applying a theme’s wallpaper does not silently fail.

**Completion:** both modes apply through the supported desktop and toolkit paths, with clear feedback where an application needs reopening or follows only part of the theme.

## Phase 5 Portable theme packages

- Export one file containing the theme definition, wallpapers, and metadata.

- Preview before import and install into the user collection without administrator access.

- Handle duplicate identities and names without silently overwriting another theme.

- Validate archive paths, file types, sizes, and format compatibility.

- Treat imports as data and images; importing a theme never executes scripts.

- Reference installed fonts and icon sets with fallbacks when resources are missing.

**Completion:** an exported theme imports on another Fellowship installation and retains its colors and wallpapers.

## Phase 6 Expanded appearance controls

After the first release, add interface and monospace fonts, light/dark icon choices, per-mode wallpaper editing, corners, and transparency. Define how each setting interacts with existing user preferences before including it in Apply.

**Completion:** supported controls produce consistent results across the components that implement them, with missing-resource fallbacks and clear toolkit limits.

# First release acceptance

The first release covers Phases 1 through 5. It is ready when:

- A person can go from image or palette to a named, editable light/dark theme.

- Both generated modes satisfy the theme validator’s readability rules.

- Previewing and saving do not change the active desktop.

- Applying updates Fellowship and supported GTK and Qt appearance.

- The previous appearance can be restored.

- Themes persist across logout, login, and mode changes.

- Existing shipped themes and automatic mode scheduling continue to work.

- A broken or missing user theme does not make the theme picker unusable.

- Export and import preserve theme colors and included wallpaper assets.

- Import conflicts and missing optional resources are explained.

Validation should include unit tests for generation and serialization; integration tests for theme discovery, application, and rollback; and visual checks in the Fellowship session with real GTK and Qt applications. Test narrow windows, both modes, difficult source images, missing assets, invalid imports, and active wallpaper overrides.

# Delivery and cleanup

Start with Phase 1: make user-created themes discoverable and applicable before building the generator and editor. Complete and verify each phase before starting the next.

Keep implementation in the FellowshipOS Desktop repository. Use focused changes and existing theme infrastructure. If a temporary worktree is necessary, record its purpose and remove it after its work is merged and uncommitted files and release artifacts are preserved. Reuse build caches where appropriate and clean temporary output after verification.

The first release ships the complete color-authoring and sharing workflow. Expanded typography, icon, corner, and transparency controls follow afterward. Choose the product release version when the implementation and validation scope are known.

