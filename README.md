# Fellowship Theme Studio

**Federated architecture (Desktop 0.15.0+):** This is the **only** source repository for the Theme Studio app; do not edit an old `fellowship-desktop/crates/fellowship-theme-studio` copy. The shared theme API belongs to fellowship-libs, and greeter/lock UI belongs to fellowship-desktop. See the [repository ownership map](https://github.com/slackerchris/fellowship-libs/blob/main/ARCHITECTURE.md) and [agent guidance](AGENTS.md).

Standalone desktop application for creating, refining, previewing, applying, and sharing coordinated light and dark FellowshipOS themes.

## Features (0.1.0)

- **Local palette generation**: extract representative colours deterministically from any local PNG/JPEG/WebP image or enter a hex palette manually, choose an accent, and generate coordinated Light and Dark themes in **Subtle**, **Balanced**, or **Colorful** variations.
- **Four main colours + Fine-tune pins**: refine `window`, `panel`, `text`, and `accent` per mode with hex inputs and OKLCH sliders, lock favourite roles across regeneration, and expand **Fine-tune** to pin derived slots (`raised`, `border`, `muted`, `accent-text`, status colours, and bar/tile slots).
- **Readability checks & Fix contrast**: live WCAG AA 4.5:1 checks matching `fellowship-theme`, one-click **Fix contrast**, and clear conflict explanations when locked colours prevent readable contrast. Manual palettes with warnings can still be saved and applied.
- **Isolated preview, Save vs Apply, and Revert**: preview Light, Dark, or Both without affecting the live desktop; Save writes to `~/.local/share/fellowship/themes/<id>/`; Apply activates live across Fellowship apps and supported GTK/Qt apps with a **Revert** banner.
- **Collection management**: shipped themes open as personal copies; user themes support Rename, Duplicate, and Delete (falling back to Fellowship if active).
- **Portable `.fellowship-theme` packages**: export and import single-file theme packages (theme data + validated wallpaper images only, never scripts) with an in-memory import preview, conflict resolution, and missing optional font/icon fallback notices.

## CLI

```sh
fellowship-theme-studio
fellowship-theme-studio --new
fellowship-theme-studio --edit <theme-id>
fellowship-theme-studio --import <file.fellowship-theme>
fellowship-theme-studio <file.fellowship-theme>
```

## Build and test

```sh
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

Packaging assets live in `data/`:
- `data/org.fellowship.ThemeStudio.desktop`
- `data/org.fellowship.ThemeStudio.xml` (`application/x-fellowship-theme` → `*.fellowship-theme`)
- `data/org.fellowship.ThemeStudio.svg`
