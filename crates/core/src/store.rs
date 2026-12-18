//! SQLite cache for UEX data, plus small key/value settings. UEX naming is
//! translated here, at the boundary, so the rest of the app speaks from the
//! player's side (Buy Price = what the player pays).

use rusqlite::{Connection, OptionalExtension, params};
use rusqlite_migration::{M, Migrations};
use serde::Serialize;

use crate::ledger::{self, Ledger, RunMark};
use crate::routes::Demand;
use crate::scan::Scan;
use crate::scan::panel::Tab;
use crate::scan::watch::Environment;
use crate::share::{self, ImportSummary, MergeOp, ShareJob, ShareOutcome};
use crate::uex::types::{UexCommodity, UexPriceRow, UexTerminal, UexUserTrade, UexVehicle};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("database migration failed: {0}")]
    Migration(#[from] rusqlite_migration::Error),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

const MIGRATIONS: &[M<'static>] = &[
    M::up(
        "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
     CREATE TABLE terminals (
       id INTEGER PRIMARY KEY, name TEXT NOT NULL, displayname TEXT, kind TEXT NOT NULL,
       star_system TEXT, planet TEXT, moon TEXT, station TEXT, city TEXT, outpost TEXT,
       is_available_live INTEGER NOT NULL);
     CREATE TABLE commodities (
       id INTEGER PRIMARY KEY, name TEXT NOT NULL, code TEXT NOT NULL, kind TEXT,
       weight_scu REAL, is_raw INTEGER NOT NULL, is_illegal INTEGER NOT NULL,
       is_available_live INTEGER NOT NULL);
     CREATE TABLE vehicles (
       id INTEGER PRIMARY KEY, name TEXT NOT NULL, name_full TEXT NOT NULL, scu REAL NOT NULL,
       is_spaceship INTEGER NOT NULL);
     CREATE TABLE prices (
       terminal_id INTEGER NOT NULL, commodity_id INTEGER NOT NULL,
       buy_price REAL, sell_price REAL, stock_scu REAL, demand_scu REAL,
       stock_level INTEGER, demand_level INTEGER, reported_at INTEGER NOT NULL,
       PRIMARY KEY (terminal_id, commodity_id));",
    ),
    // Scans keep only what was read and matched, never the screenshot itself (the file stays
    // where the game wrote it). Confidences are 0-1; NULL means the field wasn't read.
    M::up(
        "CREATE TABLE scans (
       id INTEGER PRIMARY KEY, environment TEXT NOT NULL, path TEXT NOT NULL UNIQUE,
       taken_at INTEGER NOT NULL, tab TEXT, inventory TEXT, terminal_id INTEGER,
       inventory_is_ship INTEGER NOT NULL,
       panel_x0 INTEGER NOT NULL, panel_y0 INTEGER NOT NULL,
       panel_x1 INTEGER NOT NULL, panel_y1 INTEGER NOT NULL);
     CREATE TABLE observations (
       scan_id INTEGER NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
       position INTEGER NOT NULL, name_read TEXT NOT NULL,
       commodity_id INTEGER, name_match REAL NOT NULL,
       scu INTEGER, scu_confidence REAL, level INTEGER, level_confidence REAL,
       price INTEGER, price_confidence REAL,
       PRIMARY KEY (scan_id, position));",
    ),
    // Sending Scans to UEX. send_state: NULL (not sent), 'queued', 'sent', 'failed'.
    // `superseded`: an earlier Scan of the Visit has this commodity on the same tab (a duplicate).
    M::up(
        "ALTER TABLE scans ADD COLUMN send_state TEXT;
     ALTER TABLE scans ADD COLUMN send_error TEXT;
     ALTER TABLE scans ADD COLUMN sent_at INTEGER;
     ALTER TABLE observations ADD COLUMN superseded INTEGER NOT NULL DEFAULT 0;",
    ),
    // Visits (#7): a Scan without a Terminal takes the one of the Scan before it, unconfirmed.
    M::up("ALTER TABLE scans ADD COLUMN terminal_guessed INTEGER NOT NULL DEFAULT 0;"),
    // Routes: more UEX data and the player's Ships. Clearing the
    // load stamps makes the next sync refill the new columns.
    M::up(
        "ALTER TABLE prices ADD COLUMN buy_avg REAL;
     ALTER TABLE prices ADD COLUMN sell_avg REAL;
     ALTER TABLE prices ADD COLUMN demand_avg_scu REAL;
     ALTER TABLE prices ADD COLUMN container_sizes TEXT;
     ALTER TABLE terminals ADD COLUMN max_container_size INTEGER;
     ALTER TABLE commodities ADD COLUMN is_volatile_qt INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE commodities ADD COLUMN is_volatile_time INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE vehicles ADD COLUMN container_sizes TEXT;
     CREATE TABLE ships (
       id INTEGER PRIMARY KEY, name TEXT NOT NULL, vehicle_id INTEGER, capacity_scu INTEGER);
     DELETE FROM meta WHERE key IN ('static_loaded_at', 'prices_loaded_at');",
    ),
    // Rows the player added by hand for a commodity the OCR missed (#12).
    M::up("ALTER TABLE observations ADD COLUMN by_hand INTEGER NOT NULL DEFAULT 0;"),
    // The player changed the price: the plausibility flag (#16) no longer applies. Confidence
    // can't tell an edit from a clean read, both are 1.0.
    M::up("ALTER TABLE observations ADD COLUMN price_edited INTEGER NOT NULL DEFAULT 0;"),
    // Quantum Ledger Trades (#21). kind: 'buy' | 'sell' | 'write_off' (no Terminal, no price).
    // `uex_id` is the id UEX gave the Trade once shared (#23). Removing a Ship keeps its Trades
    // (ship_id NULL: Unassigned, #23).
    M::up(
        "CREATE TABLE trades (
       id INTEGER PRIMARY KEY, ship_id INTEGER REFERENCES ships(id) ON DELETE SET NULL,
       terminal_id INTEGER, commodity_id INTEGER NOT NULL, kind TEXT NOT NULL,
       scu INTEGER NOT NULL, price REAL, traded_at INTEGER NOT NULL,
       environment TEXT NOT NULL, patch TEXT, kept_back INTEGER NOT NULL DEFAULT 0,
       uex_id INTEGER);",
    ),
    // The player's correction of where a Run begins (#22): 'split' | 'merge'.
    M::up("ALTER TABLE trades ADD COLUMN run_mark TEXT;"),
    // What the OCR read, kept as read for the OCR-miss loop (#49): edits and deletes change
    // `observations` only. A row here pairs with the observation at the same position unless
    // that one is `by_hand` (a by-hand row can reuse a deleted row's position); no
    // observation means the player deleted the row. Scans read before this have none.
    M::up(
        "CREATE TABLE ocr_reads (
       scan_id INTEGER NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
       position INTEGER NOT NULL, name_read TEXT NOT NULL,
       commodity_id INTEGER, name_match REAL NOT NULL,
       scu INTEGER, scu_confidence REAL, level INTEGER, level_confidence REAL,
       price INTEGER, price_confidence REAL,
       PRIMARY KEY (scan_id, position));",
    ),
    // Cargo auto-load fee of a Buy or Sell, whole aUEC (#35).
    M::up("ALTER TABLE trades ADD COLUMN fee INTEGER;"),
    // Sharing Trades with UEX (#23). `share`: NULL (local, never shared) or a ShareState.
    // `kept_back` stays in the table but is no longer read or written (sharing is opt-in now).
    // `modified_at`: the player's last local edit; `uex_modified_at`: UEX's date_modified last
    // merged or sent. `history`: an imported Trade kept outside Runs and Profit.
    M::up(
        "ALTER TABLE trades ADD COLUMN share TEXT;
     ALTER TABLE trades ADD COLUMN share_error TEXT;
     ALTER TABLE trades ADD COLUMN history INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE trades ADD COLUMN modified_at INTEGER;
     ALTER TABLE trades ADD COLUMN uex_modified_at INTEGER;",
    ),
    // The player signed off a flagged row as read right (#46); see `FLAGGED`.
    M::up("ALTER TABLE observations ADD COLUMN checked INTEGER NOT NULL DEFAULT 0;"),
];

/// Scans of one Terminal each taken within this many seconds of the previous one form a
/// Visit; `src/lib/scan-groups.ts` uses the same gap.
pub const VISIT_GAP_S: i64 = 15 * 60;

/// Meta keys used by the sync policy.
pub mod keys {
    pub const PATCH: &str = "patch";
    pub const STATIC_LOADED_AT: &str = "static_loaded_at";
    pub const PATCH_CHECKED_AT: &str = "patch_checked_at";
    pub const PRICES_LOADED_AT: &str = "prices_loaded_at";
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Terminal {
    pub id: i64,
    /// The short name the game shows ("Baijini Point"); several Terminals can share it.
    pub name: String,
    /// UEX's unique name ("Admin - Baijini Point").
    pub full_name: String,
    pub kind: String,
    /// "Stanton › ArcCorp › Area 18": star system down to station, city or outpost.
    pub location: String,
    pub star_system: Option<String>,
    /// Largest container (SCU) the Terminal takes.
    pub max_container_size: Option<u32>,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Commodity {
    pub id: i64,
    pub name: String,
    pub code: String,
    pub kind: Option<String>,
    pub is_raw: bool,
    pub is_illegal: bool,
    /// Volatile in quantum travel or over time.
    pub is_volatile: bool,
}

/// A Reported Price row from the player's side: Buy Price and Stock where the player buys,
/// Sell Price and Demand where the player sells. `None` means not traded that way here.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Price {
    pub terminal_id: i64,
    pub commodity_id: i64,
    pub buy_price: Option<f64>,
    pub sell_price: Option<f64>,
    pub stock_scu: Option<f64>,
    pub demand_scu: Option<f64>,
    /// UEX levels 1-7, as on the Shop Inventory.
    pub stock_level: Option<i64>,
    pub demand_level: Option<i64>,
    /// Unix seconds of the UEX report this price comes from.
    pub reported_at: i64,
    /// UEX's average Buy and Sell Price over its reports.
    pub buy_avg: Option<f64>,
    pub sell_avg: Option<f64>,
    /// Typical Demand in SCU.
    pub demand_avg_scu: Option<f64>,
    /// What to show for Demand; `demand_scu` stays as UEX reported it.
    pub demand: Option<Demand>,
    /// Container sizes (SCU) the Terminal trades this commodity in.
    pub container_sizes: Vec<u32>,
}

/// A vessel model the player can pick for a Ship.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Vehicle {
    pub id: i64,
    pub name: String,
    pub scu: Option<u32>,
    pub container_sizes: Vec<u32>,
}

/// One of the player's Ships.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Ship {
    pub id: i64,
    pub name: String,
    pub vehicle_id: Option<i64>,
    pub model_name: Option<String>,
    /// The player's own cargo capacity (SCU); `None` uses the model's.
    pub capacity_override: Option<u32>,
    /// Effective capacity: the override, else the model's SCU if known.
    pub capacity_scu: Option<u32>,
    pub container_sizes: Vec<u32>,
}

/// The newest LIVE Observation of a commodity on one Shop Inventory tab at a Terminal.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ObservedPrice {
    pub terminal_id: i64,
    pub commodity_id: i64,
    /// "buy" or "sell".
    pub tab: String,
    pub price: f64,
    pub scu: Option<f64>,
    pub seen_at: i64,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TradeKind {
    Buy,
    Sell,
    WriteOff,
}

impl TradeKind {
    fn db(self) -> &'static str {
        match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
            Self::WriteOff => "write_off",
        }
    }
    fn from_db(s: &str) -> Self {
        match s {
            "buy" => Self::Buy,
            "sell" => Self::Sell,
            _ => Self::WriteOff,
        }
    }
}

/// Where a Trade stands with UEX; `None` on a Trade means local, never shared.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ShareState {
    /// To send: an add when the Trade has no `uex_id`, an edit when it has.
    Queued,
    Shared,
    NoSecretKey,
    NotVerified,
    /// UEX refused or the call failed; the reason is in `share_error`.
    Failed,
    /// Shared once, gone from UEX.
    RemovedOnUex,
}

impl ShareState {
    pub fn db(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Shared => "shared",
            Self::NoSecretKey => "no_secret_key",
            Self::NotVerified => "not_verified",
            Self::Failed => "failed",
            Self::RemovedOnUex => "removed_on_uex",
        }
    }
    pub fn from_db(s: &str) -> Option<Self> {
        match s {
            "queued" => Some(Self::Queued),
            "shared" => Some(Self::Shared),
            "no_secret_key" => Some(Self::NoSecretKey),
            "not_verified" => Some(Self::NotVerified),
            "failed" => Some(Self::Failed),
            "removed_on_uex" => Some(Self::RemovedOnUex),
            _ => None,
        }
    }
}

/// One logged Trade.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Trade {
    pub id: i64,
    /// `None`: the Ship was removed (Unassigned).
    pub ship_id: Option<i64>,
    /// `None` for a Write-off.
    pub terminal_id: Option<i64>,
    pub commodity_id: i64,
    pub kind: TradeKind,
    pub scu: u32,
    /// Per SCU; `None` for a Write-off.
    pub price: Option<f64>,
    /// Cargo auto-load fee in whole aUEC; local only, UEX user_trades has no fee field.
    pub fee: Option<u32>,
    pub traded_at: i64,
    /// "LIVE" or "PTU".
    pub environment: String,
    pub patch: Option<String>,
    /// `None`: local, never shared.
    pub share: Option<ShareState>,
    /// Why a share failed.
    pub share_error: Option<String>,
    /// Kept as history: outside Runs and Profit (only Unassigned Trades).
    pub history: bool,
    pub uex_id: Option<i64>,
    /// Where the player split or merged Runs at this Trade (#22).
    pub run_mark: Option<RunMark>,
}

/// What the player types into the Trade form.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeInput {
    pub ship_id: i64,
    pub terminal_id: Option<i64>,
    pub commodity_id: i64,
    pub kind: TradeKind,
    pub scu: u32,
    pub price: Option<f64>,
    /// Cargo auto-load fee in whole aUEC; local only, UEX user_trades has no fee field.
    pub fee: Option<u32>,
    /// Unix seconds (not milliseconds).
    pub traded_at: i64,
    /// "LIVE" or "PTU".
    pub environment: String,
    /// Share with UEX. Ignored for PTU and Write-offs, which are never shared.
    pub share: bool,
}

