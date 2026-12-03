# Repository guidance

**Fellowship Theme Studio** is the standalone FellowshipOS theme editor and
palette generator. It builds and tests on its own, depending only on public
`fellowship-libs` (pinned by tag) and crates.io dependencies.

- This repository builds and tests on its own. Never make a build, test, or CI
  step here depend on a `fellowship-desktop` checkout.
- `main` is the one long-lived branch. One commit, one area, with the area as
  the subject's prefix (`palette:`, `extract:`, `bundle:`, `ui:`, `docs:`).
- Design decisions and roadmap are in [docs/theme-studio-plan.md](docs/theme-studio-plan.md).

## Releases

- Version lives in `Cargo.toml`, recorded in `CHANGELOG.md`, tagged `vX.Y.Z` on
  `main`. Tags are never moved or deleted.
- `Cargo.lock` is committed, and every build in CI uses `--locked`.
- Git dependencies (`fellowship-theme`, `fellowship-ipc`) are pinned by tag from
  `fellowship-libs`. Move a pin on purpose in its own commit.

## Working with a local `fellowship-libs` checkout

Use a Cargo `--config` override or an untracked `.cargo/config.toml` pointing at
`../fellowship-libs/crates/<crate>`. Never commit `Cargo.lock` made with a local
path override; tag `fellowship-libs` first, then move the tag pin here.

Bring new features and policy changes to Chris before starting them.
