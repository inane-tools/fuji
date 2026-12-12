//! Signing in through Apple's own page, in Fuji's sign-in window.
//!
//! Since December 2026 Apple's sign-in checks that a real browser is
//! signing in before it takes a password, so Fuji can't send a password
//! itself any more. Its sign-in window (`fuji-signin`, a separate program
//! beside Fuji's own, see `crates/fuji-signin`) shows icloud.com in the
//! system's web view, and hands back the iCloud session's cookies once
//! Apple's page has signed in.

use std::path::PathBuf;
use std::process::{Command, Stdio};

/// How the sign-in window ended.
pub enum Outcome {
    /// Signed in: the session's cookies, in the format Fuji saves them.
    Cookies(String),
    /// The window was closed before signing in.
    Closed,
}

/// Open the sign-in window and wait for it. Blocking: call it off the UI
/// thread.
pub fn run() -> Result<Outcome, String> {
    let helper = helper()?;
    let mut command = Command::new(&helper);
    if let Some(dir) = data_dir() {
        command.arg("--data-dir").arg(dir);
    }
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("Couldn't open the sign-in window: {err}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    match output.status.code() {
        Some(0) if !stdout.is_empty() => Ok(Outcome::Cookies(stdout)),
        Some(2) => Ok(Outcome::Closed),
        _ => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if std::env::var_os("FUJI_DEBUG").is_some() {
                eprintln!("sign-in window: {:?}: {stderr}", output.status);
            }
            Err(failure(&stderr))
        }
    }
}

/// Forget the sign-in window's data (Apple's cookies there), for signing
/// out: the next sign-in starts from scratch.
pub fn forget() {
    let (Ok(helper), Some(dir)) = (helper(), data_dir()) else {
        return;
    };
    let _ = Command::new(helper)
        .arg("--forget")
        .arg("--data-dir")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// What to tell the user when the window couldn't run.
fn failure(stderr: &str) -> String {
    if stderr.contains("libwebkit2gtk") || stderr.contains("libjavascriptcoregtk") {
        "The sign-in window needs WebKitGTK (libwebkit2gtk-4.1). Install it with your \
         system's package manager, then try again."
            .into()
    } else if stderr.contains("WebView2") || stderr.contains("no web view") {
        "The sign-in window needs Microsoft Edge WebView2, which wasn't found. Install it from \
         Microsoft, then try again."
            .into()
    } else {
        "The sign-in window closed unexpectedly. Try again.".into()
    }
}

/// The sign-in window's program, installed beside Fuji's.
fn helper() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let path = exe.with_file_name(format!("fuji-signin{}", std::env::consts::EXE_SUFFIX));
    if path.is_file() {
        Ok(path)
    } else if cfg!(debug_assertions) {
        Err("The sign-in window isn't built: run `cargo build -p fuji-signin`.".into())
    } else {
        Err("Fuji's sign-in window (fuji-signin) is missing. Reinstall Fuji.".into())
    }
}

/// Where the sign-in window keeps its web view's data: Apple remembers a
/// browser it trusts there, so a later sign-in needn't ask for a code.
fn data_dir() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("fuji").join("signin"))
}
