//! Shares queued Trades with UEX in the background (#23), one at a time within the UEX
//! client's call budget, and imports the player's UEX Trades. Queued Trades survive a restart.

use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter};
use tokio::sync::{Mutex, Notify};
use uplink_core::share::{ShareJob, ShareOutcome};
use uplink_core::submit;
use uplink_core::uex::UexError;

use crate::AppState;
use crate::secrets::{self, Secret};

// Every build shares real Trades (`is_production: 1` in `ShareJob::body`), dev builds too;
// sharing is the player's opt-in per Trade and nothing is sent without it.

/// Wakes the sender when Trades were queued. The lock keeps an import and a send apart: an
/// add answered between the import's GET and its merge would otherwise land twice.
pub struct Sharer {
    wake: Arc<Notify>,
    uex: Arc<Mutex<()>>,
}

impl Sharer {
    pub fn start(app: AppHandle, state: Arc<AppState>) -> Self {
        let wake = Arc::new(Notify::new());
        let uex = Arc::new(Mutex::new(()));
        tauri::async_runtime::spawn(run(app, state, wake.clone(), uex.clone()));
        Self { wake, uex }
    }

    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Held while removing a Trade from UEX, so an import can't bring it back.
    pub async fn lock(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.uex.lock().await
    }

    /// At startup and when the secret key is set: re-queue waiting Trades, wake the sender
    /// and import the player's UEX Trades once.
    pub fn start_up(&self, app: AppHandle, state: Arc<AppState>) {
        if state
            .store
            .lock()
            .expect("store lock")
            .requeue_waiting_shares()
            .is_ok_and(|n| n > 0)
        {
            self.wake();
        }
        let uex = self.uex.clone();
        tauri::async_runtime::spawn(async move {
            let _one_at_a_time = uex.lock().await;
            if let Err(e) = import(&app, &state).await {
                eprintln!("trade import: {e}");
            }
        });
    }
}

async fn import(app: &AppHandle, state: &AppState) -> Result<(), String> {
    let Some(key) = secrets::get(Secret::SecretKey).ok().flatten() else {
        return Ok(());
    };
    let list = state
        .client()
        .user_trades(&key)
        .await
        .map_err(|e| e.to_string())?;
    let summary = state
        .store
        .lock()
        .expect("store lock")
        .apply_import(&list)
        .map_err(|e| e.to_string())?;
    if summary.updated + summary.added + summary.removed > 0 {
        let _ = app.emit("trades-changed", ());
    }
    Ok(())
}

async fn run(app: AppHandle, state: Arc<AppState>, wake: Arc<Notify>, uex: Arc<Mutex<()>>) {
    loop {
        let next = state.store.lock().expect("store lock").next_share();
        let job = match next {
            Ok(Some(job)) => job,
            Ok(None) => {
                wake.notified().await;
                continue;
            }
            Err(e) => {
                eprintln!("sharer: {e}");
                wake.notified().await;
                continue;
            }
        };
        let one_at_a_time = uex.lock().await;
        let Some((outcome, unsure)) = send(&state, &job).await else {
            drop(one_at_a_time);
            // Stays queued; the client's budget already paused all UEX calls.
            tokio::time::sleep(Duration::from_secs(60)).await;
            continue;
        };
        let _ = state
            .store
            .lock()
            .expect("store lock")
            .finish_share(&job, &outcome);
        // An add whose answer got lost may be on UEX anyway: look now, before a Retry could
        // add it twice. The import links it to this Trade if it's there.
        if unsure && let Err(e) = import(&app, &state).await {
            eprintln!("trade import after a lost answer: {e}");
        }
        drop(one_at_a_time);
        let _ = app.emit("trades-changed", ());
    }
}

/// `None` when the rate limit was hit and the Trade should stay queued. `true` with the
/// outcome: an add failed without UEX's answer, so UEX may have stored it.
async fn send(state: &AppState, job: &ShareJob) -> Option<(ShareOutcome, bool)> {
    let Some(key) = secrets::get(Secret::SecretKey).ok().flatten() else {
        return Some((ShareOutcome::NoSecretKey, false));
    };
    let client = state.client();
    let body = job.body();
    let result = match job.uex_id {
        None => client
            .user_trades_add(&key, &body)
            .await
            .map(|a| a.id_user_trade),
        Some(id) => client.user_trades_edit(&key, &body).await.map(|()| id),
    };
    match result {
        Ok(uex_id) => Some((
            ShareOutcome::Shared {
                uex_id,
                uex_modified_at: crate::now(),
            },
            false,
        )),
        Err(e) => {
            let unsure = job.uex_id.is_none() && !matches!(e, UexError::Api { .. });
            outcome_of(&e, job.uex_id.is_some()).map(|o| (o, unsure))
        }
    }
}

/// Maps a UEX failure to what happens to the Trade; `None` means try again later.
fn outcome_of(e: &UexError, is_edit: bool) -> Option<ShareOutcome> {
    Some(match e {
        UexError::RateLimited => return None,
        UexError::Api { status, .. } => match status.as_str() {
            "missing_secret_key" | "invalid_secret_key" => ShareOutcome::NoSecretKey,
            "user_not_verified" => ShareOutcome::NotVerified,
            "trade_not_found" if is_edit => ShareOutcome::RemovedOnUex,
            _ => ShareOutcome::Failed(submit::uex_failure(e)),
        },
        _ => ShareOutcome::Failed(submit::uex_failure(e)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api(status: &str) -> UexError {
        UexError::Api {
            status: status.into(),
            message: String::new(),
        }
    }

    #[test]
    fn uex_failures_map_to_share_outcomes() {
        assert_eq!(outcome_of(&UexError::RateLimited, false), None);
        assert_eq!(
            outcome_of(&api("invalid_secret_key"), false),
            Some(ShareOutcome::NoSecretKey)
        );
        assert_eq!(
            outcome_of(&api("user_not_verified"), false),
            Some(ShareOutcome::NotVerified)
        );
        assert_eq!(
            outcome_of(&api("trade_not_found"), true),
            Some(ShareOutcome::RemovedOnUex)
        );
        assert!(matches!(
            outcome_of(&api("trade_not_found"), false),
            Some(ShareOutcome::Failed(_))
        ));
        assert!(matches!(
            outcome_of(&UexError::Network("x".into()), false),
            Some(ShareOutcome::Failed(r)) if r.contains("Not sent")
        ));
    }
}
