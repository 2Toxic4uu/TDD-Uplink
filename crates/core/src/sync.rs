//! When to call UEX (designed for a shared quota):
//! static data once per Patch with a Patch check once a day; prices at the
//! player's refresh interval while the app is open; a manual refresh at most once a minute.

use std::sync::Mutex;

use serde::Serialize;

use crate::store::{Store, StoreError, keys};
use crate::uex::{UexClient, UexError};

pub const PATCH_CHECK_EVERY: i64 = 24 * 60 * 60;
/// The default refresh interval.
pub const PRICES_EVERY: i64 = 30 * 60;
pub const MANUAL_MIN_GAP: i64 = 60;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct SyncState {
    pub patch: Option<String>,
    pub static_loaded_at: Option<i64>,
    pub patch_checked_at: Option<i64>,
    pub prices_loaded_at: Option<i64>,
}

impl SyncState {
    pub fn read(store: &Store) -> Result<Self, StoreError> {
        Ok(Self {
            patch: store.meta(keys::PATCH)?,
            static_loaded_at: store.meta_i64(keys::STATIC_LOADED_AT)?,
            patch_checked_at: store.meta_i64(keys::PATCH_CHECKED_AT)?,
            prices_loaded_at: store.meta_i64(keys::PRICES_LOADED_AT)?,
        })
    }

    /// Never loaded: load. Otherwise check for a new Patch once a day.
    pub fn patch_check_due(&self, now: i64) -> bool {
        self.static_loaded_at.is_none()
            || self
                .patch_checked_at
                .is_none_or(|t| now - t >= PATCH_CHECK_EVERY)
    }

    /// `every` is the player's refresh interval in seconds.
    pub fn prices_due(&self, now: i64, manual: bool, every: i64) -> bool {
        let gap = if manual { MANUAL_MIN_GAP } else { every };
        self.prices_loaded_at.is_none_or(|t| now - t >= gap)
    }

    /// Seconds until prices are next due, at most `every`.
    pub fn prices_wait(&self, now: i64, every: i64) -> i64 {
        self.prices_loaded_at
            .map_or(0, |t| (t + every - now).clamp(0, every))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Uex(#[from] UexError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Default, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub static_reloaded: bool,
    pub prices_reloaded: bool,
    pub patch: Option<String>,
}

/// Brings the cache up to date, calling UEX only for what is due.
/// The store lock is never held across a network call.
pub async fn sync(
    client: &UexClient,
    store: &Mutex<Store>,
    now: impl Fn() -> i64,
    manual: bool,
    every: i64,
) -> Result<SyncReport, SyncError> {
    let state = SyncState::read(&store.lock().expect("store lock"))?;
    let mut report = SyncReport {
        patch: state.patch.clone(),
        ..Default::default()
    };

    if state.patch_check_due(now()) {
        let live = client.game_versions().await?.live;
        if state.static_loaded_at.is_none() || state.patch.as_deref() != Some(live.as_str()) {
            let terminals = client.terminals().await?;
            let commodities = client.commodities().await?;
            let vehicles = client.vehicles().await?;
            store.lock().expect("store lock").replace_static(
                &live,
                &terminals,
                &commodities,
                &vehicles,
                now(),
            )?;
            report.static_reloaded = true;
        } else {
            store
                .lock()
                .expect("store lock")
                .set_meta(keys::PATCH_CHECKED_AT, &now().to_string())?;
        }
        report.patch = Some(live);
    }

    if state.prices_due(now(), manual, every) {
        let rows = client.prices_all().await?;
        store
            .lock()
            .expect("store lock")
            .replace_prices(&rows, now())?;
        report.prices_reloaded = true;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(at: i64) -> SyncState {
        SyncState {
            patch: Some("4.10.3".into()),
            static_loaded_at: Some(at),
            patch_checked_at: Some(at),
            prices_loaded_at: Some(at),
        }
    }

    #[test]
    fn first_start_loads_everything() {
        let s = SyncState::default();
        assert!(s.patch_check_due(0));
        assert!(s.prices_due(0, false, PRICES_EVERY));
    }

    #[test]
    fn patch_is_checked_once_a_day() {
        let s = loaded(1_000);
        assert!(!s.patch_check_due(1_000 + PATCH_CHECK_EVERY - 1));
        assert!(s.patch_check_due(1_000 + PATCH_CHECK_EVERY));
    }

    #[test]
    fn prices_due_at_the_players_interval_and_manual_at_most_once_a_minute() {
        let s = loaded(1_000);
        let hour = 60 * 60;
        assert!(!s.prices_due(1_000 + 40 * 60, false, hour));
        assert!(!s.prices_due(1_000 + hour - 1, false, hour));
        assert!(s.prices_due(1_000 + hour, false, hour));
        assert!(!s.prices_due(1_000 + 59, true, hour));
        assert!(s.prices_due(1_000 + 60, true, hour));
    }

    #[test]
    fn next_wait_ends_when_prices_become_due() {
        let s = loaded(10_000);
        let every = 30 * 60;
        assert_eq!(s.prices_wait(10_000 + 25 * 60, every), 5 * 60);
        assert_eq!(s.prices_wait(10_000, every), every);
        assert_eq!(s.prices_wait(10_000 + every + 5, every), 0);
        // The clock was set back: never sleep longer than the interval.
        assert_eq!(s.prices_wait(0, every), every);
    }

    /// Live: a fresh cache loads from UEX, and a second sync right after calls nothing.
    #[tokio::test]
    #[ignore]
    async fn live_sync_fills_an_empty_cache() {
        let client = UexClient::new(option_env!("UEX_APP_TOKEN").map(String::from));
        let store = Mutex::new(Store::open_in_memory().unwrap());
        let clock = || 1_000_000;
        let r = sync(&client, &store, clock, false, PRICES_EVERY)
            .await
            .unwrap();
        assert!(r.static_reloaded && r.prices_reloaded);
        {
            let s = store.lock().unwrap();
            assert!(s.terminals().unwrap().len() > 100);
            assert!(s.price_count().unwrap() > 1000);
        }
        let r = sync(&client, &store, clock, false, PRICES_EVERY)
            .await
            .unwrap();
        assert!(!r.static_reloaded && !r.prices_reloaded);
    }
}
