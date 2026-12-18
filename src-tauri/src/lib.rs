//! TDD Uplink app shell: Tauri commands and the background sync. All data work
//! lives in `uplink-core`; the Svelte UI only calls these commands.

mod folders;
mod scanner;
mod secrets;
mod sharer;
mod submitter;
mod updates;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::prelude::{BASE64_STANDARD, Engine};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{Emitter, Manager, State};
use tauri_specta::{Builder, collect_commands};
use tokio::sync::Notify;
use uplink_core::ledger::{self, Ledger, RunMark};
use uplink_core::routes::{
    CommodityIn, ObservationIn, PriceIn, RouteGroup, RouteQuery, Side, TerminalIn, group_routes,
    plan_routes,
};
use uplink_core::scan::image;
use uplink_core::scan::panel::Tab;
use uplink_core::scan::watch::Environment;
use uplink_core::store::{
    Commodity, CurrentTerminal, ObservationEdit, ObservationRow, Price, ScanSummary, Ship, Store,
    Terminal, Trade, TradeDefaults, TradeInput, Vehicle, keys,
};
use uplink_core::sync::{self, PRICES_EVERY, SyncReport, SyncState};
use uplink_core::uex::UexClient;

use scanner::Scanner;
use secrets::Secret;
use sharer::Sharer;
use submitter::Submitter;

const SETTINGS_KEY: &str = "settings";
const FIRST_START_DONE_KEY: &str = "first_start_done";
/// After a failed background sync, try again this much later.
const RETRY_AFTER_ERROR: Duration = Duration::from_secs(5 * 60);

struct AppState {
    store: Mutex<Store>,
    client: RwLock<Arc<UexClient>>,
    last_error: Mutex<Option<String>>,
    syncing: AtomicBool,
    /// Ends the background sync's sleep early.
    wake_sync: Notify,
}

impl AppState {
    fn client(&self) -> Arc<UexClient> {
        self.client.read().expect("client lock").clone()
    }

    /// Rebuild the client after the player changes their own app token.
    fn reload_client(&self) {
        *self.client.write().expect("client lock") =
            Arc::new(UexClient::new(secrets::effective_app_token()));
    }
}

type AppStateRef<'a> = State<'a, Arc<AppState>>;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub screenshots_live: Option<String>,
    pub screenshots_ptu: Option<String>,
    pub global_ini_live: Option<String>,
    pub global_ini_ptu: Option<String>,
    /// Price refresh interval; never below 30 min (UEX's own cache, shared quota).
    pub refresh_minutes: u32,
    /// "stable" or "beta"; `None` follows the installed build. Default so settings saved
    /// before this field existed still load (a load error falls back to all defaults).
    #[serde(default)]
    pub update_channel: Option<String>,
    /// Opt-in (#49): on Send, write the Visit's OCR misses to the shareable `ocr-misses` folder.
    #[serde(default)]
    pub collect_ocr_misses: bool,
    /// A new Session starts after a break this long (hours, 0 < h <= 24).
    #[serde(default = "default_session_gap_hours")]
    pub session_gap_hours: f64,
    /// New Trades start with "Share with UEX" ticked (#23). Off by default.
    #[serde(default)]
    pub share_trades_automatically: bool,
}

fn default_session_gap_hours() -> f64 {
    (ledger::SESSION_GAP_S / 3600) as f64
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            screenshots_live: None,
            screenshots_ptu: None,
            global_ini_live: None,
            global_ini_ptu: None,
            refresh_minutes: (PRICES_EVERY / 60) as u32,
            update_channel: None,
            collect_ocr_misses: false,
            session_gap_hours: default_session_gap_hours(),
            share_trades_automatically: false,
        }
    }
}

