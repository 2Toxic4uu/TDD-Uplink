//! UEX API 2.0 client: typed responses, the call budget, retries with back-off,
//! and a fallback base URL. Never logs the token or request headers.

pub mod types;

use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use tokio::sync::Mutex;

use crate::budget::CallBudget;
use types::{
    Envelope, GameVersions, UexCommodity, UexPriceRow, UexSubmission, UexSubmitResult, UexTerminal,
    UexUserTrade, UexUserTradeAdded, UexUserTradeIn, UexVehicle,
};

/// In use by the community Datarunner; the docs list the `.uk` one, kept as fallback.
pub const BASE_URLS: [&str; 2] = [
    "https://api.uexcorp.space/2.0/",
    "https://api.uexcorp.uk/2.0/",
];
/// Per installed copy. Guards against bugs and refresh loops, not a share of UEX's quota.
pub const CALLS_PER_MINUTE: usize = 10;
const ATTEMPTS: u32 = 3;

#[derive(Debug, thiserror::Error)]
pub enum UexError {
    #[error("UEX could not be reached: {0}")]
    Network(String),
    #[error("UEX answered HTTP {0}")]
    Http(u16),
    #[error("UEX refused the request: {status} {message}")]
    Api { status: String, message: String },
    #[error("UEX rate limit reached; calls are paused")]
    RateLimited,
    #[error("UEX sent data we could not read: {0}")]
    Decode(String),
}

pub struct UexClient {
    http: reqwest::Client,
    bases: Vec<String>,
    token: Option<String>,
    budget: Mutex<CallBudget>,
}

impl UexClient {
    /// `token` is the app token (built-in or the player's own); reads also work without one.
    pub fn new(token: Option<String>) -> Self {
        Self::with_bases(token, BASE_URLS.iter().map(|s| s.to_string()).collect())
    }

