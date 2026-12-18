//! Sends queued Scans to UEX in the background, one at a time, within the UEX
//! client's call budget (10 calls/min), so a big Terminal's Submissions wait for
//! the next minute instead of failing. Queued Scans survive a restart.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use base64::prelude::{BASE64_STANDARD, Engine};
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;
use uplink_core::scan::image::{self, ImageFormat};
use uplink_core::store::{QueuedScan, keys};
use uplink_core::submit;
use uplink_core::uex::UexError;

use crate::AppState;
use crate::secrets::{self, Secret};

/// Every build sends real reports, dev builds too (the player tests Submissions with them);
/// each Visit is reviewed before Send.
const IS_PRODUCTION: bool = true;
/// UEX's limit is on the base64 text ("up to 10.00 MB").
const MAX_SCREENSHOT_B64: usize = 10_000_000;

/// Wakes the sender when Scans were queued.
pub struct Submitter(Arc<Notify>);

impl Submitter {
    pub fn start(app: AppHandle, state: Arc<AppState>) -> Self {
        let wake = Arc::new(Notify::new());
        tauri::async_runtime::spawn(run(app, state, wake.clone()));
        Self(wake)
    }

    pub fn wake(&self) {
        self.0.notify_one();
    }
}

async fn run(app: AppHandle, state: Arc<AppState>, wake: Arc<Notify>) {
    loop {
        let next = state.store.lock().expect("store lock").next_queued();
        let scan = match next {
            Ok(Some(scan)) => scan,
            Ok(None) => {
                wake.notified().await;
                continue;
            }
            Err(e) => {
                eprintln!("submitter: {e}");
                wake.notified().await;
                continue;
            }
        };
        let reason = match send(&state, &scan).await {
            Ok(()) => None,
            // Stays queued; the client's budget already paused all UEX calls.
            Err(Failure::RateLimited) => {
                tokio::time::sleep(Duration::from_secs(60)).await;
                continue;
            }
            Err(Failure::Reason(reason)) => Some(reason),
        };
        let _ = state.store.lock().expect("store lock").finish_sending(
            scan.id,
            reason.as_deref().map_or(Ok(()), Err),
            crate::now(),
        );
        let _ = app.emit("scans-changed", ());
    }
}

enum Failure {
    RateLimited,
    /// Shown to the player: UEX's refusal, or a problem found before asking UEX.
    Reason(String),
}

impl From<UexError> for Failure {
    fn from(e: UexError) -> Self {
        match e {
            UexError::RateLimited => Self::RateLimited,
            e => Self::Reason(submit::uex_failure(&e)),
        }
    }
}

async fn send(state: &AppState, scan: &QueuedScan) -> Result<(), Failure> {
    let local = |reason: &str| Failure::Reason(submit::not_sent(reason));
    if let Some(reason) = submit::not_sendable(scan, crate::now()) {
        return Err(local(reason));
    }
    let Some(secret_key) = secrets::get(Secret::SecretKey).ok().flatten() else {
        return Err(local("Add your UEX secret key in Settings first."));
    };
    let path = scan.path.clone();
    let screenshot = tauri::async_runtime::spawn_blocking(move || screenshot_base64(&path))
        .await
        .map_err(|e| local(&e.to_string()))?
        .map_err(|e| local(&e))?;
    let patch = state
        .store
        .lock()
        .expect("store lock")
        .meta(keys::PATCH)
        .ok()
        .flatten();
    let report = submit::report(scan, screenshot, patch, IS_PRODUCTION);
    match state.client().submit(&secret_key, &report).await {
        // UEX has this report already (sent before, or by the website): nothing is missing.
        Err(UexError::Api { status, .. }) if status == "duplicated_report" => Ok(()),
        r => r.map(drop).map_err(Failure::from),
    }
}

/// The original screenshot as base64, re-encoded as JPEG (and halved until it fits) if
/// it is over UEX's limit.
fn screenshot_base64(path: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|_| "The screenshot file is gone.".to_string())?;
    let encoded = BASE64_STANDARD.encode(&bytes);
    if encoded.len() <= MAX_SCREENSHOT_B64 {
        return Ok(encoded);
    }
    let mut img = image::load_from_memory(&bytes)
        .map_err(|e| e.to_string())?
        .to_rgb8();
    loop {
        let mut jpeg = Vec::new();
        img.write_to(&mut Cursor::new(&mut jpeg), ImageFormat::Jpeg)
            .map_err(|e| e.to_string())?;
        let encoded = BASE64_STANDARD.encode(&jpeg);
        if encoded.len() <= MAX_SCREENSHOT_B64 || img.width() < 640 {
            return Ok(encoded);
        }
        img = image::imageops::resize(
            &img,
            img.width() / 2,
            img.height() / 2,
            image::imageops::FilterType::Triangle,
        );
    }
}
