# Changelog

## 0.3.0 (2026-12-04)

- Updated `fellowship-libs` pin to `v0.6.0` and adopted `fellowship-focus` for editable text inputs (right-click & `Menu`/`Shift+F10` edit menu, per-field Undo/Redo, middle-click primary paste), keyboard-focusable buttons, and `Tab`/`Shift+Tab` focus navigation.

## 0.2.0 (2026-12-03)

- Added a dedicated **Login & lock screen background** option in the Editor so each theme can specify its own login/lock screen artwork separately from desktop wallpapers, or clear it to fall back to the default Fellowship archway artwork.
- Preserves dedicated `login_wallpaper` artwork across save, contrast repair, palette regeneration, theme duplication, undo/redo, and portable `.fellowship-theme` bundle export/import.
- Updated `fellowship-libs` pin to `v0.5.0`.

## 0.1.0 (2026-12-02)

- Initial standalone release of Fellowship Theme Studio extracted from `fellowship-desktop`, with its history there joined in, pinned to `fellowship-libs` `v0.4.0`.
- FellowshipOS Desktop ships it as the `fellowship-theme-studio` package, built from this repository's tag, and depends on it (Settings links to it).
- Local deterministic OKLab/OKLCH image-to-palette extraction and manual palette generator with **Subtle**, **Balanced**, and **Colorful** variations, lock preservation, lock-conflict diagnostics, and **Fix contrast**.
- Standalone Iced workspace with Starting Point, Editor (four main colours + OKLCH sliders + expandable Fine-tune pins + undo/redo + unsaved-changes guard), and isolated Light/Dark/Both live preview.
- Collection management (copy-on-edit for shipped themes; Edit, Rename, Duplicate, and Delete for user themes), live Apply via `fellowship-ipc`, explicit custom wallpaper override handling, and one-click Revert.
- Portable `.fellowship-theme` export/import with strict archive validation, in-memory import preview, conflict resolution, missing optional resource fallback notices, `--new` / `--edit` / `--import` CLI flags, and `.fellowship-theme` MIME association.
