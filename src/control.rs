//! Desktop integration helpers for Theme Studio: compositor reload over
//! `fellowship-ipc`, atomic wallpaper-choice updates, and `zenity` image picking.

use std::path::PathBuf;

use fellowship_ipc::{Request, Response};
use fellowship_theme::wallpaper as wall;

fn socket() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os(fellowship_ipc::SOCKET_ENV) {
        return Ok(path.into());
    }
    let display = std::env::var("WAYLAND_DISPLAY").map_err(|_| {
        "Saved, but Theme Studio isn't running inside a Fellowship session, so it couldn't be applied live.".to_string()
    })?;
    Ok(fellowship_ipc::socket_path(&display))
}

/// Ask the Fellowship compositor to reload the active theme, shell, and toolkits.
pub async fn reload_theme() -> Result<(), String> {
    let socket = socket()?;
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let res = fellowship_ipc::send(&socket, &Request::ReloadTheme).map_err(|e| {
            format!("Saved, but the compositor couldn't be reached to apply it now ({e}).")
        });
        let _ = tx.send(res);
    });
    let answer = rx
        .await
        .map_err(|_| "The request to the compositor was lost.".to_string())??;
    match answer {
        Response::Ok => Ok(()),
        Response::Error { message } => Err(message),
        other => Err(format!("Unexpected compositor reply: {other:?}")),
    }
}

/// Atomically persist a wallpaper choice (`None` = use the theme's own wallpaper).
pub fn write_wallpaper_choice(choice: &wall::Choice) -> Result<(), String> {
    let Some(path) = wall::file() else {
        return Err("There's no home folder to save the wallpaper setting in.".into());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Couldn't create {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, choice.to_text())
        .map_err(|e| format!("Couldn't write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path)
        .map_err(|e| format!("Couldn't save {}: {e}", path.display()))
}

/// Ask for an image with the desktop's file chooser (`zenity`). `Ok(None)`: cancelled.
pub async fn choose_image(title: &'static str) -> Result<Option<PathBuf>, String> {
    let mut cmd = tokio::process::Command::new("zenity");
    cmd.arg(format!("--title={title}"));
    cmd.args([
        "--file-selection",
        "--file-filter=Pictures | *.png *.jpg *.jpeg *.webp *.PNG *.JPG *.JPEG *.WEBP",
    ]);
    if let Some(dir) = pictures_dir() {
        cmd.arg(format!("--filename={}/", dir.display()));
    }
    let out = match cmd.output().await {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err("The file chooser (zenity) isn't installed.".into());
        }
        Err(e) => return Err(format!("The file chooser couldn't be opened: {e}")),
    };
    if !out.status.success() {
        return Ok(None);
    }
    let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((!chosen.is_empty()).then(|| PathBuf::from(chosen)))
}

/// Ask for a `.fellowship-theme` file to import with `zenity`. `Ok(None)`: cancelled.
pub async fn choose_bundle_to_import() -> Result<Option<PathBuf>, String> {
    let mut cmd = tokio::process::Command::new("zenity");
    cmd.args([
        "--title=Import a Fellowship theme package",
        "--file-selection",
        "--file-filter=Fellowship Themes | *.fellowship-theme",
    ]);
    if let Some(dir) = home_dir() {
        cmd.arg(format!("--filename={}/", dir.display()));
    }
    run_zenity(cmd).await
}

/// Ask where to save an exported `.fellowship-theme` file with `zenity`. `Ok(None)`: cancelled.
pub async fn choose_bundle_export_path(suggested_filename: String) -> Result<Option<PathBuf>, String> {
    let mut cmd = tokio::process::Command::new("zenity");
    cmd.args([
        "--title=Export Fellowship theme package",
        "--file-selection",
        "--save",
        "--confirm-overwrite",
        "--file-filter=Fellowship Themes | *.fellowship-theme",
    ]);
    if let Some(dir) = home_dir() {
        cmd.arg(format!("--filename={}/{suggested_filename}", dir.display()));
    } else {
        cmd.arg(format!("--filename={suggested_filename}"));
    }
    run_zenity(cmd).await
}

async fn run_zenity(mut cmd: tokio::process::Command) -> Result<Option<PathBuf>, String> {
    let out = match cmd.output().await {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err("The file chooser (zenity) isn't installed.".into());
        }
        Err(e) => return Err(format!("The file chooser couldn't be opened: {e}")),
    };
    if !out.status.success() {
        return Ok(None);
    }
    let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((!chosen.is_empty()).then(|| PathBuf::from(chosen)))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

fn pictures_dir() -> Option<PathBuf> {
    let home = home_dir()?;
    let pictures = home.join("Pictures");
    Some(if pictures.is_dir() { pictures } else { home })
}