/// Only LIVE Buys and Sells go to UEX; it has no Write-offs or Environment.
fn shareable(t: &TradeInput) -> bool {
    t.environment == "LIVE" && t.kind != TradeKind::WriteOff
}

fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The Terminal the player is at, and when they were last seen there (unix s).
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CurrentTerminal {
    pub terminal_id: i64,
    pub at: i64,
}

/// Pre-filled Trade form for one Ship; every field may be unknown.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TradeDefaults {
    pub ship_id: Option<i64>,
    pub terminal_id: Option<i64>,
    pub kind: TradeKind,
    /// For a Sell: the commodity the hold carries most of.
    pub commodity_id: Option<i64>,
    /// For a Sell: how much of it the hold has.
    pub scu: Option<u32>,
    pub price: Option<f64>,
    /// PTU only when the newest Scan is PTU and recent; else LIVE.
    pub environment: String,
}

fn parse_sizes(s: Option<String>) -> Vec<u32> {
    s.unwrap_or_default()
        .split(',')
        .filter_map(|p| p.trim().parse().ok())
        .collect()
}

fn non_empty(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|s| !s.is_empty())
}

/// A Scan in the review list.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub id: i64,
    /// "LIVE" or "PTU".
    pub environment: String,
    pub taken_at: i64,
    /// "buy", "sell", or `None` when the tab colors didn't tell.
    pub tab: Option<String>,
    pub inventory: Option<String>,
    pub terminal_id: Option<i64>,
    pub inventory_is_ship: bool,
    /// `terminal_id` was taken from the Scan before; the player hasn't confirmed it yet.
    pub terminal_guessed: bool,
    pub rows: u32,
    pub flagged: u32,
    /// Rows repeating an earlier read in the Visit; counted only while the Scan is editable.
    pub duplicates: u32,
    /// `None` (not sent), "queued", "sent" or "failed".
    pub send_state: Option<String>,
    /// UEX's or our reason when sending failed.
    pub send_error: Option<String>,
}

/// A queued Scan with the rows to send: those with a commodity and a price, minus any a
/// newer Scan of the same batch has on the same tab.
#[derive(Debug, Clone, PartialEq)]
pub struct QueuedScan {
    pub id: i64,
    pub environment: String,
    pub path: String,
    pub taken_at: i64,
    pub terminal_id: i64,
    pub tab: Tab,
    /// (commodity id, price, SCU, level)
    pub rows: Vec<(i64, u32, Option<u32>, Option<u8>)>,
    /// Rows with a commodity and a price that duplicate an earlier read in the Visit.
    pub superseded: u32,
}

/// One Observation of a Scan, as the review screen shows it.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ObservationRow {
    pub position: u32,
    pub name_read: String,
    pub commodity_id: Option<i64>,
    pub scu: Option<u32>,
    /// UEX level 1 (Out of Stock) to 7 (Maximum Inventory).
    pub level: Option<u8>,
    pub price: Option<u32>,
    /// Some field is missing or read with low confidence: highlight it in review.
    pub flagged: bool,
    /// The same commodity on the same tab was read earlier in this Visit: never sent.
    pub duplicate: bool,
    /// The player added this row; it was not read from the screenshot.
    pub by_hand: bool,
    /// The price this row's read price is checked against (see `FLAGGED`), and when UEX
    /// reported it (unix s). None once the player edited the price, and on a row added by hand.
    pub uex_price: Option<u32>,
    pub uex_reported_at: Option<i64>,
}

/// One row the OCR got wrong (see `Store::ocr_misses`); written to the shareable
/// OCR-miss files only.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OcrMiss {
    pub environment: String,
    pub tab: Option<String>,
    pub terminal: Option<String>,
    pub position: u32,
    /// What the OCR read; None for a row the player added by hand (the OCR missed it).
    pub read: Option<RowRead>,
    /// The row now; None when the player deleted it.
    pub now: Option<RowRead>,
}

/// A row's values; `level` is UEX's 1 (Out of Stock) to 7 (Maximum Inventory).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RowRead {
    pub name_read: String,
    pub commodity_id: Option<i64>,
    pub commodity: Option<String>,
    pub scu: Option<u32>,
    pub level: Option<u8>,
    pub price: Option<u32>,
}

/// The player's corrected values for one Observation.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ObservationEdit {
    pub commodity_id: Option<i64>,
    pub scu: Option<u32>,
    pub level: Option<u8>,
    pub price: Option<u32>,
}

/// The price an Observation's read price (`o`, joined to its Scan `s`) is checked against, as
/// one row `(ref, at)`: the Reported Price for the Terminal, commodity and tab, else UEX's
/// average, and when UEX reported it. None for a price the player edited (`price_edited`), a row
/// added by hand, no tab or no reference. A macro so `concat!` can build `FLAGGED` from it.
macro_rules! price_reference {
    () => {
        "SELECT ref, at FROM (
           SELECT CASE s.tab WHEN 'buy' THEN COALESCE(p.buy_price, p.buy_avg)
                             WHEN 'sell' THEN COALESCE(p.sell_price, p.sell_avg) END AS ref,
                  p.reported_at AS at
           FROM prices p WHERE p.terminal_id = s.terminal_id AND p.commodity_id = o.commodity_id
             AND NOT (o.price_edited OR o.by_hand))
         WHERE ref > 0"
    };
}

