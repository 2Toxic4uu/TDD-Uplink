//! Typed UEX API 2.0 responses. Only the fields we use; serde ignores the rest,
//! so new UEX fields never break parsing.

use serde::{Deserialize, Deserializer, Serialize};

/// Every UEX response is wrapped in this envelope.
#[derive(Debug, Deserialize)]
pub struct Envelope<T> {
    pub status: String,
    #[serde(default)]
    pub message: String,
    pub data: Option<T>,
}

#[derive(Debug, Deserialize, Clone, PartialEq)]
pub struct GameVersions {
    pub live: String,
    pub ptu: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct UexTerminal {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub displayname: Option<String>,
    #[serde(default)]
    pub nickname: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, deserialize_with = "flag")]
    pub is_available_live: bool,
    pub star_system_name: Option<String>,
    pub planet_name: Option<String>,
    pub moon_name: Option<String>,
    pub space_station_name: Option<String>,
    pub city_name: Option<String>,
    pub outpost_name: Option<String>,
    #[serde(default)]
    pub max_container_size: Option<i64>,
}

impl UexTerminal {
    /// Scope: commodity Terminals only (regular and raw).
    pub fn is_commodity(&self) -> bool {
        self.kind == "commodity" || self.kind == "commodity_raw"
    }
}

#[derive(Debug, Deserialize, Clone)]
pub struct UexCommodity {
    pub id: i64,
    pub name: String,
    pub code: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub weight_scu: Option<f64>,
    #[serde(default, deserialize_with = "flag")]
    pub is_raw: bool,
    #[serde(default, deserialize_with = "flag")]
    pub is_illegal: bool,
    #[serde(default, deserialize_with = "flag")]
    pub is_available_live: bool,
    #[serde(default, deserialize_with = "flag")]
    pub is_volatile_qt: bool,
    #[serde(default, deserialize_with = "flag")]
    pub is_volatile_time: bool,
}

#[derive(Debug, Deserialize, Clone)]
pub struct UexVehicle {
    pub id: i64,
    pub name: String,
    pub name_full: String,
    #[serde(default)]
    pub scu: f64,
    #[serde(default, deserialize_with = "flag")]
    pub is_spaceship: bool,
    /// Comma-separated SCU sizes ("1,2,4"); may be null or empty.
    #[serde(default)]
    pub container_sizes: Option<String>,
}

/// One row of `commodities_prices_all`, in UEX's own naming.
/// Checked against live data on 2026-12-11: `price_buy` is what the player pays
/// (mining outposts have only `price_buy`, TDDs only `price_sell` for Agricium).
#[derive(Debug, Deserialize, Clone)]
pub struct UexPriceRow {
    pub id_commodity: i64,
    pub id_terminal: i64,
    #[serde(default)]
    pub price_buy: f64,
    #[serde(default)]
    pub price_sell: f64,
    #[serde(default)]
    pub scu_buy: f64,
    #[serde(default)]
    pub scu_sell: f64,
    #[serde(default)]
    pub status_buy: i64,
    #[serde(default)]
    pub status_sell: i64,
    #[serde(default)]
    pub date_modified: i64,
    #[serde(default)]
    pub price_buy_avg: Option<f64>,
    #[serde(default)]
    pub price_sell_avg: Option<f64>,
    /// Typical Demand (SCU) at this Terminal.
    #[serde(default)]
    pub scu_sell_avg: Option<f64>,
    #[serde(default)]
    pub container_sizes: Option<String>,
}

/// UEX sends booleans as 0/1 (sometimes null).
fn flag<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(Option::<i64>::deserialize(d)?.unwrap_or(0) != 0)
}

/// Body of a `data_submit` commodity report (UEX docs, checked 2026-12-11). Each price
/// row has Buy or Sell fields, never both: one Shop Inventory tab per Scan.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UexSubmission {
    pub id_terminal: i64,
    #[serde(rename = "type")]
    pub kind: &'static str,
    /// 0 for testing: dev builds and tests always send 0.
    pub is_production: u8,
    pub prices: Vec<UexSubmitPrice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_version: Option<String>,
    /// The screenshot as plain base64 (no data-URL prefix), up to 10 MB.
    pub screenshot: String,
    /// When the screenshot was taken, Unix seconds; UEX takes the last 30 days.
    pub date_added: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct UexSubmitPrice {
    pub id_commodity: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_buy: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_sell: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scu_buy: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scu_sell: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_buy: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_sell: Option<u8>,
}

/// `data_submit`'s answer. `ids_reports` are "0" when `is_production` is 0.
#[derive(Debug, Deserialize)]
pub struct UexSubmitResult {
    #[serde(default)]
    pub ids_reports: Vec<serde_json::Value>,
    #[serde(default)]
    pub username: Option<String>,
}

/// One row of `user_trades` (the player's own shared Trades). Nullable names and fields we
/// don't use (fleet, organization, user) are ignored.
#[derive(Debug, Deserialize, Clone, PartialEq)]
pub struct UexUserTrade {
    pub id: i64,
    #[serde(default)]
    pub id_terminal: i64,
    #[serde(default)]
    pub id_commodity: i64,
    /// "buy" or "sell".
    #[serde(default)]
    pub operation: Option<String>,
    #[serde(default)]
    pub scu: i64,
    /// Per SCU.
    #[serde(default)]
    pub price: f64,
    #[serde(default)]
    pub date_added: i64,
    #[serde(default)]
    pub date_modified: i64,
}

/// Body of `user_trades_add` / `user_trades_edit` (UEX docs, checked 2026-12-14). `id` is
/// only set for an edit. The fleet field is left out.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UexUserTradeIn {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    pub id_terminal: i64,
    pub id_commodity: i64,
    /// "buy" or "sell".
    pub operation: &'static str,
    pub scu: u32,
    /// Per SCU.
    pub price: f64,
    /// Every build sends 1 (AGENTS.md).
    pub is_production: u8,
}

/// `user_trades_add`'s answer.
#[derive(Debug, Deserialize, Clone, PartialEq)]
pub struct UexUserTradeAdded {
    pub id_user_trade: i64,
}
