//! Suggests the game's screenshots folder and `global.ini` per Environment.
//! Only suggestions: the player confirms them at first start or in Settings.

use std::path::{Path, PathBuf};

/// Where a StarCitizen folder (holding LIVE/ and PTU/) is commonly found.
fn game_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if cfg!(windows) {
        for drive in 'C'..='H' {
            roots.push(PathBuf::from(format!(
                "{drive}:\\Program Files\\Roberts Space Industries\\StarCitizen"
            )));
            roots.push(PathBuf::from(format!(
                "{drive}:\\Roberts Space Industries\\StarCitizen"
            )));
        }
    } else if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        // Common Wine prefixes: LUG helper / Lutris default, plain Wine, Steam-less Proton setups.
        let rsi = "drive_c/Program Files/Roberts Space Industries/StarCitizen";
        for prefix in [
            "Games/star-citizen",
            ".wine",
            "Games/starcitizen",
            ".local/share/star-citizen",
        ] {
            roots.push(home.join(prefix).join(rsi));
        }
    }
    roots
}

/// The first existing `<root>/<env>` folder.
fn environment_dir(env: &str) -> Option<PathBuf> {
    game_roots()
        .into_iter()
        .map(|r| r.join(env))
        .find(|p| p.is_dir())
}

pub fn suggest_screenshots(env: &str) -> Option<String> {
    // The screenshots folder appears only after the first screenshot, so suggest it
    // whenever the Environment folder exists.
    environment_dir(env).map(|d| d.join("screenshots").to_string_lossy().into_owned())
}

/// `<env>/data/Localization/<language>/global.ini`, English first.
pub fn suggest_global_ini(env: &str) -> Option<String> {
    let loc = environment_dir(env)?.join("data").join("Localization");
    let english = loc.join("english").join("global.ini");
    if english.is_file() {
        return Some(english.to_string_lossy().into_owned());
    }
    std::fs::read_dir(&loc)
        .ok()?
        .flatten()
        .map(|e| e.path().join("global.ini"))
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
}

/// Trust boundary for paths typed or pasted in Settings.
pub fn validate_dir(p: &str) -> Result<String, String> {
    let p = p.trim();
    let path = Path::new(p);
    // The game creates screenshots/ on the first screenshot, so its parent is enough.
    if !p.is_empty() && (path.is_dir() || path.parent().is_some_and(Path::is_dir)) {
        Ok(p.to_string())
    } else {
        Err(format!("Folder not found: {p}"))
    }
}

pub fn validate_file(p: &str) -> Result<String, String> {
    let p = p.trim();
    if Path::new(p).is_file() {
        Ok(p.to_string())
    } else {
        Err(format!("File not found: {p}"))
    }
}
