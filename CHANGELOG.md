# Changelog

## 0.1.0 (2026-12-02)

- Initial standalone release of Fellowship Theme Studio extracted from `fellowship-desktop`, with its history there joined in, pinned to `fellowship-libs` `v0.4.0`.
- FellowshipOS Desktop ships it as the `fellowship-theme-studio` package, built from this repository's tag, and depends on it (Settings links to it).
- Local deterministic OKLab/OKLCH image-to-palette extraction and manual palette generator with **Subtle**, **Balanced**, and **Colorful** variations, lock preservation, lock-conflict diagnostics, and **Fix contrast**.
- Standalone Iced workspace with Starting Point, Editor (four main colours + OKLCH sliders + expandable Fine-tune pins + undo/redo + unsaved-changes guard), and isolated Light/Dark/Both live preview.
- Collection management (copy-on-edit for shipped themes; Edit, Rename, Duplicate, and Delete for user themes), live Apply via `fellowship-ipc`, explicit custom wallpaper override handling, and one-click Revert.
- Portable `.fellowship-theme` export/import with strict archive validation, in-memory import preview, conflict resolution, missing optional resource fallback notices, `--new` / `--edit` / `--import` CLI flags, and `.fellowship-theme` MIME association.