impl Settings {
    /// Trust boundary: values come from the UI.
    fn validated(self) -> Result<Self, String> {
        let opt = |v: Option<String>, f: fn(&str) -> Result<String, String>| {
            v.filter(|s| !s.trim().is_empty())
                .map(|s| f(&s))
                .transpose()
        };
        if !(30..=240).contains(&self.refresh_minutes) {
            return Err("Refresh interval must be between 30 and 240 minutes.".into());
        }
        if !(self.session_gap_hours > 0.0 && self.session_gap_hours <= 24.0) {
            return Err("Session break must be more than 0 and at most 24 hours.".into());
        }
        if let Some(c) = self.update_channel.as_deref()
            && c != "stable"
            && c != "beta"
        {
            return Err("Unknown update channel.".into());
        }
        Ok(Self {
            screenshots_live: opt(self.screenshots_live, folders::validate_dir)?,
            screenshots_ptu: opt(self.screenshots_ptu, folders::validate_dir)?,
            global_ini_live: opt(self.global_ini_live, folders::validate_file)?,
            global_ini_ptu: opt(self.global_ini_ptu, folders::validate_file)?,
            refresh_minutes: self.refresh_minutes,
            update_channel: self.update_channel,
            collect_ocr_misses: self.collect_ocr_misses,
            session_gap_hours: self.session_gap_hours,
            share_trades_automatically: self.share_trades_automatically,
        })
    }
}

impl Settings {
    fn screenshot_folders(&self) -> Vec<(Environment, std::path::PathBuf)> {
        [
            (Environment::Live, &self.screenshots_live),
            (Environment::Ptu, &self.screenshots_ptu),
        ]
        .into_iter()
        .filter_map(|(env, dir)| Some((env, dir.as_ref()?.into())))
        .collect()
    }
}