    pub fn with_bases(token: Option<String>, bases: Vec<String>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("TDD-Uplink/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(60))
            .build()
            .expect("static reqwest config");
        Self {
            http,
            bases,
            token: token.filter(|t| !t.trim().is_empty()),
            budget: Mutex::new(CallBudget::new(CALLS_PER_MINUTE)),
        }
    }

    pub async fn game_versions(&self) -> Result<GameVersions, UexError> {
        self.get("game_versions", &[]).await
    }

    /// Commodity Terminals only (regular and raw).
    pub async fn terminals(&self) -> Result<Vec<UexTerminal>, UexError> {
        let all: Vec<UexTerminal> = self.get("terminals", &[]).await?;
        Ok(all.into_iter().filter(UexTerminal::is_commodity).collect())
    }

    pub async fn commodities(&self) -> Result<Vec<UexCommodity>, UexError> {
        self.get("commodities", &[]).await
    }

    pub async fn vehicles(&self) -> Result<Vec<UexVehicle>, UexError> {
        self.get("vehicles", &[]).await
    }

    pub async fn prices_all(&self) -> Result<Vec<UexPriceRow>, UexError> {
        self.get("commodities_prices_all", &[]).await
    }

    /// Sends one price report. Not retried once UEX may have received it: a second copy
    /// would come back as `duplicated_report`. Only a failed connection tries the next
    /// base URL. `secret_key` goes in a header and is never logged.
    pub async fn submit(
        &self,
        secret_key: &str,
        report: &UexSubmission,
    ) -> Result<UexSubmitResult, UexError> {
        self.send_once(
            reqwest::Method::POST,
            "data_submit",
            secret_key,
            Some(report),
            parse_envelope,
        )
        .await
    }

    /// The player's shared Trades. `no_trades_found` is an empty list, not an error.
    pub async fn user_trades(&self, secret_key: &str) -> Result<Vec<UexUserTrade>, UexError> {
        match self.get_with("user_trades", &[], Some(secret_key)).await {
            Err(UexError::Api { status, .. }) if status == "no_trades_found" => Ok(Vec::new()),
            other => other,
        }
    }

    /// Adds a Trade. Never retried: a second add would duplicate it.
    pub async fn user_trades_add(
        &self,
        secret_key: &str,
        body: &UexUserTradeIn,
    ) -> Result<UexUserTradeAdded, UexError> {
        self.send_once(
            reqwest::Method::POST,
            "user_trades_add",
            secret_key,
            Some(body),
            parse_envelope,
        )
        .await
    }

    /// Edits a Trade (`body.id` is the UEX id). `trade_not_found` comes back as an error.
    pub async fn user_trades_edit(
        &self,
        secret_key: &str,
        body: &UexUserTradeIn,
    ) -> Result<(), UexError> {
        self.send_once(
            reqwest::Method::POST,
            "user_trades_edit",
            secret_key,
            Some(body),
            parse_envelope_empty,
        )
        .await
    }

    /// Removes a Trade; one UEX no longer has (`trade_not_found`) counts as removed.
    pub async fn user_trades_remove(&self, secret_key: &str, uex_id: i64) -> Result<(), UexError> {
        match self
            .send_once::<(), ()>(
                reqwest::Method::DELETE,
                &format!("user_trades_remove?id={uex_id}&is_production=1"),
                secret_key,
                None,
                parse_envelope_empty,
            )
            .await
        {
            Err(UexError::Api { status, .. }) if status == "trade_not_found" => Ok(()),
            other => other,
        }
    }

    /// One request with the secret key, no retry once UEX may have received it: only a failed
    /// connection tries the next base URL.
    async fn send_once<T, B: serde::Serialize>(
        &self,
        method: reqwest::Method,
        path: &str,
        secret_key: &str,
        json: Option<&B>,
        parse: fn(&[u8]) -> Result<T, UexError>,
    ) -> Result<T, UexError> {
        let mut last = UexError::Network("no attempt made".into());
        for base in &self.bases {
            self.wait_for_budget().await;
            let mut req = self
                .http
                .request(method.clone(), format!("{base}{path}"))
                .header("secret-key", secret_key);
            if let Some(body) = json {
                req = req.json(body);
            }
            if let Some(token) = &self.token {
                req = req.bearer_auth(token);
            }
            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) if e.is_connect() => {
                    last = UexError::Network(e.without_url().to_string());
                    continue;
                }
                Err(e) => return Err(UexError::Network(e.without_url().to_string())),
            };
            let code = resp.status();
            let body = resp
                .bytes()
                .await
                .map_err(|e| UexError::Network(e.without_url().to_string()))?;
            return match parse(&body) {
                Ok(data) => {
                    self.budget.lock().await.succeeded();
                    Ok(data)
                }
                Err(UexError::RateLimited) => {
                    self.budget.lock().await.rate_limited(Instant::now());
                    Err(UexError::RateLimited)
                }
                Err(UexError::Decode(_)) if !code.is_success() => {
                    Err(UexError::Http(code.as_u16()))
                }
                Err(e) => Err(e),
            };
        }
        Err(last)
    }

    async fn wait_for_budget(&self) {
        loop {
            let wait = match self.budget.lock().await.try_start(Instant::now()) {
                Ok(()) => return,
                Err(wait) => wait,
            };
            tokio::time::sleep(wait).await;
        }
    }

    async fn get<T: DeserializeOwned>(
        &self,
        resource: &str,
        query: &[(&str, &str)],
    ) -> Result<T, UexError> {
        self.get_with(resource, query, None).await
    }

    async fn get_with<T: DeserializeOwned>(
        &self,
        resource: &str,
        query: &[(&str, &str)],
        secret_key: Option<&str>,
    ) -> Result<T, UexError> {
        let mut last = UexError::Network("no attempt made".into());
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_secs(1 << (attempt - 1))).await;
            }
            self.wait_for_budget().await;
            // Alternate base URLs so one being down does not stop us.
            let base = &self.bases[attempt as usize % self.bases.len()];
            let mut req = self.http.get(format!("{base}{resource}")).query(query);
            if let Some(key) = secret_key {
                req = req.header("secret-key", key);
            }
            if let Some(token) = &self.token {
                req = req.bearer_auth(token);
            }
            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    // without_url: the error text must not carry anything sensitive
                    last = UexError::Network(e.without_url().to_string());
                    continue;
                }
            };
            let code = resp.status();
            let body = match resp.bytes().await {
                Ok(b) => b,
                Err(e) => {
                    last = UexError::Network(e.without_url().to_string());
                    continue;
                }
            };
            match parse_envelope(&body) {
                Ok(data) => {
                    self.budget.lock().await.succeeded();
                    return Ok(data);
                }
                Err(UexError::RateLimited) => {
                    self.budget.lock().await.rate_limited(Instant::now());
                    return Err(UexError::RateLimited);
                }
                Err(e) if code.is_server_error() => last = e,
                Err(UexError::Decode(_)) if !code.is_success() => {
                    return Err(UexError::Http(code.as_u16()));
                }
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }
}