/// When an Observation (`o`, joined to its Scan `s`) needs the player's eye. Values the player
/// edited have confidence 1. A price read from the screenshot is also flagged, whatever its
/// confidence, when it is over 2x or under 1/2 of its `price_reference` (a misread digit passes
/// OCR confidence). The review screen applies the same rule to show UEX's price (`uex_price`).
/// A row the player confirmed (`checked`, only possible with every value) is never flagged.
const FLAGGED: &str = concat!(
    "(NOT o.checked AND (o.commodity_id IS NULL OR o.name_match < 0.9
    OR o.scu IS NULL OR o.scu_confidence < 0.8 OR o.level IS NULL OR o.level_confidence < 0.8
    OR o.price IS NULL OR o.price_confidence < 0.8
    OR EXISTS (SELECT 1 FROM (",
    price_reference!(),
    ") WHERE o.price > 2 * ref OR o.price * 2 < ref)))"
);

/// A Scan can be edited until it is queued for sending, and again after sending failed.
const EDITABLE: &str = "(send_state IS NULL OR send_state = 'failed')";

/// Rows `(scan_id, position)` that duplicate an earlier read in the Visit of `scan_id`. A Visit
/// is the Scans of one Environment and Terminal, each within `VISIT_GAP_S` of the one before.
/// The first read (earliest Scan by `taken_at`, then id; then position) of a commodity on a tab
/// wins, whatever was ticked or sent already. Other Terminals never matter.
fn visit_duplicates(
    conn: &Connection,
    scan_id: i64,
) -> Result<std::collections::HashSet<(i64, u32)>> {
    let mut dups = std::collections::HashSet::new();
    let Some((env, terminal)) = conn
        .query_row(
            "SELECT environment, terminal_id FROM scans WHERE id = ?1",
            [scan_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)),
        )
        .optional()?
    else {
        return Ok(dups);
    };
    let Some(terminal) = terminal else {
        return Ok(dups);
    };
    let mut st = conn.prepare(
        "SELECT id, taken_at, tab FROM scans WHERE environment = ?1 AND terminal_id = ?2
         ORDER BY taken_at, id",
    )?;
    let all: Vec<(i64, i64, Option<String>)> = st
        .query_map(params![env, terminal], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut visit: Vec<&(i64, i64, Option<String>)> = Vec::new();
    for scan in &all {
        if visit.last().is_some_and(|l| scan.1 - l.1 > VISIT_GAP_S) {
            if visit.iter().any(|v| v.0 == scan_id) {
                break;
            }
            visit.clear();
        }
        visit.push(scan);
    }
    let mut seen = std::collections::HashSet::new();
    let mut rows = conn.prepare(
        "SELECT position, commodity_id FROM observations
         WHERE scan_id = ?1 AND commodity_id IS NOT NULL ORDER BY position",
    )?;
    for (id, _, tab) in visit {
        let Some(tab) = tab else { continue };
        let found: Vec<(u32, i64)> = rows
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (position, commodity) in found {
            if !seen.insert((tab.clone(), commodity)) {
                dups.insert((*id, position));
            }
        }
    }
    Ok(dups)
}

/// The prices column for a Shop Inventory tab; an unknown tab takes either side.
fn price_column(tab: Option<Tab>) -> &'static str {
    match tab {
        Some(Tab::Buy) => "buy_price",
        Some(Tab::Sell) => "sell_price",
        None => "COALESCE(buy_price, sell_price)",
    }
}

fn tab_text(tab: Tab) -> &'static str {
    match tab {
        Tab::Buy => "buy",
        Tab::Sell => "sell",
    }
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &std::path::Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Migrations::from_slice(MIGRATIONS).to_latest(&mut conn)?;
        Ok(Self { conn })
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn meta_i64(&self, key: &str) -> Result<Option<i64>> {
        Ok(self.meta(key)?.and_then(|v| v.parse().ok()))
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    /// Replaces all static data in one transaction, so a failed load keeps the old cache.
    pub fn replace_static(
        &mut self,
        patch: &str,
        terminals: &[UexTerminal],
        commodities: &[UexCommodity],
        vehicles: &[UexVehicle],
        now: i64,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute_batch("DELETE FROM terminals; DELETE FROM commodities; DELETE FROM vehicles;")?;
        {
            let mut ins = tx.prepare(
                "INSERT INTO terminals VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for t in terminals {
                ins.execute(params![
                    t.id,
                    t.name,
                    t.displayname,
                    t.kind,
                    t.star_system_name,
                    t.planet_name,
                    t.moon_name,
                    t.space_station_name,
                    t.city_name,
                    t.outpost_name,
                    t.is_available_live,
                    t.max_container_size.filter(|&m| m > 0)
                ])?;
            }
            let mut ins = tx.prepare(
                "INSERT INTO commodities VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for c in commodities {
                ins.execute(params![
                    c.id,
                    c.name,
                    c.code,
                    c.kind,
                    c.weight_scu,
                    c.is_raw,
                    c.is_illegal,
                    c.is_available_live,
                    c.is_volatile_qt,
                    c.is_volatile_time
                ])?;
            }
            let mut ins = tx.prepare("INSERT INTO vehicles VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
            for v in vehicles {
                ins.execute(params![
                    v.id,
                    v.name,
                    v.name_full,
                    v.scu,
                    v.is_spaceship,
                    non_empty(&v.container_sizes)
                ])?;
            }
        }
        for (k, v) in [
            (keys::PATCH, patch.to_string()),
            (keys::STATIC_LOADED_AT, now.to_string()),
            (keys::PATCH_CHECKED_AT, now.to_string()),
        ] {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![k, v],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Replaces all Reported Prices. A price of 0 means "not traded here" and is stored as NULL.
    pub fn replace_prices(&mut self, rows: &[UexPriceRow], now: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM prices", [])?;
        {
            let mut ins = tx.prepare(
                "INSERT OR REPLACE INTO prices VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            )?;
            for r in rows {
                let buy = (r.price_buy > 0.0).then_some(r.price_buy);
                let sell = (r.price_sell > 0.0).then_some(r.price_sell);
                ins.execute(params![
                    r.id_terminal,
                    r.id_commodity,
                    buy,
                    sell,
                    buy.map(|_| r.scu_buy),
                    sell.map(|_| r.scu_sell),
                    buy.map(|_| r.status_buy),
                    sell.map(|_| r.status_sell),
                    r.date_modified,
                    r.price_buy_avg.filter(|&p| p > 0.0),
                    r.price_sell_avg.filter(|&p| p > 0.0),
                    r.scu_sell_avg.filter(|&p| p > 0.0),
                    non_empty(&r.container_sizes)
                ])?;
            }
        }
        tx.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![keys::PRICES_LOADED_AT, now.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn terminals(&self) -> Result<Vec<Terminal>> {
        let mut st = self.conn.prepare(
            "SELECT id, COALESCE(displayname, name), kind, star_system, planet, moon, station, city, outpost, name, max_container_size
             FROM terminals ORDER BY star_system, 2",
        )?;
        let rows = st.query_map([], |r| {
            let parts: Vec<Option<String>> =
                (3..9).map(|i| r.get(i)).collect::<rusqlite::Result<_>>()?;
            let mut location: Vec<String> = Vec::new();
            for p in parts.iter().flatten() {
                if !p.is_empty() && !location.contains(p) {
                    location.push(p.clone());
                }
            }
            Ok(Terminal {
                id: r.get(0)?,
                name: r.get(1)?,
                full_name: r.get(9)?,
                kind: r.get(2)?,
                location: location.join(" › "),
                star_system: parts[0].clone(),
                max_container_size: r.get(10)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn commodities(&self) -> Result<Vec<Commodity>> {
        let mut st = self.conn.prepare(
            "SELECT id, name, code, kind, is_raw, is_illegal, is_volatile_qt OR is_volatile_time
             FROM commodities ORDER BY name",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Commodity {
                id: r.get(0)?,
                name: r.get(1)?,
                code: r.get(2)?,
                kind: r.get(3)?,
                is_raw: r.get(4)?,
                is_illegal: r.get(5)?,
                is_volatile: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every Reported Price; the Market joins them with Terminals and commodities.
    pub fn prices(&self) -> Result<Vec<Price>> {
        let mut st = self.conn.prepare(
            "SELECT terminal_id, commodity_id, buy_price, sell_price, stock_scu, demand_scu,
                    stock_level, demand_level, reported_at, buy_avg, sell_avg, demand_avg_scu,
                    container_sizes FROM prices",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Price {
                terminal_id: r.get(0)?,
                commodity_id: r.get(1)?,
                buy_price: r.get(2)?,
                sell_price: r.get(3)?,
                stock_scu: r.get(4)?,
                demand_scu: r.get(5)?,
                stock_level: r.get(6)?,
                demand_level: r.get(7)?,
                reported_at: r.get(8)?,
                buy_avg: r.get(9)?,
                sell_avg: r.get(10)?,
                demand_avg_scu: r.get(11)?,
                demand: Demand::of(r.get(5)?, r.get(11)?),
                container_sizes: parse_sizes(r.get(12)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `(id, full name)` of every vehicle, to spot a ship in a Scan's inventory box.
    pub fn vehicle_names(&self) -> Result<Vec<(i64, String)>> {
        let mut st = self.conn.prepare("SELECT id, name_full FROM vehicles")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Spaceship models for the Add Ship picker.
    pub fn vehicles(&self) -> Result<Vec<Vehicle>> {
        let mut st = self.conn.prepare(
            "SELECT id, name_full, scu, container_sizes FROM vehicles
             WHERE is_spaceship = 1 ORDER BY name_full",
        )?;
        let rows = st.query_map([], |r| {
            let scu: f64 = r.get(2)?;
            Ok(Vehicle {
                id: r.get(0)?,
                name: r.get(1)?,
                scu: (scu > 0.0).then_some(scu as u32),
                container_sizes: parse_sizes(r.get(3)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn ships(&self) -> Result<Vec<Ship>> {
        let mut st = self.conn.prepare(
            "SELECT s.id, s.name, s.vehicle_id, v.name_full, s.capacity_scu, v.scu, v.container_sizes
             FROM ships s LEFT JOIN vehicles v ON v.id = s.vehicle_id ORDER BY s.name, s.id",
        )?;
        let rows = st.query_map([], |r| {
            let over: Option<u32> = r.get(4)?;
            let model: Option<f64> = r.get(5)?;
            Ok(Ship {
                id: r.get(0)?,
                name: r.get(1)?,
                vehicle_id: r.get(2)?,
                model_name: r.get(3)?,
                capacity_override: over,
                capacity_scu: over.or(model.filter(|&m| m > 0.0).map(|m| m as u32)),
                container_sizes: parse_sizes(r.get(6)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_ship(
        &self,
        name: &str,
        vehicle_id: Option<i64>,
        capacity_override: Option<u32>,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO ships (name, vehicle_id, capacity_scu) VALUES (?1, ?2, ?3)",
            params![name, vehicle_id, capacity_override],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn edit_ship(
        &self,
        id: i64,
        name: &str,
        vehicle_id: Option<i64>,
        capacity_override: Option<u32>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE ships SET name = ?2, vehicle_id = ?3, capacity_scu = ?4 WHERE id = ?1",
            params![id, name, vehicle_id, capacity_override],
        )?;
        Ok(())
    }

    /// How many Trades a Ship has (they stay, unassigned, when it is removed).
    pub fn ship_trade_count(&self, id: i64) -> Result<u32> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM trades WHERE ship_id = ?1",
            [id],
            |r| r.get(0),
        )?)
    }

    pub fn remove_ship(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM ships WHERE id = ?1", [id])?;
        Ok(())
    }

    /// The newest LIVE Observation per (Terminal, commodity, tab), for Routes. Scans with a
    /// guessed Terminal or no tab are left out; rows need a commodity and a price. LIVE Buy and
    /// Sell Trades count as Buy and Sell Price Observations (kept back too; Write-offs never).
    pub fn live_observations(&self) -> Result<Vec<ObservedPrice>> {
        let mut st = self.conn.prepare(
            "SELECT s.terminal_id, o.commodity_id, s.tab, o.price, o.scu, s.taken_at
             FROM observations o JOIN scans s ON s.id = o.scan_id
             WHERE s.environment = 'LIVE' AND s.terminal_id IS NOT NULL AND s.tab IS NOT NULL
               AND s.terminal_guessed = 0 AND o.commodity_id IS NOT NULL AND o.price IS NOT NULL
             ORDER BY s.taken_at, s.id",
        )?;
        let rows = st.query_map([], |r| {
            Ok(ObservedPrice {
                terminal_id: r.get(0)?,
                commodity_id: r.get(1)?,
                tab: r.get(2)?,
                price: r.get(3)?,
                scu: r.get(4)?,
                seen_at: r.get(5)?,
            })
        })?;
        let mut all = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut st = self.conn.prepare(
            "SELECT terminal_id, commodity_id, kind, price, traded_at FROM trades
             WHERE environment = 'LIVE' AND kind IN ('buy', 'sell')
               AND terminal_id IS NOT NULL AND price IS NOT NULL",
        )?;
        let rows = st.query_map([], |r| {
            Ok(ObservedPrice {
                terminal_id: r.get(0)?,
                commodity_id: r.get(1)?,
                tab: r.get(2)?,
                price: r.get(3)?,
                // A Trade's SCU is not the Terminal's Stock or Demand.
                scu: None,
                seen_at: r.get(4)?,
            })
        })?;
        for o in rows {
            all.push(o?);
        }
        // Oldest first, so a later row overwrites an earlier one.
        all.sort_by_key(|o| o.seen_at);
        let mut newest = std::collections::HashMap::new();
        for o in all {
            newest.insert((o.terminal_id, o.commodity_id, o.tab.clone()), o);
        }
        Ok(newest.into_values().collect())
    }

    /// Validates a Trade (`editing`: its own id, left out of the hold) and returns it cleaned:
    /// a Write-off loses the Terminal and price the form pre-filled.
    fn check_trade(&self, input: &TradeInput, editing: Option<i64>) -> Result<TradeInput> {
        let mut t = input.clone();
        let bad = |m: &str| Err(StoreError::Invalid(m.into()));
        let known = |sql: &str, id: i64| -> Result<bool> {
            Ok(self.conn.query_row(sql, [id], |r| r.get(0))?)
        };
        if t.scu == 0 {
            return bad("SCU must be more than 0.");
        }
        if t.traded_at <= 0 {
            return bad("A Trade needs a time.");
        }
        if t.traded_at > 10_000_000_000 {
            return bad("The time must be Unix seconds, not milliseconds.");
        }
        if t.environment != "LIVE" && t.environment != "PTU" {
            return bad("Environment must be LIVE or PTU.");
        }
        if !known(
            "SELECT EXISTS (SELECT 1 FROM ships WHERE id = ?1)",
            t.ship_id,
        )? {
            return bad("Unknown Ship.");
        }
        if !known(
            "SELECT EXISTS (SELECT 1 FROM commodities WHERE id = ?1)",
            t.commodity_id,
        )? {
            return bad("Unknown commodity.");
        }
        if t.kind == TradeKind::WriteOff {
            t.terminal_id = None;
            t.price = None;
            t.fee = None;
            let held = self
                .hold(t.ship_id, editing, Some(t.traded_at))?
                .into_iter()
                .find(|h| h.0 == t.commodity_id)
                .map_or(0, |h| h.1);
            if i64::from(t.scu) > held {
                return bad("A Write-off can be at most what the hold carries.");
            }
            return Ok(t);
        }
        match t.terminal_id {
            Some(id) if known("SELECT EXISTS (SELECT 1 FROM terminals WHERE id = ?1)", id)? => {}
            _ => return bad("Unknown Terminal."),
        }
        match t.price {
            Some(p) if p.is_finite() && p >= 0.0 => Ok(t),
            _ => bad("Price must be 0 or more."),
        }
    }

    /// Saves a Trade; Patch: the game version the app last synced.
    pub fn add_trade(&self, t: &TradeInput) -> Result<i64> {
        let t = &self.check_trade(t, None)?;
        self.conn.execute(
            "INSERT INTO trades (ship_id, terminal_id, commodity_id, kind, scu, price, traded_at,
               environment, patch, share, fee)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                t.ship_id,
                t.terminal_id,
                t.commodity_id,
                t.kind.db(),
                t.scu,
                t.price,
                t.traded_at,
                t.environment,
                self.meta(keys::PATCH)?,
                (t.share && shareable(t)).then(|| ShareState::Queued.db()),
                t.fee
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Changes what the player typed; Patch and `uex_id` stay. A shared Trade goes back to
    /// the queue (an edit to send).
    pub fn edit_trade(&self, id: i64, t: &TradeInput) -> Result<()> {
        let t = &self.check_trade(t, Some(id))?;
        let (uex_id, share): (Option<i64>, Option<String>) = self
            .conn
            .query_row(
                "SELECT uex_id, share FROM trades WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| StoreError::Invalid("Unknown Trade.".into()))?;
        let share = share.as_deref().and_then(ShareState::from_db);
        let can_share = shareable(t);
        let next = if uex_id.is_some() {
            if !can_share {
                return Err(StoreError::Invalid(
                    "A shared Trade can't become PTU or a Write-off; delete it instead.".into(),
                ));
            }
            match share {
                Some(ShareState::RemovedOnUex) => share,
                _ => Some(ShareState::Queued),
            }
        } else if can_share && t.share {
            Some(ShareState::Queued)
        } else {
            // Not on UEX yet: an unticked box keeps it local, also a waiting or failed add.
            None
        };
        self.conn.execute(
            "UPDATE trades SET ship_id = ?2, terminal_id = ?3, commodity_id = ?4, kind = ?5,
               scu = ?6, price = ?7, traded_at = ?8, environment = ?9, fee = ?10,
               share = ?11, share_error = NULL, history = 0, modified_at = ?12
             WHERE id = ?1",
            params![
                id,
                t.ship_id,
                t.terminal_id,
                t.commodity_id,
                t.kind.db(),
                t.scu,
                t.price,
                t.traded_at,
                t.environment,
                t.fee,
                next.map(ShareState::db),
                now_s()
            ],
        )?;
        Ok(())
    }

    pub fn delete_trade(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM trades WHERE id = ?1", [id])?;
        Ok(())
    }

    /// All Trades, newest first.
    pub fn trades(&self) -> Result<Vec<Trade>> {
        let mut st = self.conn.prepare(
            "SELECT id, ship_id, terminal_id, commodity_id, kind, scu, price, traded_at,
               environment, patch, share, uex_id, run_mark, fee, share_error, history
             FROM trades ORDER BY traded_at DESC, id DESC",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Trade {
                id: r.get(0)?,
                ship_id: r.get(1)?,
                terminal_id: r.get(2)?,
                commodity_id: r.get(3)?,
                kind: TradeKind::from_db(&r.get::<_, String>(4)?),
                scu: r.get(5)?,
                price: r.get(6)?,
                traded_at: r.get(7)?,
                environment: r.get(8)?,
                patch: r.get(9)?,
                share: r
                    .get::<_, Option<String>>(10)?
                    .as_deref()
                    .and_then(ShareState::from_db),
                share_error: r.get(14)?,
                history: r.get(15)?,
                uex_id: r.get(11)?,
                run_mark: r
                    .get::<_, Option<String>>(12)?
                    .as_deref()
                    .and_then(RunMark::from_db),
                fee: r.get(13)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What a Ship carries, biggest first. Per commodity in time order, an oversell leaves an
    /// empty hold, not a debt. `without`: a Trade left out (the one being edited). `until`: only
    /// Trades up to that time count (the hold at that moment); `None` is the hold now.
    fn hold(
        &self,
        ship_id: i64,
        without: Option<i64>,
        until: Option<i64>,
    ) -> Result<Vec<(i64, i64)>> {
        let mut st = self.conn.prepare(
            "SELECT commodity_id, kind, scu FROM trades WHERE ship_id = ?1 AND id IS NOT ?2
               AND (?3 IS NULL OR traded_at <= ?3) ORDER BY traded_at, id",
        )?;
        let rows = st.query_map(params![ship_id, without, until], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut held = std::collections::HashMap::<i64, i64>::new();
        for row in rows {
            let (c, kind, scu) = row?;
            let h = held.entry(c).or_insert(0);
            *h = if kind == "buy" {
                *h + scu
            } else {
                (*h - scu).max(0)
            };
        }
        let mut held: Vec<_> = held.into_iter().filter(|h| h.1 > 0).collect();
        held.sort_by_key(|h| (-h.1, h.0));
        Ok(held)
    }

    /// Sets or clears where the player says a Run begins.
    pub fn set_run_mark(&self, trade_id: i64, mark: Option<RunMark>) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE trades SET run_mark = ?2 WHERE id = ?1",
            params![trade_id, mark.map(RunMark::db)],
        )?;
        if n == 0 {
            return Err(StoreError::Invalid("Unknown Trade.".into()));
        }
        Ok(())
    }

    /// Queues Trades for UEX; returns how many. Only LIVE Buys and Sells qualify; Shared and
    /// Queued ones stay as they are. A Trade UEX no longer has (Share again) loses its
    /// `uex_id` and goes up as a new add; a failed or waiting one is tried again.
    pub fn share_trades(&self, ids: &[i64]) -> Result<u32> {
        let tx = self.conn.unchecked_transaction()?;
        let mut n = 0;
        for id in ids {
            n += tx.execute(
                "UPDATE trades SET share = 'queued', share_error = NULL,
                   uex_id = CASE WHEN share = 'removed_on_uex' THEN NULL ELSE uex_id END
                 WHERE id = ?1 AND environment = 'LIVE' AND kind IN ('buy', 'sell')
                   AND (share IS NULL OR share NOT IN ('shared', 'queued'))",
                [id],
            )?;
        }
        tx.commit()?;
        Ok(n as u32)
    }

    /// Puts Unassigned Trades (also History ones) on a Ship; returns how many. Local only.
    pub fn assign_ship(&self, ids: &[i64], ship_id: i64) -> Result<u32> {
        let known: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM ships WHERE id = ?1)",
            [ship_id],
            |r| r.get(0),
        )?;
        if !known {
            return Err(StoreError::Invalid("Unknown Ship.".into()));
        }
        let tx = self.conn.unchecked_transaction()?;
        let mut n = 0;
        for id in ids {
            n += tx.execute(
                "UPDATE trades SET ship_id = ?2, history = 0 WHERE id = ?1 AND ship_id IS NULL",
                params![id, ship_id],
            )?;
        }
        tx.commit()?;
        Ok(n as u32)
    }

    /// Moves Unassigned Trades to History: they stay (and stay synced) outside Runs and
    /// Profit. Local only.
    pub fn keep_as_history(&self, ids: &[i64]) -> Result<u32> {
        let tx = self.conn.unchecked_transaction()?;
        let mut n = 0;
        for id in ids {
            n += tx.execute(
                "UPDATE trades SET history = 1 WHERE id = ?1 AND ship_id IS NULL",
                [id],
            )?;
        }
        tx.commit()?;
        Ok(n as u32)
    }

    /// The oldest Trade waiting to go to UEX.
    pub fn next_share(&self) -> Result<Option<ShareJob>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, uex_id, terminal_id, commodity_id, kind, scu, price, modified_at
                 FROM trades WHERE share = 'queued' AND terminal_id IS NOT NULL
                   AND price IS NOT NULL ORDER BY id LIMIT 1",
                [],
                |r| {
                    Ok(ShareJob {
                        id: r.get(0)?,
                        uex_id: r.get(1)?,
                        terminal_id: r.get(2)?,
                        commodity_id: r.get(3)?,
                        kind: TradeKind::from_db(&r.get::<_, String>(4)?),
                        scu: r.get(5)?,
                        price: r.get(6)?,
                        modified_at: r.get(7)?,
                    })
                },
            )
            .optional()?)
    }

    /// Records how sending `job` ended. A Trade edited again while it was being sent stays
    /// queued (it still has an edit to send); a deleted one is ignored.
    pub fn finish_share(&self, job: &ShareJob, outcome: &ShareOutcome) -> Result<()> {
        match outcome {
            ShareOutcome::Shared {
                uex_id,
                uex_modified_at,
            } => {
                self.conn.execute(
                    "UPDATE trades SET uex_id = ?2, uex_modified_at = ?3, share_error = NULL,
                       share = CASE WHEN modified_at IS ?4 THEN 'shared' ELSE share END
                     WHERE id = ?1",
                    params![job.id, uex_id, uex_modified_at, job.modified_at],
                )?;
            }
            other => {
                let (state, error) = match other {
                    ShareOutcome::NoSecretKey => (ShareState::NoSecretKey, None),
                    ShareOutcome::NotVerified => (ShareState::NotVerified, None),
                    ShareOutcome::Failed(e) => (ShareState::Failed, Some(e.as_str())),
                    ShareOutcome::RemovedOnUex => (ShareState::RemovedOnUex, None),
                    ShareOutcome::Shared { .. } => unreachable!(),
                };
                self.conn.execute(
                    "UPDATE trades SET share = ?2, share_error = ?3
                     WHERE id = ?1 AND modified_at IS ?4",
                    params![job.id, state.db(), error, job.modified_at],
                )?;
            }
        }
        Ok(())
    }

    /// Queues Trades that were waiting for a secret key or a verified account; returns how many.
    pub fn requeue_waiting_shares(&self) -> Result<u32> {
        Ok(self.conn.execute(
            "UPDATE trades SET share = 'queued' WHERE share IN ('no_secret_key', 'not_verified')",
            [],
        )? as u32)
    }

    /// Trades whose share is waiting or failed: what the status line shows.
    pub fn share_attention_count(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM trades
             WHERE share IN ('no_secret_key', 'not_verified', 'failed')",
            [],
            |r| r.get(0),
        )?)
    }

    /// (waiting, failed) shares for the status line: waiting = queued, no secret key or
    /// account not verified; failed = failed or removed on UEX.
    pub fn share_counts(&self) -> Result<(i64, i64)> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(SUM(share IN ('queued', 'no_secret_key', 'not_verified')), 0),
                    COALESCE(SUM(share IN ('failed', 'removed_on_uex')), 0)
             FROM trades",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    /// The UEX id to remove before deleting a Trade here, if UEX has it. A Trade UEX already
    /// lost (`removed_on_uex`) is deleted locally only.
    pub fn uex_remove_target(&self, id: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT uex_id FROM trades WHERE id = ?1
                   AND share IN ('shared', 'queued', 'failed', 'not_verified', 'no_secret_key')",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    }

    /// Merges UEX's `user_trades` list into the local Trades (see `share::merge`). Call only
    /// after a successful GET.
    pub fn apply_import(&self, uex: &[UexUserTrade]) -> Result<ImportSummary> {
        let mut st = self.conn.prepare(
            "SELECT id, uex_id, share, modified_at, terminal_id, commodity_id, kind, scu, price
             FROM trades WHERE uex_id IS NOT NULL OR share = 'failed'",
        )?;
        let local: Vec<share::Local> = st
            .query_map([], |r| {
                Ok(share::Local {
                    id: r.get(0)?,
                    uex_id: r.get(1)?,
                    share: r
                        .get::<_, Option<String>>(2)?
                        .as_deref()
                        .and_then(ShareState::from_db),
                    modified_at: r.get(3)?,
                    terminal_id: r.get(4)?,
                    commodity_id: r.get(5)?,
                    kind: TradeKind::from_db(&r.get::<_, String>(6)?),
                    scu: r.get(7)?,
                    price: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        drop(st);
        let patch = self.meta(keys::PATCH)?;
        let tx = self.conn.unchecked_transaction()?;
        let mut sum = ImportSummary::default();
        for op in share::merge(uex, &local) {
            match op {
                MergeOp::Update { id, uex } => {
                    tx.execute(
                        "UPDATE trades SET terminal_id = ?2, commodity_id = ?3, kind = ?4,
                           scu = ?5, price = ?6, uex_modified_at = ?7, share = 'shared',
                           share_error = NULL WHERE id = ?1",
                        params![
                            id,
                            uex.id_terminal,
                            uex.id_commodity,
                            share::kind_of(&uex).map(TradeKind::db),
                            uex.scu,
                            uex.price,
                            uex.date_modified
                        ],
                    )?;
                    sum.updated += 1;
                }
                MergeOp::Insert(uex) => {
                    tx.execute(
                        "INSERT INTO trades (ship_id, terminal_id, commodity_id, kind, scu, price,
                           traded_at, environment, patch, share, uex_id, uex_modified_at)
                         VALUES (NULL, ?1, ?2, ?3, ?4, ?5, ?6, 'LIVE', ?7, 'shared', ?8, ?9)",
                        params![
                            uex.id_terminal,
                            uex.id_commodity,
                            share::kind_of(&uex).map(TradeKind::db),
                            uex.scu,
                            uex.price,
                            uex.date_added,
                            patch,
                            uex.id,
                            uex.date_modified
                        ],
                    )?;
                    sum.added += 1;
                }
                MergeOp::Link { id, uex } => {
                    tx.execute(
                        "UPDATE trades SET uex_id = ?2, uex_modified_at = ?3, share = 'shared',
                           share_error = NULL WHERE id = ?1",
                        params![id, uex.id, uex.date_modified],
                    )?;
                    sum.updated += 1;
                }
                MergeOp::RemovedOnUex { id } => {
                    tx.execute(
                        "UPDATE trades SET share = 'removed_on_uex' WHERE id = ?1",
                        [id],
                    )?;
                    sum.removed += 1;
                }
            }
        }
        tx.commit()?;
        Ok(sum)
    }

    /// Sessions, Runs and Profit worked out from all Trades and the player's marks.
    pub fn ledger(&self, session_gap_s: i64) -> Result<Ledger> {
        let trades = self.trades()?;
        let marks = trades
            .iter()
            .filter_map(|t| t.run_mark.map(|m| (t.id, m)))
            .collect();
        Ok(ledger::work_out(&trades, &marks, session_gap_s))
    }

    /// Where the player is: the Terminal of the newer of the latest confirmed Scan and the
    /// latest Trade. Shared by the Trade form defaults and Routes' "From: Auto".
    pub fn current_terminal(&self) -> Result<Option<CurrentTerminal>> {
        let q = |sql: &str| -> Result<Option<CurrentTerminal>> {
            Ok(self
                .conn
                .query_row(sql, [], |r| {
                    Ok(CurrentTerminal {
                        terminal_id: r.get(0)?,
                        at: r.get(1)?,
                    })
                })
                .optional()?)
        };
        let scan = q("SELECT terminal_id, taken_at FROM scans
                      WHERE terminal_id IS NOT NULL AND terminal_guessed = 0
                      ORDER BY taken_at DESC, id DESC LIMIT 1")?;
        let trade = q(
            "SELECT terminal_id, traded_at FROM trades WHERE terminal_id IS NOT NULL
                       ORDER BY traded_at DESC, id DESC LIMIT 1",
        )?;
        Ok(match (scan, trade) {
            (Some(s), Some(t)) => Some(if s.at > t.at { s } else { t }),
            (s, t) => s.or(t),
        })
    }

    /// Form defaults for a Trade. `ship_id` `None` takes the Ship of the last Trade.
    pub fn trade_defaults(&self, ship_id: Option<i64>) -> Result<TradeDefaults> {
        let last_ship: Option<i64> = self
            .conn
            .query_row(
                "SELECT ship_id FROM trades WHERE ship_id IS NOT NULL
                 ORDER BY traded_at DESC, id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let ship_id = ship_id.or(last_ship);
        let terminal_id = self.current_terminal()?.map(|c| c.terminal_id);
        let held = match ship_id {
            Some(id) => self.hold(id, None, None)?.into_iter().next(),
            None => None,
        };
        let (kind, commodity_id, scu, side) = match held {
            Some((c, n)) => (TradeKind::Sell, Some(c), Some(n as u32), "sell"),
            None => (TradeKind::Buy, None, None, "buy"),
        };
        let price = match (terminal_id, commodity_id) {
            (Some(t), Some(c)) => self
                .live_observations()?
                .into_iter()
                .find(|o| o.terminal_id == t && o.commodity_id == c && o.tab == side)
                .map(|o| o.price),
            _ => None,
        };
        // PTU only while the newest Scan is PTU and fresh (the player is likely still there).
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let ptu = self
            .conn
            .query_row(
                "SELECT environment = 'PTU' AND taken_at >= ?1 FROM scans
                 ORDER BY taken_at DESC, id DESC LIMIT 1",
                [now - 2 * 3600],
                |r| r.get::<_, bool>(0),
            )
            .optional()?
            .unwrap_or(false);
        Ok(TradeDefaults {
            ship_id,
            terminal_id,
            kind,
            commodity_id,
            scu,
            price,
            environment: if ptu { "PTU" } else { "LIVE" }.into(),
        })
    }

    /// The latest Reported Price on one side (`None` side: Buy, else Sell). With no
    /// Terminal, or none reported there, the average over all Terminals.
    pub fn reported_price(
        &self,
        terminal_id: Option<i64>,
        commodity_id: i64,
        tab: Option<Tab>,
    ) -> Result<Option<f64>> {
        let column = price_column(tab);
        if let Some(t) = terminal_id
            && let Some(here) = self.terminal_price(t, commodity_id, tab)?
        {
            return Ok(Some(here));
        }
        Ok(self.conn.query_row(
            &format!("SELECT AVG({column}) FROM prices WHERE commodity_id = ?1"),
            [commodity_id],
            |r| r.get(0),
        )?)
    }

    /// Whether the Terminal has a Reported Price for the commodity on that side.
    /// The Reported Price of a commodity at this Terminal only (no average), for the tab.
    pub fn terminal_price(
        &self,
        terminal_id: i64,
        commodity_id: i64,
        tab: Option<Tab>,
    ) -> Result<Option<f64>> {
        let column = price_column(tab);
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {column} FROM prices WHERE terminal_id = ?1 AND commodity_id = ?2"
                ),
                [terminal_id, commodity_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    }

    pub fn is_reported_at(
        &self,
        terminal_id: i64,
        commodity_id: i64,
        tab: Option<Tab>,
    ) -> Result<bool> {
        let column = price_column(tab);
        Ok(self.conn.query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM prices WHERE terminal_id = ?1 AND commodity_id = ?2 AND {column} IS NOT NULL)"),
            [terminal_id, commodity_id],
            |r| r.get(0),
        )?)
    }

    /// Saves a Scan with its Observations. A screenshot already scanned is skipped (`None`).
    /// Without a Terminal it takes the one of the Scan just before it (same Environment,
    /// within the Visit gap), marked unconfirmed, so it joins that Visit.
    pub fn insert_scan(&mut self, scan: &Scan) -> Result<Option<i64>> {
        let tx = self.conn.transaction()?;
        let environment = match scan.environment {
            Environment::Live => "LIVE",
            Environment::Ptu => "PTU",
        };
        let guessed = match scan.terminal_id {
            Some(_) => None,
            None => tx
                .query_row(
                    "SELECT terminal_id FROM scans
                     WHERE environment = ?1 AND taken_at <= ?2 AND taken_at >= ?2 - ?3
                     ORDER BY taken_at DESC, id DESC LIMIT 1",
                    params![environment, scan.taken_at, VISIT_GAP_S],
                    |r| r.get::<_, Option<i64>>(0),
                )
                .optional()?
                .flatten(),
        };
        let inserted = tx.execute(
            "INSERT INTO scans (environment, path, taken_at, tab, inventory, terminal_id,
               inventory_is_ship, panel_x0, panel_y0, panel_x1, panel_y1, terminal_guessed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(path) DO NOTHING",
            params![
                environment,
                scan.path,
                scan.taken_at,
                scan.tab.map(tab_text),
                scan.inventory,
                scan.terminal_id.or(guessed),
                scan.inventory_is_ship,
                scan.panel.x0,
                scan.panel.y0,
                scan.panel.x1,
                scan.panel.y1,
                guessed.is_some()
            ],
        )?;
        if inserted == 0 {
            return Ok(None);
        }
        let id = tx.last_insert_rowid();
        {
            let mut ins = tx.prepare(
                "INSERT INTO observations (scan_id, position, name_read, commodity_id, name_match,
                   scu, scu_confidence, level, level_confidence, price, price_confidence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for (i, o) in scan.observations.iter().enumerate() {
                ins.execute(params![
                    id,
                    i as i64,
                    o.name_read,
                    o.commodity_id,
                    o.name_match,
                    o.scu.map(|r| r.value),
                    o.scu.map(|r| r.confidence),
                    o.level.map(|r| r.value),
                    o.level.map(|r| r.confidence),
                    o.price.map(|r| r.value),
                    o.price.map(|r| r.confidence)
                ])?;
            }
        }
        tx.execute(
            "INSERT INTO ocr_reads SELECT scan_id, position, name_read, commodity_id, name_match,
               scu, scu_confidence, level, level_confidence, price, price_confidence
             FROM observations WHERE scan_id = ?1",
            [id],
        )?;
        tx.commit()?;
        Ok(Some(id))
    }

    /// All Scans, newest first.
    pub fn scans(&self) -> Result<Vec<ScanSummary>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT s.id, s.environment, s.taken_at, s.tab, s.inventory, s.terminal_id,
               s.inventory_is_ship, COUNT(o.position),
               COALESCE(SUM(CASE WHEN o.position IS NOT NULL THEN {FLAGGED} END), 0),
               s.send_state, s.send_error, s.terminal_guessed
             FROM scans s LEFT JOIN observations o ON o.scan_id = s.id
             GROUP BY s.id ORDER BY s.taken_at DESC, s.id DESC"
        ))?;
        let rows = st.query_map([], |r| {
            Ok(ScanSummary {
                id: r.get(0)?,
                environment: r.get(1)?,
                taken_at: r.get(2)?,
                tab: r.get(3)?,
                inventory: r.get(4)?,
                terminal_id: r.get(5)?,
                inventory_is_ship: r.get(6)?,
                rows: r.get(7)?,
                flagged: r.get(8)?,
                duplicates: 0,
                send_state: r.get(9)?,
                send_error: r.get(10)?,
                terminal_guessed: r.get(11)?,
            })
        })?;
        let mut list: Vec<ScanSummary> = rows.collect::<rusqlite::Result<_>>()?;
        // `visit_duplicates` returns the rows of the whole Visit; the set keeps each row once.
        let mut dups = std::collections::HashSet::new();
        for s in &list {
            let editable = matches!(s.send_state.as_deref(), None | Some("failed"));
            if editable && s.terminal_id.is_some() && !dups.iter().any(|d: &(i64, u32)| d.0 == s.id)
            {
                dups.extend(visit_duplicates(&self.conn, s.id)?);
            }
        }
        for s in &mut list {
            s.duplicates = dups.iter().filter(|d| d.0 == s.id).count() as u32;
        }
        Ok(list)
    }

    pub fn observations(&self, scan_id: i64) -> Result<Vec<ObservationRow>> {
        let dups = visit_duplicates(&self.conn, scan_id)?;
        let mut st = self.conn.prepare(&format!(
            "SELECT o.position, o.name_read, o.commodity_id, o.scu, o.level, o.price, {FLAGGED}, o.by_hand,
               (SELECT ref FROM ({reference})), (SELECT at FROM ({reference}))
             FROM observations o JOIN scans s ON s.id = o.scan_id
             WHERE o.scan_id = ?1 ORDER BY o.position",
            reference = price_reference!()
        ))?;
        let rows = st.query_map([scan_id], |r| {
            let position: u32 = r.get(0)?;
            Ok(ObservationRow {
                position,
                duplicate: dups.contains(&(scan_id, position)),
                name_read: r.get(1)?,
                commodity_id: r.get(2)?,
                scu: r.get(3)?,
                level: r.get(4)?,
                price: r.get(5)?,
                flagged: r.get(6)?,
                by_hand: r.get(7)?,
                uex_price: r.get::<_, Option<f64>>(8)?.map(|p| p.round() as u32),
                uex_reported_at: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The screenshot file and the panel rectangle, to show the panel in review.
    pub fn scan_source(&self, scan_id: i64) -> Result<Option<(String, [u32; 4])>> {
        Ok(self
            .conn
            .query_row(
                "SELECT path, panel_x0, panel_y0, panel_x1, panel_y1 FROM scans WHERE id = ?1",
                [scan_id],
                |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?])),
            )
            .optional()?)
    }

    /// Rows of one Scan the OCR got wrong (#49): what it read next to what the row is now.
    /// A miss is a row the player changed or deleted (not as a duplicate: its commodity is
    /// still in the Visit, within `VISIT_GAP_S`), a row the OCR read without a commodity or
    /// price (whether fixed or not), or a row added by hand (`read` None). `now` None: deleted.
    /// Holds nothing about the player's system (no path, time or id): it is made to be shared.
    pub fn ocr_misses(&self, scan_id: i64) -> Result<Vec<OcrMiss>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT s.environment, s.tab, t.name, r.position,
               r.name_read, r.commodity_id, rc.name, r.scu, r.level, r.price,
               o.position IS NOT NULL, o.name_read, o.commodity_id, oc.name, o.scu, o.level, o.price
             FROM ocr_reads r JOIN scans s ON s.id = r.scan_id
             LEFT JOIN observations o
               ON o.scan_id = r.scan_id AND o.position = r.position AND o.by_hand = 0
             LEFT JOIN commodities rc ON rc.id = r.commodity_id
             LEFT JOIN commodities oc ON oc.id = o.commodity_id
             LEFT JOIN terminals t ON t.id = s.terminal_id
             WHERE s.id = ?1 AND (r.commodity_id IS NULL OR r.price IS NULL
               OR (o.position IS NOT NULL AND (o.commodity_id IS NOT r.commodity_id
                 OR o.scu IS NOT r.scu OR o.level IS NOT r.level OR o.price IS NOT r.price))
               -- Deleted, unless its commodity lives on elsewhere in the Visit (a duplicate).
               OR (o.position IS NULL AND NOT EXISTS (
                 SELECT 1 FROM observations d JOIN scans ds ON ds.id = d.scan_id
                 WHERE d.commodity_id = r.commodity_id AND ds.tab IS s.tab
                   AND ds.terminal_id IS s.terminal_id AND ds.environment = s.environment
                   AND ABS(ds.taken_at - s.taken_at) <= {VISIT_GAP_S})))
             UNION ALL
             SELECT s.environment, s.tab, t.name, o.position,
               NULL, NULL, NULL, NULL, NULL, NULL,
               1, o.name_read, o.commodity_id, oc.name, o.scu, o.level, o.price
             FROM observations o JOIN scans s ON s.id = o.scan_id
             LEFT JOIN commodities oc ON oc.id = o.commodity_id
             LEFT JOIN terminals t ON t.id = s.terminal_id
             WHERE s.id = ?1 AND o.by_hand = 1
             ORDER BY 4"
        ))?;
        let row = |r: &rusqlite::Row, at: usize| -> rusqlite::Result<RowRead> {
            Ok(RowRead {
                name_read: r.get(at)?,
                commodity_id: r.get(at + 1)?,
                commodity: r.get(at + 2)?,
                scu: r.get(at + 3)?,
                level: r.get(at + 4)?,
                price: r.get(at + 5)?,
            })
        };
        let misses = st
            .query_map([scan_id], |r| {
                Ok(OcrMiss {
                    environment: r.get(0)?,
                    tab: r.get(1)?,
                    terminal: r.get(2)?,
                    position: r.get(3)?,
                    read: match r.get::<_, Option<String>>(4)? {
                        Some(_) => Some(row(r, 4)?),
                        None => None,
                    },
                    now: if r.get(10)? { Some(row(r, 11)?) } else { None },
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(misses)
    }

    /// The player picked the Terminal and tab. Picking a Terminal settles a ship in the
    /// inventory box; picking another one than the guessed Terminal confirms it.
    pub fn edit_scan(
        &self,
        scan_id: i64,
        terminal_id: Option<i64>,
        tab: Option<Tab>,
    ) -> Result<()> {
        self.conn.execute(
            &format!(
                "UPDATE scans SET terminal_guessed = terminal_guessed AND terminal_id IS ?2,
                   terminal_id = ?2, tab = ?3,
                   inventory_is_ship = inventory_is_ship AND ?2 IS NULL
                 WHERE id = ?1 AND {EDITABLE}"
            ),
            params![scan_id, terminal_id, tab.map(tab_text)],
        )?;
        Ok(())
    }

    /// The player confirmed the guessed Terminal of these Scans (one click per Visit).
    pub fn confirm_terminals(&mut self, ids: &[i64]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute(
                &format!(
                    "UPDATE scans SET terminal_guessed = 0, inventory_is_ship = 0
                     WHERE id = ?1 AND terminal_id IS NOT NULL AND {EDITABLE}"
                ),
                [id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Deletes one row (a duplicate, usually). Queued and sent Scans are read-only.
    pub fn delete_observation(&self, scan_id: i64, position: u32) -> Result<()> {
        self.conn.execute(
            &format!(
                "DELETE FROM observations WHERE scan_id = ?1 AND position = ?2
                   AND scan_id IN (SELECT id FROM scans WHERE {EDITABLE})"
            ),
            params![scan_id, position],
        )?;
        Ok(())
    }

    /// The player's values replace what was read, at full confidence. Saving a row with a price
    /// confirms that price, even unchanged (a correct price UEX's lagging data called implausible).
    pub fn edit_observation(
        &self,
        scan_id: i64,
        position: u32,
        edit: &ObservationEdit,
    ) -> Result<()> {
        let sure = |v: bool| v.then_some(1.0);
        self.conn.execute(
            &format!(
                "UPDATE observations SET commodity_id = ?3, name_match = ?4,
                   scu = ?5, scu_confidence = ?6, level = ?7, level_confidence = ?8,
                   price = ?9, price_confidence = ?10,
                   price_edited = price_edited OR ?9 IS NOT NULL,
                   -- An edit can clear a value: the row is judged again.
                   checked = 0
                 WHERE scan_id = ?1 AND position = ?2
                   AND scan_id IN (SELECT id FROM scans WHERE {EDITABLE})"
            ),
            params![
                scan_id,
                position,
                edit.commodity_id,
                if edit.commodity_id.is_some() {
                    1.0
                } else {
                    0.0
                },
                edit.scu,
                sure(edit.scu.is_some()),
                edit.level,
                sure(edit.level.is_some()),
                edit.price,
                sure(edit.price.is_some())
            ],
        )?;
        Ok(())
    }

    /// The player confirmed a flagged row is read right (#46): it is no longer flagged. Only a
    /// row with every value; a missing one has to be filled in. Queued and sent Scans are read-only.
    pub fn confirm_observation(&self, scan_id: i64, position: u32) -> Result<()> {
        self.conn.execute(
            &format!(
                "UPDATE observations SET checked = 1 WHERE scan_id = ?1 AND position = ?2
                   AND commodity_id IS NOT NULL AND scu IS NOT NULL AND level IS NOT NULL
                   AND price IS NOT NULL AND scan_id IN (SELECT id FROM scans WHERE {EDITABLE})"
            ),
            params![scan_id, position],
        )?;
        Ok(())
    }

    /// Adds a row the OCR missed to a Scan, at full confidence. Returns false when the Scan
    /// can't be edited (queued or sent) or the commodity is unknown.
    pub fn add_observation(&self, scan_id: i64, edit: &ObservationEdit) -> Result<bool> {
        let sure = |v: bool| v.then_some(1.0);
        let added = self.conn.execute(
            &format!(
                "INSERT INTO observations (scan_id, position, name_read, commodity_id, name_match,
                   scu, scu_confidence, level, level_confidence, price, price_confidence, by_hand)
                 SELECT ?1, COALESCE(MAX(o.position), -1) + 1, c.name, c.id, 1.0, ?3, ?4, ?5, ?6, ?7, ?8, 1
                 FROM commodities c LEFT JOIN observations o ON o.scan_id = ?1
                 WHERE c.id = ?2 AND ?1 IN (SELECT id FROM scans WHERE {EDITABLE})
                 GROUP BY c.id"
            ),
            params![
                scan_id,
                edit.commodity_id,
                edit.scu,
                sure(edit.scu.is_some()),
                edit.level,
                sure(edit.level.is_some()),
                edit.price,
                sure(edit.price.is_some())
            ],
        )?;
        Ok(added > 0)
    }

    /// Queues Scans for sending. Only Scans with a confirmed Terminal and a tab that aren't
    /// sent or queued yet; returns how many were queued. Duplicates (see `visit_duplicates`)
    /// are marked `superseded` and never sent.
    pub fn queue_scans(&mut self, ids: &[i64]) -> Result<u32> {
        let tx = self.conn.transaction()?;
        let mut queued = 0;
        for id in ids {
            let ready: Option<i64> = tx
                .query_row(
                    &format!(
                        "SELECT id FROM scans
                         WHERE id = ?1 AND terminal_id IS NOT NULL AND tab IS NOT NULL
                           AND terminal_guessed = 0 AND {EDITABLE}"
                    ),
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            if ready.is_none() {
                continue;
            }
            let dups = visit_duplicates(&tx, *id)?;
            let positions: Vec<u32> = tx
                .prepare("SELECT position FROM observations WHERE scan_id = ?1")?
                .query_map([id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for position in positions {
                tx.execute(
                    "UPDATE observations SET superseded = ?3 WHERE scan_id = ?1 AND position = ?2",
                    params![id, position, dups.contains(&(*id, position))],
                )?;
            }
            tx.execute(
                "UPDATE scans SET send_state = 'queued', send_error = NULL WHERE id = ?1",
                [id],
            )?;
            queued += 1;
        }
        tx.commit()?;
        Ok(queued)
    }

    /// The oldest queued Scan, with the rows to send.
    pub fn next_queued(&self) -> Result<Option<QueuedScan>> {
        let head = self
            .conn
            .query_row(
                "SELECT id, environment, path, taken_at, terminal_id, tab FROM scans
                 WHERE send_state = 'queued' ORDER BY taken_at, id LIMIT 1",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, String>(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, environment, path, taken_at, terminal_id, tab)) = head else {
            return Ok(None);
        };
        let mut st = self.conn.prepare(
            "SELECT commodity_id, price, scu, level FROM observations
             WHERE scan_id = ?1 AND commodity_id IS NOT NULL AND price IS NOT NULL
               AND superseded = 0
             ORDER BY position",
        )?;
        let rows = st
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let superseded = self.conn.query_row(
            "SELECT COUNT(*) FROM observations
             WHERE scan_id = ?1 AND commodity_id IS NOT NULL AND price IS NOT NULL
               AND superseded = 1",
            [id],
            |r| r.get(0),
        )?;
        Ok(Some(QueuedScan {
            id,
            environment,
            path,
            taken_at,
            terminal_id,
            tab: if tab == "buy" { Tab::Buy } else { Tab::Sell },
            rows,
            superseded,
        }))
    }

    /// Records the outcome of sending a queued Scan: `Ok(())` sent, `Err` the reason.
    pub fn finish_sending(
        &self,
        scan_id: i64,
        outcome: std::result::Result<(), &str>,
        now: i64,
    ) -> Result<()> {
        match outcome {
            Ok(()) => self.conn.execute(
                "UPDATE scans SET send_state = 'sent', send_error = NULL, sent_at = ?2 WHERE id = ?1",
                params![scan_id, now],
            )?,
            Err(reason) => self.conn.execute(
                "UPDATE scans SET send_state = 'failed', send_error = ?2 WHERE id = ?1",
                params![scan_id, reason],
            )?,
        };
        Ok(())
    }

    pub fn discard_scan(&mut self, scan_id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM observations WHERE scan_id = ?1", [scan_id])?;
        tx.execute("DELETE FROM ocr_reads WHERE scan_id = ?1", [scan_id])?;
        tx.execute("DELETE FROM scans WHERE id = ?1", [scan_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Which of these Scans are queued for sending.
    pub fn queued(&self, ids: &[i64]) -> Result<Vec<i64>> {
        let mut st = self
            .conn
            .prepare("SELECT 1 FROM scans WHERE id = ?1 AND send_state = 'queued'")?;
        let mut out = Vec::new();
        for id in ids {
            if st.exists([id])? {
                out.push(*id);
            }
        }
        Ok(out)
    }

    /// Scans waiting for the Submitter.
    pub fn queued_count(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM scans WHERE send_state = 'queued'",
            [],
            |r| r.get(0),
        )?)
    }

    pub fn price_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM prices", [], |r| r.get(0))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uex::parse_envelope;

    fn fixture<T: serde::de::DeserializeOwned>(name: &str) -> T {
        let p = format!(
            "{}/tests/fixtures/uex/{name}.json",
            env!("CARGO_MANIFEST_DIR")
        );
        parse_envelope(&std::fs::read(p).unwrap()).unwrap()
    }

    fn loaded() -> Store {
        let mut s = Store::open_in_memory().unwrap();
        let t: Vec<UexTerminal> = fixture("terminals");
        let t: Vec<_> = t.into_iter().filter(UexTerminal::is_commodity).collect();
        s.replace_static(
            "4.10.3",
            &t,
            &fixture::<Vec<_>>("commodities"),
            &fixture::<Vec<_>>("vehicles"),
            100,
        )
        .unwrap();
        s
    }

    #[test]
    fn static_data_round_trips() {
        let s = loaded();
        let t = s.terminals().unwrap();
        let levski = t.iter().find(|t| t.id == 778).unwrap();
        assert_eq!(levski.location, "Nyx › Levski");
        assert!(t.iter().all(|t| t.kind.starts_with("commodity")));
        assert!(s.commodities().unwrap().iter().any(|c| c.code == "AGRI"));
        assert_eq!(s.meta(keys::PATCH).unwrap().as_deref(), Some("4.10.3"));
        assert_eq!(s.meta_i64(keys::STATIC_LOADED_AT).unwrap(), Some(100));
    }

    #[test]
    fn prices_are_stored_from_the_players_side() {
        let mut s = loaded();
        let rows: Vec<UexPriceRow> = fixture("commodities_prices_all");
        s.replace_prices(&rows, 200).unwrap();
        assert_eq!(s.price_count().unwrap(), rows.len() as i64);
        // A sell-only Terminal has no Buy Price and no Stock.
        let sell_only = rows
            .iter()
            .find(|r| r.price_buy == 0.0 && r.price_sell > 0.0)
            .unwrap();
        let (buy, stock, sell, demand): (Option<f64>, Option<f64>, Option<f64>, Option<f64>) = s
            .conn
            .query_row(
                "SELECT buy_price, stock_scu, sell_price, demand_scu FROM prices
                 WHERE terminal_id = ?1 AND commodity_id = ?2",
                [sell_only.id_terminal, sell_only.id_commodity],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!((buy, stock), (None, None));
        assert_eq!(sell, Some(sell_only.price_sell));
        assert_eq!(demand, Some(sell_only.scu_sell));
        let p = s.prices().unwrap();
        assert_eq!(p.len(), rows.len());
        let mine = p
            .iter()
            .find(|p| {
                p.terminal_id == sell_only.id_terminal && p.commodity_id == sell_only.id_commodity
            })
            .unwrap();
        assert_eq!((mine.buy_price, mine.stock_level), (None, None));
        assert_eq!(mine.sell_price, Some(sell_only.price_sell));
    }

    #[test]
    fn new_uex_fields_round_trip() {
        let mut s = loaded();
        let rows: Vec<UexPriceRow> = fixture("commodities_prices_all");
        s.replace_prices(&rows, 200).unwrap();
        let r = rows
            .iter()
            .find(|r| r.scu_sell_avg.is_some_and(|v| v > 0.0))
            .unwrap();
        let p = s
            .prices()
            .unwrap()
            .into_iter()
            .find(|p| p.terminal_id == r.id_terminal && p.commodity_id == r.id_commodity)
            .unwrap();
        assert_eq!(p.demand_avg_scu, r.scu_sell_avg);
        assert_eq!(p.sell_avg, r.price_sell_avg.filter(|&v| v > 0.0));
        let sizes = r.container_sizes.as_deref().unwrap_or("");
        assert_eq!(p.container_sizes.len(), sizes.split(',').count());
        assert!(
            s.terminals()
                .unwrap()
                .iter()
                .any(|t| t.max_container_size.is_some())
        );
        assert!(
            s.vehicles()
                .unwrap()
                .iter()
                .any(|v| !v.container_sizes.is_empty())
        );
        assert!(s.commodities().unwrap().iter().any(|c| !c.is_volatile));
    }

    #[test]
    fn ships_use_override_else_model_capacity() {
        let s = loaded();
        let v = s
            .vehicles()
            .unwrap()
            .into_iter()
            .find(|v| v.scu.is_some())
            .unwrap();
        let a = s.add_ship("Hauler", Some(v.id), None).unwrap();
        let b = s.add_ship("Custom", Some(v.id), Some(7)).unwrap();
        let c = s.add_ship("Unknown", None, None).unwrap();
        let ships = s.ships().unwrap();
        let get = |id| ships.iter().find(|x| x.id == id).unwrap();
        assert_eq!(get(a).capacity_scu, v.scu);
        assert_eq!(get(a).model_name.as_deref(), Some(v.name.as_str()));
        assert_eq!(get(b).capacity_scu, Some(7));
        assert_eq!(get(c).capacity_scu, None);
        s.edit_ship(c, "Renamed", None, Some(3)).unwrap();
        assert_eq!(
            s.ships()
                .unwrap()
                .iter()
                .find(|x| x.id == c)
                .unwrap()
                .capacity_scu,
            Some(3)
        );
        s.remove_ship(a).unwrap();
        assert_eq!(s.ships().unwrap().len(), 2);
    }

    #[test]
    fn live_observations_keep_the_newest_confirmed_live_one() {
        use crate::scan::watch::Environment;
        let mut s = Store::open_in_memory().unwrap();
        let mk = |path: &str, env, at, tab, terminal, price| Scan {
            environment: env,
            path: path.into(),
            taken_at: at,
            panel: crate::scan::panel::Rect {
                x0: 0,
                y0: 0,
                x1: 1,
                y1: 1,
            },
            tab,
            inventory: None,
            terminal_id: terminal,
            inventory_is_ship: false,
            observations: vec![crate::scan::Observation {
                name_read: String::new(),
                commodity_id: Some(1),
                name_match: 1.0,
                scu: None,
                level: None,
                price: Some(crate::scan::parse::Read {
                    value: price,
                    confidence: 1.0,
                }),
            }],
        };
        let live = Environment::Live;
        s.insert_scan(&mk("a", live, 100, Some(Tab::Sell), Some(5), 10))
            .unwrap();
        s.insert_scan(&mk("b", live, 200, Some(Tab::Sell), Some(5), 20))
            .unwrap();
        s.insert_scan(&mk("c", live, 150, Some(Tab::Buy), Some(5), 30))
            .unwrap();
        s.insert_scan(&mk(
            "d",
            Environment::Ptu,
            300,
            Some(Tab::Sell),
            Some(5),
            40,
        ))
        .unwrap();
        s.insert_scan(&mk("e", live, 400, None, Some(5), 50))
            .unwrap();
        s.insert_scan(&mk("f", live, 500, Some(Tab::Sell), None, 60))
            .unwrap();
        let mut o = s.live_observations().unwrap();
        o.sort_by_key(|o| o.seen_at);
        let got: Vec<_> = o.iter().map(|o| (o.tab.as_str(), o.price)).collect();
        assert_eq!(got, [("buy", 30.0), ("sell", 20.0)]);
    }

    fn trade(kind: TradeKind, terminal: Option<i64>, price: Option<f64>, at: i64) -> TradeInput {
        TradeInput {
            ship_id: 0,
            terminal_id: terminal,
            commodity_id: 1,
            kind,
            scu: 10,
            price,
            fee: None,
            traded_at: at,
            environment: "LIVE".into(),
            share: false,
        }
    }

    /// A store with one Ship, one Terminal and one commodity (ids returned).
    fn trade_store() -> (Store, i64, i64, i64) {
        let s = loaded();
        let ship = s.add_ship("Caterpillar", None, Some(576)).unwrap();
        let t = s.terminals().unwrap()[0].id;
        let c = s.commodities().unwrap()[0].id;
        (s, ship, t, c)
    }

    fn input(
        ship: i64,
        t: i64,
        c: i64,
        kind: TradeKind,
        price: Option<f64>,
        at: i64,
    ) -> TradeInput {
        let terminal = (kind != TradeKind::WriteOff).then_some(t);
        TradeInput {
            ship_id: ship,
            commodity_id: c,
            ..trade(kind, terminal, price, at)
        }
    }

    #[test]
    fn trades_round_trip_and_validate() {
        let (s, ship, t, c) = trade_store();
        s.set_meta(keys::PATCH, "4.10.3").unwrap();
        let id = s
            .add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        let got = s.trades().unwrap();
        assert_eq!(
            (got[0].environment.as_str(), got[0].patch.as_deref()),
            ("LIVE", Some("4.10.3"))
        );
        s.edit_trade(id, &input(ship, t, c, TradeKind::Buy, Some(7.0), 100))
            .unwrap();
        assert_eq!(s.trades().unwrap()[0].price, Some(7.0));
        s.add_trade(&input(ship, t, c, TradeKind::Sell, Some(9.0), 200))
            .unwrap();
        assert_eq!(s.trades().unwrap()[0].kind, TradeKind::Sell); // newest first
        s.delete_trade(id).unwrap();
        assert_eq!(s.trades().unwrap().len(), 1);
        let mut bad = input(ship, t, c, TradeKind::Buy, Some(1.0), 100);
        bad.scu = 0;
        assert!(s.add_trade(&bad).is_err());
        assert!(
            s.add_trade(&input(ship, t, c, TradeKind::Buy, None, 100))
                .is_err()
        );
        assert!(
            s.add_trade(&input(ship, -1, c, TradeKind::Buy, Some(1.0), 100))
                .is_err()
        );
        assert!(
            s.add_trade(&input(ship + 1, t, c, TradeKind::Buy, Some(1.0), 100))
                .is_err()
        );
        let mut ms = input(ship, t, c, TradeKind::Buy, Some(1.0), 100);
        ms.traded_at = 1_700_000_000_000;
        assert!(s.add_trade(&ms).is_err());
        ms.traded_at = 100;
        ms.environment = "DEV".into();
        assert!(s.add_trade(&ms).is_err());
    }

    #[test]
    fn trades_never_set_a_terminals_stock() {
        let (s, ship, t, c) = trade_store();
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        assert!(
            s.live_observations()
                .unwrap()
                .iter()
                .all(|o| o.scu.is_none())
        );
    }

    #[test]
    fn removing_a_ship_keeps_its_trades() {
        let (s, ship, t, c) = trade_store();
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        assert_eq!(s.ship_trade_count(ship).unwrap(), 1);
        s.remove_ship(ship).unwrap();
        let got = s.trades().unwrap();
        assert_eq!((got.len(), got[0].ship_id), (1, None));
        // The newest Trade has no Ship now: the defaults still load.
        assert_eq!(s.trade_defaults(None).unwrap().ship_id, None);
    }

    #[test]
    fn an_oversell_does_not_hide_later_buys() {
        let (s, ship, t, c) = trade_store();
        let buy = |kind, scu, at| {
            let mut i = input(ship, t, c, kind, Some(5.0), at);
            i.scu = scu;
            s.add_trade(&i).unwrap();
        };
        buy(TradeKind::Buy, 10, 100);
        buy(TradeKind::Sell, 15, 200);
        buy(TradeKind::Buy, 10, 300);
        assert_eq!(s.hold(ship, None, None).unwrap(), [(c, 10)]);
        assert_eq!(s.trade_defaults(Some(ship)).unwrap().scu, Some(10));
    }

    #[test]
    fn a_write_off_is_capped_by_the_hold_and_drops_terminal_and_price() {
        let (s, ship, t, c) = trade_store();
        assert!(
            s.add_trade(&input(ship, t, c, TradeKind::WriteOff, None, 100))
                .is_err()
        );
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        let mut w = input(ship, t, c, TradeKind::WriteOff, Some(1.0), 200);
        w.terminal_id = Some(t);
        w.scu = 11;
        assert!(s.add_trade(&w).is_err());
        w.scu = 10;
        let id = s.add_trade(&w).unwrap();
        let got = s.trades().unwrap();
        assert_eq!((got[0].terminal_id, got[0].price), (None, None));
        // Editing it leaves itself out of the hold, so it can stay at 10.
        s.edit_trade(id, &w).unwrap();
    }

    #[test]
    fn a_write_off_is_capped_by_the_hold_at_its_own_time() {
        let (s, ship, t, c) = trade_store();
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 300))
            .unwrap();
        // 10 SCU at time 200, though the hold carries 20 after the later Buy.
        let mut w = input(ship, t, c, TradeKind::WriteOff, None, 200);
        w.scu = 11;
        assert!(s.add_trade(&w).is_err());
        w.scu = 10;
        s.add_trade(&w).unwrap();
    }

    #[test]
    fn run_marks_round_trip() {
        let (s, ship, t, c) = trade_store();
        let id = s
            .add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        let mark = |s: &Store| -> Option<String> {
            s.conn
                .query_row("SELECT run_mark FROM trades WHERE id = ?1", [id], |r| {
                    r.get(0)
                })
                .unwrap()
        };
        s.set_run_mark(id, Some(RunMark::Split)).unwrap();
        assert_eq!(mark(&s).as_deref(), Some("split"));
        s.set_run_mark(id, None).unwrap();
        assert_eq!(mark(&s), None);
        assert!(s.set_run_mark(id + 99, Some(RunMark::Merge)).is_err());
    }

    #[test]
    fn the_ledger_closes_a_run_with_its_profit() {
        let (s, ship, t, c) = trade_store();
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        s.add_trade(&input(ship, t, c, TradeKind::Sell, Some(8.0), 200))
            .unwrap();
        let l = s.ledger(ledger::SESSION_GAP_S).unwrap();
        assert_eq!(l.sessions.len(), 1);
        let run = &l.sessions[0].runs[0];
        assert_eq!(run.profit, Some(30.0));
    }

    #[test]
    fn a_smaller_session_gap_splits_sessions() {
        let (s, ship, t, c) = trade_store();
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        s.add_trade(&input(ship, t, c, TradeKind::Sell, Some(8.0), 200))
            .unwrap();
        assert_eq!(s.ledger(ledger::SESSION_GAP_S).unwrap().sessions.len(), 1);
        assert_eq!(s.ledger(50).unwrap().sessions.len(), 2);
    }

    #[test]
    fn current_terminal_is_the_newer_of_scan_and_trade() {
        let (s, ship, t, c) = trade_store();
        assert_eq!(s.current_terminal().unwrap(), None);
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        let here = |id, at| {
            Some(CurrentTerminal {
                terminal_id: id,
                at,
            })
        };
        assert_eq!(s.current_terminal().unwrap(), here(t, 100));
        let scan = |path: &str, at: i64, guessed: bool| {
            s.conn
                .execute(
                    "INSERT INTO scans (environment, path, taken_at, inventory_is_ship, terminal_id,
                       terminal_guessed, panel_x0, panel_y0, panel_x1, panel_y1)
                     VALUES ('LIVE', ?1, ?2, 0, 777, ?3, 0, 0, 1, 1)",
                    params![path, at, guessed],
                )
                .unwrap();
        };
        scan("older", 50, false);
        assert_eq!(s.current_terminal().unwrap(), here(t, 100));
        // A guessed Terminal isn't confirmed: it doesn't count.
        scan("guessed", 300, true);
        assert_eq!(s.current_terminal().unwrap(), here(t, 100));
        scan("newer", 200, false);
        assert_eq!(s.current_terminal().unwrap(), here(777, 200));
    }

    #[test]
    fn defaults_suggest_ptu_only_for_a_fresh_ptu_scan() {
        let (s, ship, _, _) = trade_store();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let scan = |path: &str, at: i64| {
            s.conn
                .execute(
                    "INSERT INTO scans (environment, path, taken_at, inventory_is_ship,
                       panel_x0, panel_y0, panel_x1, panel_y1) VALUES ('PTU', ?1, ?2, 0, 0, 0, 1, 1)",
                    params![path, at],
                )
                .unwrap();
        };
        assert_eq!(s.trade_defaults(Some(ship)).unwrap().environment, "LIVE");
        scan("old", now - 3 * 3600);
        assert_eq!(s.trade_defaults(Some(ship)).unwrap().environment, "LIVE");
        scan("new", now - 60);
        assert_eq!(s.trade_defaults(Some(ship)).unwrap().environment, "PTU");
    }

    #[test]
    fn trades_are_observations_except_write_offs_and_ptu() {
        let (s, ship, t, c) = trade_store();
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        s.add_trade(&input(ship, t, c, TradeKind::Sell, Some(9.0), 200))
            .unwrap();
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(4.0), 250))
            .unwrap();
        s.add_trade(&input(ship, t, c, TradeKind::WriteOff, None, 300))
            .unwrap();
        let mut o: Vec<_> = s
            .live_observations()
            .unwrap()
            .into_iter()
            .map(|o| (o.tab, o.price, o.seen_at))
            .collect();
        o.sort_by_key(|o| o.2);
        assert_eq!(o, [("sell".into(), 9.0, 200), ("buy".into(), 4.0, 250)]);
        s.conn
            .execute("UPDATE trades SET environment = 'PTU'", [])
            .unwrap();
        assert!(s.live_observations().unwrap().is_empty());
    }

    #[test]
    fn defaults_follow_the_hold() {
        let (s, ship, t, c) = trade_store();
        let d = s.trade_defaults(Some(ship)).unwrap();
        assert_eq!((d.kind, d.commodity_id), (TradeKind::Buy, None));
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        let d = s.trade_defaults(None).unwrap();
        assert_eq!((d.ship_id, d.terminal_id), (Some(ship), Some(t)));
        assert_eq!(
            (d.kind, d.commodity_id, d.scu),
            (TradeKind::Sell, Some(c), Some(10))
        );
        // The Buy is the newest Observation of that Terminal, but on the other side.
        assert_eq!(d.price, None);
        s.add_trade(&input(ship, t, c, TradeKind::Sell, Some(9.0), 200))
            .unwrap();
        assert_eq!(s.trade_defaults(Some(ship)).unwrap().kind, TradeKind::Buy);
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 300))
            .unwrap();
        s.add_trade(&input(ship, t, c, TradeKind::WriteOff, None, 400))
            .unwrap();
        assert_eq!(s.trade_defaults(Some(ship)).unwrap().kind, TradeKind::Buy);
    }

    #[test]
    fn reload_replaces_instead_of_duplicating() {
        let mut s = loaded();
        let n = s.terminals().unwrap().len();
        s.replace_static("4.11.0", &[], &[], &[], 300).unwrap();
        assert_eq!(s.terminals().unwrap().len(), 0);
        assert!(n > 0);
        assert_eq!(s.meta(keys::PATCH).unwrap().as_deref(), Some("4.11.0"));
    }

    #[test]
    fn reopening_a_file_keeps_data() {
        let dir = std::env::temp_dir().join(format!("uplink-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cache.sqlite");
        {
            let s = Store::open(&path).unwrap();
            s.set_meta("k", "v").unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.meta("k").unwrap().as_deref(), Some("v"));
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn dup_scan(path: &str, taken_at: i64, terminal: i64, commodities: &[i64]) -> Scan {
        use crate::scan::parse::Read;
        let sure = |value| {
            Some(Read {
                value,
                confidence: 1.0,
            })
        };
        Scan {
            environment: Environment::Live,
            path: path.into(),
            taken_at,
            panel: crate::scan::panel::Rect {
                x0: 0,
                y0: 0,
                x1: 1,
                y1: 1,
            },
            tab: Some(Tab::Sell),
            inventory: None,
            terminal_id: Some(terminal),
            inventory_is_ship: false,
            observations: commodities
                .iter()
                .map(|c| crate::scan::Observation {
                    name_read: String::new(),
                    commodity_id: Some(*c),
                    name_match: 1.0,
                    scu: sure(10),
                    level: Some(Read {
                        value: 4u8,
                        confidence: 1.0,
                    }),
                    price: sure(100),
                })
                .collect(),
        }
    }

    fn dup_flags(s: &Store, id: i64) -> Vec<bool> {
        s.observations(id)
            .unwrap()
            .iter()
            .map(|o| o.duplicate)
            .collect()
    }

    #[test]
    fn first_read_in_a_visit_wins() {
        let mut s = Store::open_in_memory().unwrap();
        // Same commodity twice in one Scan: the second is the duplicate.
        let a = s
            .insert_scan(&dup_scan("a", 100, 1, &[5, 6, 5]))
            .unwrap()
            .unwrap();
        // Same Terminal, later Scan: duplicate. Another Terminal: never.
        let b = s
            .insert_scan(&dup_scan("b", 200, 1, &[5, 7]))
            .unwrap()
            .unwrap();
        let other = s
            .insert_scan(&dup_scan("c", 210, 2, &[5]))
            .unwrap()
            .unwrap();
        // Beyond the Visit gap: a new Visit, so no duplicate.
        let later = s
            .insert_scan(&dup_scan("d", 200 + VISIT_GAP_S + 1, 1, &[5]))
            .unwrap()
            .unwrap();
        assert_eq!(dup_flags(&s, a), [false, false, true]);
        assert_eq!(dup_flags(&s, b), [true, false]);
        assert_eq!(dup_flags(&s, other), [false]);
        assert_eq!(dup_flags(&s, later), [false]);
        let counts: Vec<(i64, u32)> = s
            .scans()
            .unwrap()
            .iter()
            .map(|x| (x.id, x.duplicates))
            .collect();
        for (id, n) in [(a, 1), (b, 1), (other, 0), (later, 0)] {
            assert!(
                counts.contains(&(id, n)),
                "{id} has {n} duplicates: {counts:?}"
            );
        }

        // The first Scan was sent already: the later read is still a duplicate, and not sent.
        s.queue_scans(&[a]).unwrap();
        s.finish_sending(a, Ok(()), 300).unwrap();
        assert_eq!(dup_flags(&s, b), [true, false]);
        s.queue_scans(&[b, other]).unwrap();
        let next = s.next_queued().unwrap().unwrap();
        assert_eq!((next.id, next.rows.len()), (b, 1));
        assert_eq!(next.rows[0].0, 7);

        // Deleting works on editable Scans only.
        s.delete_observation(a, 0).unwrap(); // sent: refused
        assert_eq!(s.observations(a).unwrap().len(), 3);
        s.delete_observation(later, 0).unwrap();
        assert!(s.observations(later).unwrap().is_empty());
    }

    #[test]
    fn deleting_a_bad_first_read_makes_the_second_one_count() {
        // #37: the first read was a misread; deleting it lets the later read be sent.
        let mut s = Store::open_in_memory().unwrap();
        let a = s
            .insert_scan(&dup_scan("a", 100, 1, &[5]))
            .unwrap()
            .unwrap();
        let b = s
            .insert_scan(&dup_scan("b", 200, 1, &[5]))
            .unwrap()
            .unwrap();
        assert_eq!(dup_flags(&s, b), [true]);
        s.delete_observation(a, 0).unwrap();
        assert_eq!(dup_flags(&s, b), [false]);
        s.queue_scans(&[b]).unwrap();
        let next = s.next_queued().unwrap().unwrap();
        assert_eq!((next.id, next.rows.len()), (b, 1));
    }

    #[test]
    fn a_price_far_from_the_reference_is_flagged() {
        use crate::scan::watch::Environment;
        let mut s = Store::open_in_memory().unwrap();
        // Terminal 5: commodity 1 has a Reported Price 1000; commodity 2 only an average 1000.
        s.conn
            .execute_batch(
                "INSERT INTO prices (terminal_id, commodity_id, sell_price, reported_at)
                   VALUES (5, 1, 1000, 1);
                 INSERT INTO prices (terminal_id, commodity_id, sell_avg, reported_at)
                   VALUES (5, 2, 1000, 1);
                 INSERT INTO prices (terminal_id, commodity_id, sell_price, sell_avg, buy_price, reported_at)
                   VALUES (5, 3, 1000, 10000, 1000, 1), (5, 4, 10000, 1000, NULL, 1);",
            )
            .unwrap();
        let mut at = 0;
        let mut scan = |tab, terminal, commodity, price, confidence| {
            at += 1;
            let sc = Scan {
                environment: Environment::Live,
                path: format!("p{at}"),
                taken_at: at,
                panel: crate::scan::panel::Rect {
                    x0: 0,
                    y0: 0,
                    x1: 1,
                    y1: 1,
                },
                tab: Some(tab),
                inventory: None,
                terminal_id: Some(terminal),
                inventory_is_ship: false,
                observations: vec![crate::scan::Observation {
                    name_read: String::new(),
                    commodity_id: Some(commodity),
                    name_match: 1.0,
                    scu: Some(crate::scan::parse::Read {
                        value: 1,
                        confidence: 1.0,
                    }),
                    level: Some(crate::scan::parse::Read {
                        value: 4,
                        confidence: 1.0,
                    }),
                    price: Some(crate::scan::parse::Read {
                        value: price,
                        confidence,
                    }),
                }],
            };
            let id = s.insert_scan(&sc).unwrap().unwrap();
            (id, s.observations(id).unwrap()[0].flagged)
        };
        use Tab::{Buy, Sell};
        assert!(scan(Sell, 5, 1, 10_000, 0.9).1, "10x");
        assert!(scan(Sell, 5, 1, 100, 0.9).1, "/10");
        assert!(scan(Sell, 5, 2, 10_000, 0.9).1, "10x of the average");
        assert!(!scan(Sell, 5, 1, 1300, 0.9).1, "30% move");
        assert!(!scan(Sell, 6, 1, 10_000, 0.9).1, "no reference price");
        // A clean read (confidence 1.0) is checked too.
        assert!(scan(Sell, 5, 1, 10_000, 1.0).1, "confident misread");
        // Buy tab uses the buy side; commodity 1 has no buy price.
        assert!(scan(Buy, 5, 3, 10_000, 1.0).1, "buy tab 10x");
        assert!(!scan(Buy, 5, 1, 10_000, 1.0).1, "buy tab, no buy reference");
        // Reported Price wins over the average: 3 has reported 1000 and average 10000,
        // 4 has reported 10000 and average 1000.
        assert!(
            scan(Sell, 5, 3, 10_000, 1.0).1,
            "far from reported, near average"
        );
        assert!(
            scan(Sell, 5, 4, 1000, 1.0).1,
            "near average, far from reported"
        );
        assert!(!scan(Sell, 5, 3, 1000, 1.0).1, "near reported");
        let (id, _) = scan(Sell, 5, 1, 10_000, 1.0);
        let (id2, _) = scan(Sell, 5, 1, 10_000, 1.0);
        // The only Buy read at Terminal 6: deleting it is no duplicate (#49).
        let (lone, _) = scan(Buy, 6, 2, 500, 1.0);
        let edit = ObservationEdit {
            commodity_id: Some(1),
            scu: Some(1),
            level: Some(4),
            price: Some(1200),
        };
        s.edit_observation(id, 0, &edit).unwrap();
        assert!(!s.observations(id).unwrap()[0].flagged, "edited");
        // UEX's price for the review screen: the same reference, gone once the price is edited.
        let far = &s.observations(id2).unwrap()[0];
        assert_eq!((far.uex_price, far.uex_reported_at), (Some(1000), Some(1)));
        let edited = &s.observations(id).unwrap()[0];
        assert_eq!((edited.uex_price, edited.uex_reported_at), (None, None));

        // Saving the row confirms its price, even unchanged.
        let same_price = ObservationEdit {
            scu: Some(2),
            price: Some(10_000),
            ..edit.clone()
        };
        s.edit_observation(id2, 0, &same_price).unwrap();
        assert!(!s.observations(id2).unwrap()[0].flagged, "price confirmed");

        // A row added by hand is never checked, even 10x off; a Scan with no rows has 0 flagged.
        s.conn
            .execute_batch(
                "INSERT INTO commodities (id, name, code, is_raw, is_illegal, is_available_live)
                 VALUES (1, 'A', 'A', 0, 0, 1);",
            )
            .unwrap();
        let by_hand = ObservationEdit {
            price: Some(10_000),
            ..edit.clone()
        };
        assert!(s.add_observation(id2, &by_hand).unwrap());
        let rows = s.observations(id2).unwrap();
        assert!(rows[1].by_hand && !rows[1].flagged, "by hand");
        s.delete_observation(id2, 0).unwrap();
        s.delete_observation(id2, 1).unwrap();
        let flagged = s
            .scans()
            .unwrap()
            .iter()
            .find(|x| x.id == id2)
            .unwrap()
            .flagged;
        assert_eq!(flagged, 0, "no rows");

        // The OCR's read survives the player's edit and delete (#49); by-hand rows aren't in it.
        let read = |s: &Store, scan: i64| -> Vec<(i64, Option<i64>)> {
            s.conn
                .prepare("SELECT position, price FROM ocr_reads WHERE scan_id = ?1")
                .unwrap()
                .query_map([scan], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        assert_eq!(read(&s, id), [(0, Some(10_000))], "edited to 1200");
        assert_eq!(read(&s, id2), [(0, Some(10_000))], "deleted");

        // The export lists the edit, a row added by hand and the delete; clean reads aren't misses,
        // and neither is id2's deleted row: commodity 1 is still in the Visit, so a duplicate.
        assert!(s.add_observation(id, &by_hand).unwrap());
        s.delete_observation(lone, 0).unwrap();
        let misses: Vec<_> = [id, id2, lone]
            .into_iter()
            .flat_map(|scan| {
                let price = |r: Option<RowRead>| r.map(|r| r.price);
                s.ocr_misses(scan)
                    .unwrap()
                    .into_iter()
                    .map(move |m| (scan, m.position, price(m.read), price(m.now)))
            })
            .collect();
        assert_eq!(
            misses,
            [
                (id, 0, Some(Some(10_000)), Some(Some(1200))),
                (id, 1, None, Some(Some(10_000))),
                (lone, 0, Some(Some(500)), None),
            ]
        );
        s.discard_scan(id).unwrap();
        assert!(read(&s, id).is_empty(), "discarded with its Scan");
    }

    #[test]
    fn confirm_clears_a_flag_but_not_a_missing_value() {
        use crate::scan::parse::Read;
        use crate::scan::watch::Environment;
        let mut s = Store::open_in_memory().unwrap();
        let row = |scu| crate::scan::Observation {
            name_read: String::new(),
            commodity_id: Some(1),
            name_match: 0.5,
            scu,
            level: Some(Read {
                value: 4,
                confidence: 0.5,
            }),
            price: Some(Read {
                value: 1000,
                confidence: 0.5,
            }),
        };
        let id = s
            .insert_scan(&Scan {
                environment: Environment::Live,
                path: "p".into(),
                taken_at: 1,
                panel: crate::scan::panel::Rect {
                    x0: 0,
                    y0: 0,
                    x1: 1,
                    y1: 1,
                },
                tab: Some(Tab::Sell),
                inventory: None,
                terminal_id: Some(5),
                inventory_is_ship: false,
                observations: vec![
                    row(Some(Read {
                        value: 10,
                        confidence: 0.5,
                    })),
                    row(None),
                ],
            })
            .unwrap()
            .unwrap();
        let to_check = |s: &Store| s.scans().unwrap()[0].flagged;
        assert_eq!(to_check(&s), 2);

        s.confirm_observation(id, 0).unwrap();
        s.confirm_observation(id, 1).unwrap(); // no SCU: refused
        let rows = s.observations(id).unwrap();
        assert!(!rows[0].flagged, "confirmed");
        assert!(rows[1].flagged, "missing SCU");
        assert_eq!(to_check(&s), 1, "the Visit's count drops");

        // Clearing a value after the Confirm flags the row again.
        let cleared = ObservationEdit {
            commodity_id: Some(1),
            scu: None,
            level: Some(4),
            price: Some(1000),
        };
        s.edit_observation(id, 0, &cleared).unwrap();
        assert!(
            s.observations(id).unwrap()[0].flagged,
            "cleared after Confirm"
        );
    }

    fn shared_input(ship: i64, t: i64, c: i64, kind: TradeKind, at: i64) -> TradeInput {
        TradeInput {
            share: true,
            ..input(ship, t, c, kind, Some(5.0), at)
        }
    }

    fn share_of(s: &Store, id: i64) -> Option<ShareState> {
        s.trades()
            .unwrap()
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
            .share
    }

    #[test]
    fn ptu_and_write_offs_are_never_queued() {
        let (s, ship, t, c) = trade_store();
        let local = s
            .add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        let live = s
            .add_trade(&shared_input(ship, t, c, TradeKind::Buy, 110))
            .unwrap();
        let mut ptu = shared_input(ship, t, c, TradeKind::Buy, 120);
        ptu.environment = "PTU".into();
        let ptu = s.add_trade(&ptu).unwrap();
        let mut wo = shared_input(ship, t, c, TradeKind::WriteOff, 130);
        wo.price = None;
        wo.terminal_id = None;
        let wo = s.add_trade(&wo).unwrap();
        assert_eq!(share_of(&s, local), None);
        assert_eq!(share_of(&s, live), Some(ShareState::Queued));
        assert_eq!(share_of(&s, ptu), None);
        assert_eq!(share_of(&s, wo), None);
        // share_trades skips PTU and Write-offs too, and what is already queued.
        assert_eq!(s.share_trades(&[local, live, ptu, wo]).unwrap(), 1);
        assert_eq!(share_of(&s, ptu), None);
    }

    #[test]
    fn sending_records_the_outcome_and_an_edit_requeues() {
        let (s, ship, t, c) = trade_store();
        let id = s
            .add_trade(&shared_input(ship, t, c, TradeKind::Buy, 100))
            .unwrap();
        let job = s.next_share().unwrap().unwrap();
        assert_eq!((job.id, job.uex_id), (id, None));
        assert_eq!(job.body().operation, "buy");
        s.finish_share(
            &job,
            &ShareOutcome::Shared {
                uex_id: 77,
                uex_modified_at: 500,
            },
        )
        .unwrap();
        assert_eq!(share_of(&s, id), Some(ShareState::Shared));
        assert!(s.next_share().unwrap().is_none());
        assert_eq!(s.uex_remove_target(id).unwrap(), Some(77));
        // An edit queues an edit (uex_id kept).
        s.edit_trade(id, &input(ship, t, c, TradeKind::Buy, Some(9.0), 100))
            .unwrap();
        let job = s.next_share().unwrap().unwrap();
        assert_eq!((job.uex_id, job.price), (Some(77), 9.0));
        assert_eq!(job.body().id, Some(77));
        s.finish_share(&job, &ShareOutcome::Failed("trade_not_found".into()))
            .unwrap();
        let tr = &s.trades().unwrap()[0];
        assert_eq!(tr.share, Some(ShareState::Failed));
        assert_eq!(tr.share_error.as_deref(), Some("trade_not_found"));
        assert_eq!(s.share_attention_count().unwrap(), 1);
        // Waiting states come back when the key is set.
        s.finish_share(&job, &ShareOutcome::NoSecretKey).unwrap();
        assert_eq!(s.requeue_waiting_shares().unwrap(), 1);
        assert_eq!(share_of(&s, id), Some(ShareState::Queued));
        // An edit made while sending keeps the Trade queued.
        let job = s.next_share().unwrap().unwrap();
        s.conn
            .execute("UPDATE trades SET modified_at = 1", [])
            .unwrap();
        s.finish_share(
            &job,
            &ShareOutcome::Shared {
                uex_id: 77,
                uex_modified_at: 600,
            },
        )
        .unwrap();
        assert_eq!(share_of(&s, id), Some(ShareState::Queued));
    }

    #[test]
    fn a_shared_trade_cannot_become_ptu_or_a_write_off() {
        let (s, ship, t, c) = trade_store();
        s.add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 50))
            .unwrap();
        let id = s
            .add_trade(&shared_input(ship, t, c, TradeKind::Buy, 100))
            .unwrap();
        let job = s.next_share().unwrap().unwrap();
        s.finish_share(
            &job,
            &ShareOutcome::Shared {
                uex_id: 1,
                uex_modified_at: 1,
            },
        )
        .unwrap();
        let mut ptu = input(ship, t, c, TradeKind::Buy, Some(5.0), 100);
        ptu.environment = "PTU".into();
        assert!(s.edit_trade(id, &ptu).is_err());
        let mut wo = input(ship, t, c, TradeKind::WriteOff, None, 100);
        wo.scu = 1;
        assert!(s.edit_trade(id, &wo).is_err());
        assert_eq!(share_of(&s, id), Some(ShareState::Shared));
    }

    #[test]
    fn editing_a_local_trade_can_queue_an_add() {
        let (s, ship, t, c) = trade_store();
        let id = s
            .add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        s.edit_trade(id, &shared_input(ship, t, c, TradeKind::Buy, 100))
            .unwrap();
        assert_eq!(share_of(&s, id), Some(ShareState::Queued));
        assert_eq!(s.next_share().unwrap().unwrap().uex_id, None);
        // Unticked before it went out (or while waiting for a key): it stays local.
        s.edit_trade(id, &input(ship, t, c, TradeKind::Buy, Some(5.0), 100))
            .unwrap();
        assert_eq!(share_of(&s, id), None);
        assert!(s.next_share().unwrap().is_none());
    }

    fn uex_trade(id: i64, modified: i64, scu: i64) -> UexUserTrade {
        UexUserTrade {
            id,
            id_terminal: 1,
            id_commodity: 2,
            operation: Some("sell".into()),
            scu,
            price: 8.0,
            date_added: 40,
            date_modified: modified,
        }
    }

    #[test]
    fn import_updates_inserts_and_marks_removed() {
        let (s, ship, t, c) = trade_store();
        let kept = s
            .add_trade(&shared_input(ship, t, c, TradeKind::Buy, 100))
            .unwrap();
        let gone = s
            .add_trade(&shared_input(ship, t, c, TradeKind::Buy, 110))
            .unwrap();
        let local = s
            .add_trade(&input(ship, t, c, TradeKind::Buy, Some(5.0), 120))
            .unwrap();
        for (uex_id, at) in [(1, 100), (2, 110)] {
            let job = s.next_share().unwrap().unwrap();
            s.finish_share(
                &job,
                &ShareOutcome::Shared {
                    uex_id,
                    uex_modified_at: at,
                },
            )
            .unwrap();
        }
        let sum = s
            .apply_import(&[uex_trade(1, 9_999_999_999, 33), uex_trade(5, 60, 7)])
            .unwrap();
        assert_eq!((sum.updated, sum.added, sum.removed), (1, 1, 1));
        let all = s.trades().unwrap();
        let get = |id| all.iter().find(|t| t.id == id).unwrap();
        // Updated from UEX; Ship and time stay.
        assert_eq!((get(kept).scu, get(kept).kind), (33, TradeKind::Sell));
        assert_eq!((get(kept).ship_id, get(kept).traded_at), (Some(ship), 100));
        assert_eq!(get(gone).share, Some(ShareState::RemovedOnUex));
        assert_eq!(get(local).share, None);
        let new = all.iter().find(|t| t.uex_id == Some(5)).unwrap();
        assert_eq!(
            (new.ship_id, new.traded_at, new.share, new.history),
            (None, 40, Some(ShareState::Shared), false)
        );
        assert_eq!(new.environment, "LIVE");
        // Share again: a new add; Delete here too is local only.
        assert_eq!(s.uex_remove_target(gone).unwrap(), None);
        assert_eq!(s.share_trades(&[gone]).unwrap(), 1);
        assert_eq!(s.next_share().unwrap().unwrap().uex_id, None);
        // The Ledger keeps imported Trades Unassigned until the player decides.
        let l = s.ledger(7200).unwrap();
        assert_eq!(l.unassigned, [new.id]);
        assert_eq!(s.keep_as_history(&[new.id]).unwrap(), 1);
        let l = s.ledger(7200).unwrap();
        assert!(l.unassigned.is_empty());
        assert_eq!(l.history, [new.id]);
        // History stays history through the next import.
        s.apply_import(&[uex_trade(5, 70, 8)]).unwrap();
        assert!(s.trades().unwrap().iter().any(|t| t.history && t.scu == 8));
        assert_eq!(s.assign_ship(&[new.id], ship).unwrap(), 1);
        assert!(s.ledger(7200).unwrap().history.is_empty());
    }

    #[test]
    fn migrations_end_with_the_share_columns() {
        let (s, ..) = trade_store();
        s.conn
            .prepare("SELECT share, share_error, history, modified_at, uex_modified_at FROM trades")
            .unwrap();
    }
}
