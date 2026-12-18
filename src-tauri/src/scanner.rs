//! Background Scans. The screenshot watcher hands each new screenshot to one
//! thread that reads it and saves the Scan, one image at a time, on at most
//! `THREADS` cores so the game keeps the rest.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use tauri::{AppHandle, Emitter};
use uplink_core::scan::watch::{Environment, ScreenshotWatcher};
use uplink_core::scan::{self, image};
use uplink_ocr::PpOcr;

use crate::AppState;

/// Threads for one Scan (OCR model runs and its image work). More is barely faster
/// on the small Tiny models and would take cores from the game. Normal priority:
/// below normal yields so much to the game that a Scan took 8-11 s instead of ~1 s
/// (issue #4); the player chose speed (2026-12-11).
const THREADS: usize = 2;

pub struct Scanner {
    tx: Sender<(Environment, PathBuf)>,
    watcher: Mutex<Option<ScreenshotWatcher>>,
    /// Environments whose screenshots folder is being watched right now.
    watching: Mutex<Vec<Environment>>,
}

impl Scanner {
    /// Starts the scan thread; the OCR models in `ocr_dir` load on the first screenshot.
    pub fn start(app: AppHandle, state: Arc<AppState>, ocr_dir: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel::<(Environment, PathBuf)>();
        let spawned = std::thread::Builder::new()
            .name("scanner".into())
            .spawn(move || {
                let pool = match rayon::ThreadPoolBuilder::new().num_threads(THREADS).build() {
                    Ok(p) => p,
                    Err(e) => return eprintln!("scanner: no thread pool: {e}"),
                };
                let mut ocr: Option<PpOcr> = None;
                for (env, path) in rx {
                    if ocr.is_none() {
                        match PpOcr::load(&ocr_dir, Some(THREADS)) {
                            Ok(o) => ocr = Some(o),
                            Err(e) => {
                                eprintln!("scanner: OCR models failed to load: {e}");
                                continue;
                            }
                        }
                    }
                    let ocr = ocr.as_ref().expect("loaded above");
                    match pool.install(|| scan_file(ocr, &state, env, &path)) {
                        Ok(true) => {
                            let _ = app.emit("scans-changed", ());
                        }
                        Ok(false) => {}
                        Err(e) => eprintln!("scanner: {}: {e}", file_name(&path)),
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("scanner: thread failed to start: {e}");
        }
        Self {
            tx,
            watcher: Mutex::new(None),
            watching: Mutex::new(Vec::new()),
        }
    }

    /// (Re)starts watching the screenshots folders; call after the settings change.
    pub fn watch(&self, folders: Vec<(Environment, PathBuf)>) {
        let mut w = self.watcher.lock().expect("watcher lock");
        *w = None; // stop the old watcher first
        let tx = self.tx.clone();
        let mut watching = self.watching.lock().expect("watching lock");
        watching.clear();
        match ScreenshotWatcher::start(&folders, move |env, path| {
            let _ = tx.send((env, path));
        }) {
            Ok(watcher) => {
                *w = Some(watcher);
                watching.extend(folders.iter().map(|(env, _)| *env));
            }
            Err(e) => eprintln!("scanner: watching the screenshots folders failed: {e}"),
        }
    }

    /// "LIVE" and/or "PTU", for the status line.
    pub fn watching(&self) -> Vec<String> {
        let w = self.watching.lock().expect("watching lock");
        w.iter()
            .map(|e| match e {
                Environment::Live => "LIVE".into(),
                Environment::Ptu => "PTU".into(),
            })
            .collect()
    }
}

/// Only the file name: full paths contain the Windows user name.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Reads one screenshot and saves its Scan. `Ok(false)`: no commodity rows on it.
fn scan_file(ocr: &PpOcr, state: &AppState, env: Environment, path: &Path) -> Result<bool, String> {
    let shot = image::open(path).map_err(|e| e.to_string())?.to_rgb8();
    let Some((located, rows)) = scan::read_screenshot(ocr, &shot).map_err(|e| e.to_string())?
    else {
        return Ok(false);
    };
    if rows.is_empty() {
        return Ok(false); // nothing to review
    }
    let taken_at = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or_else(crate::now, |d| d.as_secs() as i64);
    let mut store = state.store.lock().expect("store lock");
    let scan = scan::resolve(
        &store,
        env,
        path.to_string_lossy().into_owned(),
        taken_at,
        located,
        rows,
    )
    .map_err(|e| e.to_string())?;
    store.insert_scan(&scan).map_err(|e| e.to_string())?;
    Ok(true)
}