/// UEX reports errors inside the envelope (`status` other than `ok`), usually
/// alongside a matching HTTP code.
pub fn parse_envelope<T: DeserializeOwned>(body: &[u8]) -> Result<T, UexError> {
    let env: Envelope<T> =
        serde_json::from_slice(body).map_err(|e| UexError::Decode(e.to_string()))?;
    match (env.status.as_str(), env.data) {
        ("ok", Some(data)) => Ok(data),
        ("ok", None) => Err(UexError::Decode("status ok but no data".into())),
        ("requests_limit_reached", _) => Err(UexError::RateLimited),
        (status, _) => Err(UexError::Api {
            status: status.to_string(),
            message: env.message,
        }),
    }
}

/// For calls that answer `ok` with no data (`user_trades_edit`, `user_trades_remove`).
pub fn parse_envelope_empty(body: &[u8]) -> Result<(), UexError> {
    let env: Envelope<serde_json::Value> =
        serde_json::from_slice(body).map_err(|e| UexError::Decode(e.to_string()))?;
    if env.status == "ok" {
        return Ok(());
    }
    parse_envelope::<serde_json::Value>(body).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::UexSubmitPrice;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!(
            "{}/tests/fixtures/uex/{name}.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    #[test]
    fn submission_matches_the_documented_shape() {
        let report = UexSubmission {
            id_terminal: 89,
            kind: "commodity",
            is_production: 0,
            prices: vec![UexSubmitPrice {
                id_commodity: 24,
                price_buy: Some(136),
                scu_buy: Some(529),
                status_buy: Some(1),
                ..Default::default()
            }],
            game_version: Some("4.10.3".into()),
            screenshot: "AAAA".into(),
            date_added: 100,
        };
        // The docs' example, with only the fields we send.
        assert_eq!(
            serde_json::to_value(&report).unwrap(),
            serde_json::json!({
                "id_terminal": 89, "type": "commodity", "is_production": 0,
                "prices": [{"id_commodity": 24, "price_buy": 136, "scu_buy": 529, "status_buy": 1}],
                "game_version": "4.10.3", "screenshot": "AAAA", "date_added": 100
            })
        );
        let ok: UexSubmitResult = parse_envelope(
            br#"{"status":"ok","data":{"ids_reports":["0"],"date_added":100,"username":"Pilot"}}"#,
        )
        .unwrap();
        assert_eq!(ok.username.as_deref(), Some("Pilot"));
        let dup = parse_envelope::<UexSubmitResult>(
            br#"{"status":"duplicated_report","message":"Agricium","data":null}"#,
        );
        assert!(matches!(dup, Err(UexError::Api { status, .. }) if status == "duplicated_report"));
    }

    #[test]
    fn parses_user_trades() {
        let list: Vec<UexUserTrade> = parse_envelope(
            br#"{"status":"ok","data":[{"id":5,"id_terminal":89,"id_commodity":24,
            "id_user_fleet":null,"operation":"buy","scu":10,"price":136.5,"date_added":100,
            "date_modified":120,"user_name":null,"commodity_name":null,"terminal_name":null,
            "extra":1}]}"#,
        )
        .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(
            (list[0].id, list[0].scu, list[0].date_modified),
            (5, 10, 120)
        );
        assert_eq!(list[0].price, 136.5);
        assert_eq!(list[0].operation.as_deref(), Some("buy"));
        // no_trades_found is an Api error here; the client turns it into an empty list.
        assert!(matches!(
            parse_envelope::<Vec<UexUserTrade>>(br#"{"status":"no_trades_found","data":null}"#),
            Err(UexError::Api { status, .. }) if status == "no_trades_found"
        ));
    }

    #[test]
    fn parses_user_trade_add_edit_and_remove_answers() {
        let added: UexUserTradeAdded =
            parse_envelope(br#"{"status":"ok","data":{"id_user_trade":77}}"#).unwrap();
        assert_eq!(added.id_user_trade, 77);
        assert!(parse_envelope_empty(br#"{"status":"ok","data":null}"#).is_ok());
        assert!(parse_envelope_empty(br#"{"status":"ok"}"#).is_ok());
        assert!(matches!(
            parse_envelope_empty(br#"{"status":"trade_not_found","data":null}"#),
            Err(UexError::Api { status, .. }) if status == "trade_not_found"
        ));
        assert!(matches!(
            parse_envelope_empty(br#"{"status":"requests_limit_reached"}"#),
            Err(UexError::RateLimited)
        ));
        let body = UexUserTradeIn {
            id: None,
            id_terminal: 1,
            id_commodity: 2,
            operation: "sell",
            scu: 3,
            price: 4.5,
            is_production: 1,
        };
        assert_eq!(
            serde_json::to_value(&body).unwrap(),
            serde_json::json!({"id_terminal":1,"id_commodity":2,"operation":"sell","scu":3,"price":4.5,"is_production":1})
        );
    }

    #[test]
    fn parses_game_versions() {
        let v: GameVersions = parse_envelope(&fixture("game_versions")).unwrap();
        assert_eq!(v.live, "4.10.3");
        assert_eq!(v.ptu, "5.0.0");
    }

    #[test]
    fn parses_terminals_and_keeps_commodity_ones() {
        let all: Vec<UexTerminal> = parse_envelope(&fixture("terminals")).unwrap();
        let levski = all.iter().find(|t| t.id == 778).unwrap();
        assert!(levski.is_commodity());
        assert_eq!(levski.name, "Levski");
        assert!(
            all.iter().any(|t| !t.is_commodity()),
            "fixture has an item shop too"
        );
    }

    #[test]
    fn parses_commodities_with_flags() {
        let c: Vec<UexCommodity> = parse_envelope(&fixture("commodities")).unwrap();
        let agri = c.iter().find(|c| c.code == "AGRI").unwrap();
        assert!(agri.is_available_live);
        assert!(!agri.is_raw);
    }

    #[test]
    fn parses_vehicles() {
        let v: Vec<UexVehicle> = parse_envelope(&fixture("vehicles")).unwrap();
        assert_eq!(v[0].name_full, "Origin 100i");
        assert_eq!(v[0].scu, 2.0);
    }

    #[test]
    fn parses_price_rows() {
        let p: Vec<UexPriceRow> = parse_envelope(&fixture("commodities_prices_all")).unwrap();
        assert!(p.iter().any(|r| r.price_buy > 0.0 && r.scu_buy > 0.0));
        assert!(p.iter().any(|r| r.price_sell > 0.0));
    }

    #[test]
    fn maps_error_statuses() {
        let denied = br#"{"status":"access_denied","http_code":403,"data":null,"message":"Invalid bearer token."}"#;
        match parse_envelope::<GameVersions>(denied) {
            Err(UexError::Api { status, message }) => {
                assert_eq!(status, "access_denied");
                assert_eq!(message, "Invalid bearer token.");
            }
            other => panic!("{other:?}"),
        }
        let limited = br#"{"status":"requests_limit_reached","http_code":429,"data":null}"#;
        assert!(matches!(
            parse_envelope::<GameVersions>(limited),
            Err(UexError::RateLimited)
        ));
        assert!(matches!(
            parse_envelope::<GameVersions>(b"<html>"),
            Err(UexError::Decode(_))
        ));
    }

    /// Live check against UEX; run with `cargo test -- --ignored` (needs network).
    #[tokio::test]
    #[ignore]
    async fn live_game_versions() {
        let c = UexClient::new(option_env!("UEX_APP_TOKEN").map(String::from));
        let v = c.game_versions().await.unwrap();
        assert!(!v.live.is_empty());
    }
}