fn read_settings(store: &Store) -> Settings {
    store
        .meta(SETTINGS_KEY)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// The player's price refresh interval in seconds. Clamped again on read: a stored 0
/// would call UEX without pause.
fn refresh_secs(store: &Store) -> i64 {
    i64::from(read_settings(store).refresh_minutes.clamp(30, 240)) * 60
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub first_start_done: bool,
    pub patch: Option<String>,
    /// Unix seconds; the UI shows the age.
    pub static_loaded_at: Option<i64>,
    pub prices_loaded_at: Option<i64>,
    pub terminal_count: u32,
    pub commodity_count: u32,
    pub price_count: u32,
    pub has_secret_key: bool,
    pub has_own_app_token: bool,
    pub has_builtin_app_token: bool,
    pub syncing: bool,
    pub last_error: Option<String>,
    /// Scans waiting to be sent to UEX.
    pub sending: u32,
    /// Trades waiting to be shared with UEX (queued, no secret key, account not verified).
    pub shares_waiting: u32,
    /// Trades whose share failed or that were removed on UEX.
    pub shares_failed: u32,
    /// Environments whose screenshots folder is watched: "LIVE", "PTU".
    pub watching: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Suggestions {
    pub screenshots_live: Option<String>,
    pub screenshots_ptu: Option<String>,
    pub global_ini_live: Option<String>,
    pub global_ini_ptu: Option<String>,
}

#[tauri::command]
fn get_status(state: AppStateRef, scanner: State<Scanner>) -> Result<Status, String> {
    let s = state.store.lock().expect("store lock");
    let e = |e: uplink_core::store::StoreError| e.to_string();
    let (shares_waiting, shares_failed) = s.share_counts().map_err(e)?;
    Ok(Status {
        first_start_done: s.meta(FIRST_START_DONE_KEY).map_err(e)?.is_some(),
        patch: s.meta(keys::PATCH).map_err(e)?,
        static_loaded_at: s.meta_i64(keys::STATIC_LOADED_AT).map_err(e)?,
        prices_loaded_at: s.meta_i64(keys::PRICES_LOADED_AT).map_err(e)?,
        terminal_count: s.terminals().map_err(e)?.len() as u32,
        commodity_count: s.commodities().map_err(e)?.len() as u32,
        price_count: s.price_count().map_err(e)? as u32,
        has_secret_key: secrets::get(Secret::SecretKey).ok().flatten().is_some(),
        has_own_app_token: secrets::get(Secret::AppToken).ok().flatten().is_some(),
        has_builtin_app_token: secrets::builtin_app_token().is_some(),
        syncing: state.syncing.load(Ordering::Relaxed),
        last_error: state.last_error.lock().expect("error lock").clone(),
        sending: s.queued_count().map_err(e)? as u32,
        shares_waiting: shares_waiting as u32,
        shares_failed: shares_failed as u32,
        watching: scanner.watching(),
    })
}

#[tauri::command]
fn list_terminals(state: AppStateRef) -> Result<Vec<Terminal>, String> {
    state
        .store
        .lock()
        .expect("store lock")
        .terminals()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_commodities(state: AppStateRef) -> Result<Vec<Commodity>, String> {
    state
        .store
        .lock()
        .expect("store lock")
        .commodities()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_prices(state: AppStateRef) -> Result<Vec<Price>, String> {
    state
        .store
        .lock()
        .expect("store lock")
        .prices()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_routes(state: AppStateRef, query: RouteQuery) -> Result<Vec<RouteGroup>, String> {
    let s = state.store.lock().expect("store lock");
    let e = |e: uplink_core::store::StoreError| e.to_string();
    let prices: Vec<PriceIn> = s
        .prices()
        .map_err(e)?
        .into_iter()
        .map(|p| PriceIn {
            terminal_id: p.terminal_id,
            commodity_id: p.commodity_id,
            buy_price: p.buy_price,
            sell_price: p.sell_price,
            stock_scu: p.stock_scu,
            demand_scu: p.demand_scu,
            demand_avg_scu: p.demand_avg_scu,
            buy_avg: p.buy_avg,
            sell_avg: p.sell_avg,
            container_sizes: p.container_sizes,
            reported_at: p.reported_at,
        })
        .collect();
    let observations: Vec<ObservationIn> = s
        .live_observations()
        .map_err(e)?
        .into_iter()
        .map(|o| ObservationIn {
            terminal_id: o.terminal_id,
            commodity_id: o.commodity_id,
            side: if o.tab == "buy" {
                Side::Buy
            } else {
                Side::Sell
            },
            price: o.price,
            scu: o.scu,
            seen_at: o.seen_at,
        })
        .collect();
    let terminals: Vec<TerminalIn> = s
        .terminals()
        .map_err(e)?
        .into_iter()
        .map(|t| TerminalIn {
            id: t.id,
            star_system: t.star_system,
            max_container_size: t.max_container_size,
        })
        .collect();
    let commodities: Vec<CommodityIn> = s
        .commodities()
        .map_err(e)?
        .into_iter()
        .map(|c| CommodityIn {
            id: c.id,
            is_illegal: c.is_illegal,
            is_volatile: c.is_volatile,
        })
        .collect();
    // Trust boundary: the UI asks for a page of rows, not the whole table. Every Route is
    // planned first, so each row can list all its places to sell.
    let rows = query.limit.min(100);
    let all = RouteQuery {
        limit: usize::MAX,
        ..query
    };
    Ok(group_routes(
        plan_routes(&prices, &observations, &terminals, &commodities, &all),
        rows,
    ))
}

#[tauri::command]
fn list_ships(state: AppStateRef) -> Result<Vec<Ship>, String> {
    state
        .store
        .lock()
        .expect("store lock")
        .ships()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_vehicles(state: AppStateRef) -> Result<Vec<Vehicle>, String> {
    state
        .store
        .lock()
        .expect("store lock")
        .vehicles()
        .map_err(|e| e.to_string())
}

fn check_ship(name: &str, capacity_override: Option<u32>) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A Ship needs a name.".into());
    }
    if capacity_override.is_some_and(|c| !(1..=100_000).contains(&c)) {
        return Err("Capacity must be 1 to 100000 SCU.".into());
    }
    Ok(name.to_string())
}

#[tauri::command]
fn add_ship(
    state: AppStateRef,
    name: String,
    vehicle_id: Option<i64>,
    capacity_override: Option<u32>,
) -> Result<i64, String> {
    let name = check_ship(&name, capacity_override)?;
    state
        .store
        .lock()
        .expect("store lock")
        .add_ship(&name, vehicle_id, capacity_override)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn edit_ship(
    state: AppStateRef,
    id: i64,
    name: String,
    vehicle_id: Option<i64>,
    capacity_override: Option<u32>,
) -> Result<(), String> {
    let name = check_ship(&name, capacity_override)?;
    state
        .store
        .lock()
        .expect("store lock")
        .edit_ship(id, &name, vehicle_id, capacity_override)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_ship(state: AppStateRef, id: i64) -> Result<(), String> {
    state
        .store
        .lock()
        .expect("store lock")
        .remove_ship(id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn ship_trade_count(state: AppStateRef, id: i64) -> Result<u32, String> {
    let s = state.store.lock().expect("store lock");
    s.ship_trade_count(id).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_trades(state: AppStateRef) -> Result<Vec<Trade>, String> {
    state
        .store
        .lock()
        .expect("store lock")
        .trades()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_ledger(state: AppStateRef) -> Result<Ledger, String> {
    let s = state.store.lock().expect("store lock");
    let gap_s = (read_settings(&s).session_gap_hours * 3600.0) as i64;
    s.ledger(gap_s).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_run_mark(state: AppStateRef, trade_id: i64, mark: Option<RunMark>) -> Result<(), String> {
    let s = state.store.lock().expect("store lock");
    s.set_run_mark(trade_id, mark).map_err(|e| e.to_string())
}

#[tauri::command]
fn current_terminal(state: AppStateRef) -> Result<Option<CurrentTerminal>, String> {
    let s = state.store.lock().expect("store lock");
    s.current_terminal().map_err(|e| e.to_string())
}

#[tauri::command]
fn trade_defaults(state: AppStateRef, ship_id: Option<i64>) -> Result<TradeDefaults, String> {
    let s = state.store.lock().expect("store lock");
    s.trade_defaults(ship_id).map_err(|e| e.to_string())
}

// Input is validated in the store (SCU, price, known Ship/Terminal/commodity).
#[tauri::command]
fn add_trade(state: AppStateRef, sharer: State<Sharer>, trade: TradeInput) -> Result<i64, String> {
    let id = state
        .store
        .lock()
        .expect("store lock")
        .add_trade(&trade)
        .map_err(|e| e.to_string())?;
    sharer.wake();
    Ok(id)
}

#[tauri::command]
fn edit_trade(
    state: AppStateRef,
    sharer: State<Sharer>,
    id: i64,
    trade: TradeInput,
) -> Result<(), String> {
    state
        .store
        .lock()
        .expect("store lock")
        .edit_trade(id, &trade)
        .map_err(|e| e.to_string())?;
    sharer.wake();
    Ok(())
}

/// A Trade that is on UEX is removed there first; if that fails the Trade stays.
#[tauri::command]
async fn delete_trade(
    state: AppStateRef<'_>,
    sharer: State<'_, Sharer>,
    id: i64,
) -> Result<(), String> {
    let _no_import_meanwhile = sharer.lock().await;
    let target = state
        .store
        .lock()
        .expect("store lock")
        .uex_remove_target(id)
        .map_err(|e| e.to_string())?;
    if let Some(uex_id) = target {
        let key = secrets::get(Secret::SecretKey).ok().flatten().ok_or(
            "Add your UEX secret key in Settings first: this Trade is on UEX and must be removed there too.",
        )?;
        state
            .client()
            .user_trades_remove(&key, uex_id)
            .await
            .map_err(|e| uplink_core::submit::uex_failure(&e))?;
    }
    state
        .store
        .lock()
        .expect("store lock")
        .delete_trade(id)
        .map_err(|e| e.to_string())
}

/// Queues Trades for sharing with UEX; returns how many were queued.
#[tauri::command]
fn share_trades(state: AppStateRef, sharer: State<Sharer>, ids: Vec<i64>) -> Result<u32, String> {
    let n = state
        .store
        .lock()
        .expect("store lock")
        .share_trades(&ids)
        .map_err(|e| e.to_string())?;
    sharer.wake();
    Ok(n)
}

/// Local only: gives Unassigned Trades a Ship.
#[tauri::command]
fn assign_ship(state: AppStateRef, ids: Vec<i64>, ship_id: i64) -> Result<u32, String> {
    let s = state.store.lock().expect("store lock");
    s.assign_ship(&ids, ship_id).map_err(|e| e.to_string())
}

/// Local only: the Trades stay synced but leave Runs and Profit.
#[tauri::command]
fn keep_as_history(state: AppStateRef, ids: Vec<i64>) -> Result<u32, String> {
    let s = state.store.lock().expect("store lock");
    s.keep_as_history(&ids).map_err(|e| e.to_string())
}

/// Manual refresh: prices at most once a minute, static data only when due.
#[tauri::command]
async fn refresh_now(app: tauri::AppHandle, state: AppStateRef<'_>) -> Result<SyncReport, String> {
    run_sync(&app, state.inner(), true).await
}

#[tauri::command]
fn get_settings(state: AppStateRef) -> Settings {
    read_settings(&state.store.lock().expect("store lock"))
}

#[tauri::command]
fn save_settings(
    state: AppStateRef,
    scanner: State<Scanner>,
    settings: Settings,
) -> Result<Settings, String> {
    let settings = settings.validated()?;
    let json = serde_json::to_string(&settings).map_err(|e| e.to_string())?;
    {
        let store = state.store.lock().expect("store lock");
        let old_minutes = read_settings(&store).refresh_minutes;
        store
            .set_meta(SETTINGS_KEY, &json)
            .map_err(|e| e.to_string())?;
        // The running sleep was computed from the old interval.
        if settings.refresh_minutes != old_minutes {
            state.wake_sync.notify_one();
        }
    }
    scanner.watch(settings.screenshot_folders());
    Ok(settings)
}

#[tauri::command]
fn suggest_folders() -> Suggestions {
    Suggestions {
        screenshots_live: folders::suggest_screenshots("LIVE"),
        screenshots_ptu: folders::suggest_screenshots("PTU"),
        global_ini_live: folders::suggest_global_ini("LIVE"),
        global_ini_ptu: folders::suggest_global_ini("PTU"),
    }
}

#[tauri::command]
fn set_secret_key(
    app: tauri::AppHandle,
    state: AppStateRef,
    sharer: State<Sharer>,
    value: String,
) -> Result<(), String> {
    secrets::set(Secret::SecretKey, &value)?;
    sharer.start_up(app, state.inner().clone());
    Ok(())
}

#[tauri::command]
fn clear_secret_key() -> Result<(), String> {
    secrets::clear(Secret::SecretKey)
}

#[tauri::command]
fn set_own_app_token(state: AppStateRef, value: String) -> Result<(), String> {
    secrets::set(Secret::AppToken, &value)?;
    state.reload_client();
    Ok(())
}

#[tauri::command]
fn clear_own_app_token(state: AppStateRef) -> Result<(), String> {
    secrets::clear(Secret::AppToken)?;
    state.reload_client();
    Ok(())
}

#[tauri::command]
fn complete_first_start(state: AppStateRef) -> Result<(), String> {
    state
        .store
        .lock()
        .expect("store lock")
        .set_meta(FIRST_START_DONE_KEY, &now().to_string())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_data_folder(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

fn ocr_misses_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("ocr-misses"))
}

#[tauri::command]
fn open_ocr_misses_folder(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let dir = ocr_misses_dir(&app)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// UTC calendar date of a Unix time as YYYY-MM-DD (Howard Hinnant's days-to-civil).
fn utc_date(t: i64) -> String {
    let z = t.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The opt-in OCR-miss collection (#49): appends the misses of these just-queued Scans to
/// `ocr-misses/<UTC date>/misses.jsonl`, with each Scan's panel crop next to it. The files
/// are made to be shared: no path, time or id of the player's system, only the crop, what
/// the OCR read and what the player corrected it to. Runs off the UI thread; a failure only
/// logs, the Send itself already happened.
fn collect_ocr_misses(app: &tauri::AppHandle, store: &Store, ids: &[i64]) -> Result<(), String> {
    use std::io::Write;
    let e = |e: uplink_core::store::StoreError| e.to_string();
    let mut scans = Vec::new();
    // shortcut: a Scan sent again after a failed send is collected twice; dedupe if it matters.
    for id in store.queued(ids).map_err(e)? {
        let misses = store.ocr_misses(id).map_err(e)?;
        if !misses.is_empty() {
            scans.push((misses, store.scan_source(id).map_err(e)?));
        }
    }
    if scans.is_empty() {
        return Ok(());
    }
    let patch = store.meta(keys::PATCH).map_err(e)?;
    let version = app.package_info().version.to_string();
    let dir = ocr_misses_dir(app)?.join(utc_date(now()));
    tauri::async_runtime::spawn_blocking(move || {
        let written = (|| -> Result<(), String> {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let mut lines = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("misses.jsonl"))
                .map_err(|e| e.to_string())?;
            for (misses, source) in scans {
                // A screenshot deleted since keeps its misses, without a crop.
                let crop =
                    match source.and_then(|(path, rect)| Some((image::open(path).ok()?, rect))) {
                        Some((shot, [x0, y0, x1, y1])) => {
                            let name = (1..)
                                .map(|n| format!("{n:04}.jpg"))
                                .find(|n| !dir.join(n).exists())
                                .expect("a free name");
                            image::imageops::crop_imm(&shot.to_rgb8(), x0, y0, x1 - x0, y1 - y0)
                                .to_image()
                                .save(dir.join(&name))
                                .map_err(|e| e.to_string())?;
                            Some(name)
                        }
                        None => None,
                    };
                #[derive(Serialize)]
                struct Line<'a> {
                    app_version: &'a str,
                    patch: &'a Option<String>,
                    crop: &'a Option<String>,
                    #[serde(flatten)]
                    miss: &'a uplink_core::store::OcrMiss,
                }
                for miss in &misses {
                    let line = Line {
                        app_version: &version,
                        patch: &patch,
                        crop: &crop,
                        miss,
                    };
                    let json = serde_json::to_string(&line).map_err(|e| e.to_string())?;
                    writeln!(lines, "{json}").map_err(|e| e.to_string())?;
                }
            }
            Ok(())
        })();
        if let Err(err) = written {
            eprintln!("ocr misses: {err}");
        }
    });
    Ok(())
}

/// One sync at a time; a second caller gets an error instead of a parallel UEX call.
async fn run_sync(
    app: &tauri::AppHandle,
    state: &Arc<AppState>,
    manual: bool,
) -> Result<SyncReport, String> {
    if state.syncing.swap(true, Ordering::AcqRel) {
        return Err("A refresh is already running.".into());
    }
    let _ = app.emit("data-changed", ());
    let client = state.client();
    let every = refresh_secs(&state.store.lock().expect("store lock"));
    let result = sync::sync(&client, &state.store, now, manual, every).await;
    state.syncing.store(false, Ordering::Release);
    *state.last_error.lock().expect("error lock") = result.as_ref().err().map(|e| e.to_string());
    let _ = app.emit("data-changed", ());
    result.map_err(|e| e.to_string())
}

/// Sleeps between syncs (no polling); each sync calls UEX only for what is due.
async fn background_sync(app: tauri::AppHandle, state: Arc<AppState>) {
    loop {
        let wait = match run_sync(&app, &state, false).await {
            // Until the prices are due again: they may be older than this sync.
            Ok(_) => {
                let store = state.store.lock().expect("store lock");
                SyncState::read(&store).map_or(RETRY_AFTER_ERROR, |s| {
                    Duration::from_secs(s.prices_wait(now(), refresh_secs(&store)) as u64)
                })
            }
            Err(_) => RETRY_AFTER_ERROR,
        };
        // A timeout is the normal case; a wake-up means the interval changed.
        let _ = tokio::time::timeout(wait, state.wake_sync.notified()).await;
    }
}

#[tauri::command]
fn list_scans(state: AppStateRef) -> Result<Vec<ScanSummary>, String> {
    let s = state.store.lock().expect("store lock");
    s.scans().map_err(|e| e.to_string())
}

#[tauri::command]
fn scan_observations(state: AppStateRef, id: i64) -> Result<Vec<ObservationRow>, String> {
    let s = state.store.lock().expect("store lock");
    s.observations(id).map_err(|e| e.to_string())
}

/// The Scan's panel (`full` false) or the whole screenshot sent to UEX (`full` true) as a
/// JPEG data URL, read from the screenshot on disk.
#[tauri::command]
async fn scan_image(state: AppStateRef<'_>, id: i64, full: bool) -> Result<String, String> {
    let source = state
        .store
        .lock()
        .expect("store lock")
        .scan_source(id)
        .map_err(|e| e.to_string())?;
    let Some((path, [x0, y0, x1, y1])) = source else {
        return Err("Scan not found.".into());
    };
    tauri::async_runtime::spawn_blocking(move || {
        let shot = image::open(&path)
            .map_err(|_| "The screenshot file is gone.".to_string())?
            .to_rgb8();
        let out = if full {
            shot
        } else {
            image::imageops::crop_imm(&shot, x0, y0, x1 - x0, y1 - y0).to_image()
        };
        let mut jpeg = Vec::new();
        out.write_to(
            &mut std::io::Cursor::new(&mut jpeg),
            image::ImageFormat::Jpeg,
        )
        .map_err(|e| e.to_string())?;
        Ok(format!(
            "data:image/jpeg;base64,{}",
            BASE64_STANDARD.encode(jpeg)
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Trust boundary: `tab` comes from the UI.
#[tauri::command]
fn edit_scan(
    state: AppStateRef,
    id: i64,
    terminal_id: Option<i64>,
    tab: Option<String>,
) -> Result<(), String> {
    let tab = match tab.as_deref() {
        None => None,
        Some("buy") => Some(Tab::Buy),
        Some("sell") => Some(Tab::Sell),
        Some(_) => return Err("Unknown tab.".into()),
    };
    let s = state.store.lock().expect("store lock");
    s.edit_scan(id, terminal_id, tab).map_err(|e| e.to_string())
}

/// Trust boundary: values come from the UI.
#[tauri::command]
fn edit_observation(
    state: AppStateRef,
    scan_id: i64,
    position: u32,
    edit: ObservationEdit,
) -> Result<(), String> {
    if edit.level.is_some_and(|l| !(1..=7).contains(&l)) {
        return Err("Unknown inventory level.".into());
    }
    if edit.price == Some(0) {
        return Err("A price can't be ¤0.".into());
    }
    let s = state.store.lock().expect("store lock");
    s.edit_observation(scan_id, position, &edit)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn confirm_observation(state: AppStateRef, scan_id: i64, position: u32) -> Result<(), String> {
    let s = state.store.lock().expect("store lock");
    s.confirm_observation(scan_id, position)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_observation(state: AppStateRef, scan_id: i64, position: u32) -> Result<(), String> {
    let s = state.store.lock().expect("store lock");
    s.delete_observation(scan_id, position)
        .map_err(|e| e.to_string())
}

/// Trust boundary: a row the player adds by hand needs a commodity and a price.
#[tauri::command]
fn add_observation(state: AppStateRef, scan_id: i64, edit: ObservationEdit) -> Result<(), String> {
    if edit.commodity_id.is_none() {
        return Err("Pick a commodity.".into());
    }
    if edit.level.is_some_and(|l| !(1..=7).contains(&l)) {
        return Err("Unknown inventory level.".into());
    }
    if edit.price.is_none_or(|p| p == 0) {
        return Err("Enter a price above ¤0.".into());
    }
    let s = state.store.lock().expect("store lock");
    // A second row of a commodity would be a duplicate and never sent; the fix goes in the first.
    let rows = s.observations(scan_id).map_err(|e| e.to_string())?;
    if rows.iter().any(|o| o.commodity_id == edit.commodity_id) {
        return Err("This screenshot has this commodity already; edit that row.".into());
    }
    match s.add_observation(scan_id, &edit) {
        Ok(true) => Ok(()),
        Ok(false) => Err("This screenshot can't be edited any more.".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Queues Scans for sending to UEX; returns how many were queued (only those with a
/// Terminal and tab that aren't sent yet).
#[tauri::command]
fn send_scans(
    app: tauri::AppHandle,
    state: AppStateRef,
    submitter: State<Submitter>,
    ids: Vec<i64>,
) -> Result<u32, String> {
    let queued = {
        let mut store = state.store.lock().expect("store lock");
        let queued = store.queue_scans(&ids).map_err(|e| e.to_string())?;
        // Before the Submitter can pick them up, while they're still 'queued'.
        if read_settings(&store).collect_ocr_misses
            && let Err(err) = collect_ocr_misses(&app, &store, &ids)
        {
            eprintln!("ocr misses: {err}");
        }
        queued
    };
    submitter.wake();
    let _ = app.emit("scans-changed", ());
    Ok(queued)
}

/// The player confirmed the guessed Terminal of these Scans (a Visit's "Confirm Terminal").
#[tauri::command]
fn confirm_terminals(state: AppStateRef, ids: Vec<i64>) -> Result<(), String> {
    let mut s = state.store.lock().expect("store lock");
    s.confirm_terminals(&ids).map_err(|e| e.to_string())
}

#[tauri::command]
fn discard_scan(state: AppStateRef, id: i64) -> Result<(), String> {
    let mut s = state.store.lock().expect("store lock");
    s.discard_scan(id).map_err(|e| e.to_string())
}

fn specta_builder() -> Builder<tauri::Wry> {
    // Ids and Unix-second timestamps stay far below 2^53, so i64 as `number` is exact.
    Builder::<tauri::Wry>::new()
        .dangerously_cast_bigints_to_number()
        .commands(collect_commands![
            get_status,
            list_terminals,
            list_commodities,
            list_prices,
            list_routes,
            list_ships,
            list_vehicles,
            add_ship,
            edit_ship,
            remove_ship,
            ship_trade_count,
            list_trades,
            trade_defaults,
            current_terminal,
            get_ledger,
            set_run_mark,
            add_trade,
            edit_trade,
            delete_trade,
            share_trades,
            assign_ship,
            keep_as_history,
            refresh_now,
            get_settings,
            save_settings,
            suggest_folders,
            set_secret_key,
            clear_secret_key,
            set_own_app_token,
            clear_own_app_token,
            complete_first_start,
            open_data_folder,
            open_ocr_misses_folder,
            list_scans,
            scan_observations,
            scan_image,
            edit_scan,
            edit_observation,
            delete_observation,
            confirm_observation,
            add_observation,
            confirm_terminals,
            discard_scan,
            send_scans,
            updates::update_check,
            updates::update_install,
        ])
}

/// Writes `src/lib/bindings.ts`; run by `cargo test` so the TS types never drift.
pub fn export_bindings() {
    specta_builder()
        .export(
            specta_typescript::Typescript::default().header(
                "// @ts-nocheck\n// Generated by tauri-specta from src-tauri. Do not edit.\n",
            ),
            concat!(env!("CARGO_MANIFEST_DIR"), "/../src/lib/bindings.ts"),
        )
        .expect("export TypeScript bindings");
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = specta_builder();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        // Saves the window's position and size on close and restores them on start.
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Pending::default())
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app)?;
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let store = Store::open(&dir.join("cache.sqlite"))?;
            let state = Arc::new(AppState {
                store: Mutex::new(store),
                client: RwLock::new(Arc::new(UexClient::new(secrets::effective_app_token()))),
                last_error: Mutex::new(None),
                syncing: AtomicBool::new(false),
                wake_sync: Notify::new(),
            });
            app.manage(state.clone());
            let scanner = Scanner::start(
                app.handle().clone(),
                state.clone(),
                app.path().resource_dir()?.join("ocr"),
            );
            scanner.watch(
                read_settings(&state.store.lock().expect("store lock")).screenshot_folders(),
            );
            app.manage(scanner);
            app.manage(Submitter::start(app.handle().clone(), state.clone()));
            let sharer = Sharer::start(app.handle().clone(), state.clone());
            sharer.start_up(app.handle().clone(), state.clone());
            app.manage(sharer);
            tauri::async_runtime::spawn(background_sync(app.handle().clone(), state));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_typescript_bindings() {
        export_bindings();
    }

    #[test]
    fn utc_date_names_the_play_day_folder() {
        assert_eq!(utc_date(0), "1970-01-01");
        assert_eq!(utc_date(951_782_400), "2000-02-29");
        assert_eq!(utc_date(1_797_202_902), "2026-12-13");
        assert_eq!(utc_date(-1), "1969-12-31");
    }

    #[test]
    fn settings_saved_before_update_channel_still_load() {
        let old = r#"{"screenshotsLive":"C:\\shots","screenshotsPtu":null,"globalIniLive":null,
            "globalIniPtu":null,"refreshMinutes":45}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(
            (s.screenshots_live.as_deref(), s.update_channel),
            (Some("C:\\shots"), None)
        );
        let mut s = Settings {
            update_channel: Some("nightly".into()),
            ..Settings::default()
        };
        assert!(s.clone().validated().is_err());
        s.update_channel = Some("beta".into());
        assert!(s.validated().is_ok());
    }

    #[test]
    fn settings_validation() {
        let mut s = Settings::default();
        assert!(s.clone().validated().is_ok());
        s.refresh_minutes = 5;
        assert!(s.clone().validated().is_err());
        s.refresh_minutes = 30;
        s.session_gap_hours = 0.0;
        assert!(s.clone().validated().is_err());
        s.session_gap_hours = 2.0;
        s.screenshots_live = Some("   ".into());
        assert_eq!(s.clone().validated().unwrap().screenshots_live, None);
        s.global_ini_live = Some("Z:\\definitely\\missing\\global.ini".into());
        assert!(s.validated().is_err());
    }
}
