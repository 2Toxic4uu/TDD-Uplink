//! One screenshot to one Scan: find the Shop Inventory panel, read it at full
//! resolution, then match what was read against the cached UEX data.

use image::RgbImage;

use super::ocr::{Ocr, OcrError};
use super::panel::{Located, Rect, Tab, locate};
use super::parse::{Level, Read, pick_price};
use super::rows::{ScanRow, match_name, near_names, read_rows};
use super::watch::Environment;
use crate::store::{Result, Store};

/// A Scan as saved: what the panel showed, matched to UEX ids where possible.
/// Anything unmatched stays `None` for the player to fix in review.
#[derive(Debug, Clone, PartialEq)]
pub struct Scan {
    pub environment: Environment,
    pub path: String,
    /// When the screenshot was taken (file time), Unix seconds.
    pub taken_at: i64,
    pub panel: Rect,
    pub tab: Option<Tab>,
    /// Raw text from the "YOUR INVENTORIES" box.
    pub inventory: Option<String>,
    pub terminal_id: Option<i64>,
    /// The inventory box shows a ship (picked for auto-unloading), not the station.
    pub inventory_is_ship: bool,
    pub observations: Vec<Observation>,
}

/// One commodity row of a Scan.
#[derive(Debug, Clone, PartialEq)]
pub struct Observation {
    pub name_read: String,
    pub commodity_id: Option<i64>,
    /// Name similarity 0-1 of the matched commodity (0 when unmatched).
    pub name_match: f32,
    pub scu: Option<Read<u32>>,
    pub level: Option<Read<Level>>,
    pub price: Option<Read<u32>>,
}

/// Within this factor of the Reported Price, a price reading counts as confirmed: the
/// misreads that matter (lost ¤ sign, stray leading digit) are 10x off.
const AGREES_WITHIN: f64 = 1.25;
const AGREED_CONFIDENCE: f32 = 0.9;

fn agrees(price: u32, reference: f64) -> bool {
    reference > 0.0
        && (1.0 / AGREES_WITHIN..=AGREES_WITHIN).contains(&(f64::from(price) / reference))
}

fn agree_with(mut price: Read<u32>, reference: Option<f64>) -> Read<u32> {
    if reference.is_some_and(|r| agrees(price.value, r)) {
        price.confidence = price.confidence.max(AGREED_CONFIDENCE);
    }
    price
}

/// A name settled by price, not read well enough: kept under the 0.9 that flags a name
/// (`FLAGGED` in store.rs) so the player confirms it.
const SETTLED_BY_PRICE_MAX: f32 = 0.89;

/// Finds and reads the panel; `None` if the screenshot shows no Shop Inventory.
pub fn read_screenshot(
    ocr: &dyn Ocr,
    shot: &RgbImage,
) -> std::result::Result<Option<(Located, Vec<ScanRow>)>, OcrError> {
    let Some((located, boxes)) = locate(ocr, shot)? else {
        return Ok(None);
    };
    Ok(Some((located, read_rows(&boxes))))
}

/// Matches a read panel against the cache: commodities by name, the Terminal by the
/// inventory box, and each price against the latest Reported Price.
pub fn resolve(
    store: &Store,
    environment: Environment,
    path: String,
    taken_at: i64,
    located: Located,
    rows: Vec<ScanRow>,
) -> Result<Scan> {
    let commodities: Vec<(i64, String)> = store
        .commodities()?
        .into_iter()
        .map(|c| (c.id, c.name))
        .collect();
    let mut matched: Vec<Option<(i64, f32)>> = rows
        .iter()
        .map(|r| match_name(&r.name, &commodities))
        .collect();
    let tab = located.tab;

    let (terminal_id, inventory_is_ship) = match &located.inventory {
        None => (None, false),
        Some(text) => {
            let terminals = store.terminals()?;
            let names: Vec<(usize, String)> = terminals
                .iter()
                .enumerate()
                .map(|(i, t)| (i, t.name.clone()))
                .collect();
            let terminal = match_name(text, &names);
            let ship = match_name(text, &store.vehicle_names()?);
            if ship.is_some_and(|s| terminal.is_none_or(|t| s.1 > t.1)) {
                (None, true)
            } else if let Some((i, _)) = terminal {
                // A location can have several commodity Terminals with the same shown name
                // (Levski: "commodity" and "commodity_raw"): take the one that trades most
                // of the commodities on screen.
                let name = &terminals[i].name;
                let mut best = (terminals[i].id, 0);
                for t in terminals.iter().filter(|t| &t.name == name) {
                    let mut n = 0;
                    for (c, _) in matched.iter().flatten() {
                        n += usize::from(store.is_reported_at(t.id, *c, tab)?);
                    }
                    if n > best.1 {
                        best = (t.id, n);
                    }
                }
                (Some(best.0), false)
            } else {
                (None, false)
            }
        }
    };

    // A doubtful name (a tie, or just under the minimum) is the one near name whose Reported
    // Price at this Terminal and tab agrees with a price read on the row; none or several: no
    // match. Never the all-Terminals average: too loose to tell names apart.
    if let (Some(t), Some(_)) = (terminal_id, tab) {
        for (row, m) in rows.iter().zip(matched.iter_mut()) {
            if m.is_some() {
                continue;
            }
            let mut agreeing = Vec::new();
            for (c, score) in near_names(&row.name, &commodities) {
                if let Some(p) = store.terminal_price(t, c, tab)?
                    && row.prices.iter().any(|r| agrees(r.value, p))
                {
                    agreeing.push((c, score.min(SETTLED_BY_PRICE_MAX)));
                }
            }
            if let [one] = agreeing[..] {
                *m = Some(one);
            }
        }
    }

    let mut observations = Vec::with_capacity(rows.len());
    for (row, m) in rows.into_iter().zip(matched) {
        let reference = match m {
            Some((c, _)) => store.reported_price(terminal_id, c, tab)?,
            None => None,
        };
        observations.push(Observation {
            commodity_id: m.map(|(c, _)| c),
            name_match: m.map_or(0.0, |(_, s)| s),
            scu: row.scu,
            level: row.level,
            price: pick_price(&row.prices, reference.map(|p| p.round() as u32))
                .map(|p| agree_with(p, reference)),
            name_read: row.name,
        });
    }

    Ok(Scan {
        environment,
        path,
        taken_at,
        panel: located.panel,
        tab,
        inventory: located.inventory,
        terminal_id,
        inventory_is_ship,
        observations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uex::types::{UexCommodity, UexPriceRow, UexTerminal, UexVehicle};
    use serde_json::{from_value, json};

    /// Levski has two Terminals with the same shown name; only the raw one buys Quantainium.
    fn levski() -> Vec<UexTerminal> {
        from_value(json!([
            {"id": 778, "name": "Levski", "displayname": "Levski", "type": "commodity",
             "star_system_name": "Nyx", "planet_name": null, "moon_name": null,
             "space_station_name": null, "city_name": "Levski", "outpost_name": null},
            {"id": 786, "name": "Refinery Ore Sales - Levski", "displayname": "Levski",
             "type": "commodity_raw", "star_system_name": "Nyx", "planet_name": null,
             "moon_name": null, "space_station_name": null, "city_name": "Levski",
             "outpost_name": null}
        ]))
        .unwrap()
    }

    fn store() -> Store {
        let mut s = Store::open_in_memory().unwrap();
        let terminals = levski();
        let commodities: Vec<UexCommodity> = from_value(json!([
            {"id": 1, "name": "Agricium", "code": "AGRI"},
            {"id": 2, "name": "Quantainium", "code": "QUAN"}
        ]))
        .unwrap();
        let vehicles: Vec<UexVehicle> = from_value(json!([
            {"id": 9, "name": "Hercules Starlifter C2", "name_full": "Crusader C2 Hercules Starlifter"}
        ]))
        .unwrap();
        let prices: Vec<UexPriceRow> = from_value(json!([
            {"id_terminal": 778, "id_commodity": 1, "price_sell": 2500.0},
            {"id_terminal": 786, "id_commodity": 2, "price_sell": 21000.0},
            {"id_terminal": 100, "id_commodity": 2, "price_sell": 23000.0}
        ]))
        .unwrap();
        s.replace_static("4.5", &terminals, &commodities, &vehicles, 1)
            .unwrap();
        s.replace_prices(&prices, 1).unwrap();
        s
    }

    fn located(tab: Option<Tab>, inventory: &str) -> Located {
        Located {
            panel: Rect {
                x0: 1,
                y0: 2,
                x1: 30,
                y1: 40,
            },
            tab,
            inventory: Some(inventory.into()),
        }
    }

    fn row(name: &str, prices: &[u32]) -> ScanRow {
        ScanRow {
            name: name.into(),
            scu: Some(Read {
                value: 12,
                confidence: 1.0,
            }),
            level: None,
            prices: prices
                .iter()
                .map(|&value| Read {
                    value,
                    confidence: 0.5,
                })
                .collect(),
        }
    }

    fn scan(s: &Store, l: Located, rows: Vec<ScanRow>) -> Scan {
        resolve(s, Environment::Live, "shot.jpg".into(), 5, l, rows).unwrap()
    }

    #[test]
    fn picks_the_terminal_that_trades_what_is_on_screen() {
        let s = store();
        // "821000": the ¤ sign read as an 8; the Reported Price says ¤21,000.
        let sc = scan(
            &s,
            located(Some(Tab::Sell), "LEVSKI"),
            vec![row("Quantanium", &[821000, 21000])],
        );
        assert_eq!(sc.terminal_id, Some(786));
        assert!(!sc.inventory_is_ship);
        let o = &sc.observations[0];
        assert_eq!(o.commodity_id, Some(2));
        assert_eq!(o.price.unwrap().value, 21000);
        assert_eq!(
            o.price.unwrap().confidence,
            AGREED_CONFIDENCE,
            "matches the Reported Price"
        );
    }

    #[test]
    fn a_row_without_a_name_stays_unmatched_with_its_numbers() {
        // "Tin" read as "in" (#97): the player picks the commodity, SCU and price stay.
        let s = store();
        let sc = scan(
            &s,
            located(Some(Tab::Sell), "LEVSKI"),
            vec![row("", &[2500])],
        );
        let o = &sc.observations[0];
        assert_eq!((o.commodity_id, o.name_match), (None, 0.0));
        assert_eq!(o.scu.unwrap().value, 12);
        assert_eq!(o.price.unwrap().value, 2500);
    }

    #[test]
    fn a_ship_in_the_inventory_box_leaves_the_terminal_open() {
        let s = store();
        let sc = scan(
            &s,
            located(Some(Tab::Sell), "CRUSADER C2 HERCULES STARLIFTER"),
            vec![row("Quantainium", &[821000, 21000])],
        );
        assert_eq!((sc.terminal_id, sc.inventory_is_ship), (None, true));
        // Without a Terminal the average Reported Price still rules out the stray digit.
        assert_eq!(sc.observations[0].price.unwrap().value, 21000);
    }

    #[test]
    fn signed_price_below_100_confirmed_by_reported_price_lifts_confidence() {
        let mut s = store();
        // A really cheap item (¤9, like plain Ship Ammunition): parse_price gives a
        // signed price under 100 only 0.5, and the agreeing Reported Price lifts it.
        let commodities: Vec<UexCommodity> = from_value(json!([
            {"id": 99, "name": "Cheap Ore", "code": "CORE"}
        ]))
        .unwrap();
        let prices: Vec<UexPriceRow> = from_value(json!([
            {"id_terminal": 778, "id_commodity": 99, "price_sell": 9.0}
        ]))
        .unwrap();
        s.replace_static("4.5", &[], &commodities, &[], 1).unwrap();
        s.replace_prices(&prices, 1).unwrap();

        let sc = scan(
            &s,
            located(Some(Tab::Sell), "LEVSKI"),
            vec![row("Cheap Ore", &[9])], // row() reads prices at confidence 0.5
        );
        let o = &sc.observations[0];
        assert_eq!(o.commodity_id, Some(99));
        let price = o.price.unwrap();
        assert_eq!(price.value, 9);
        assert!(
            price.confidence >= 0.9,
            "agree_with should lift confidence to AGREED_CONFIDENCE (0.9): got {:?}",
            price.confidence
        );
    }

    #[test]
    fn unknown_names_stay_unmatched() {
        let s = store();
        let sc = scan(
            &s,
            located(None, "SOMEWHERE ELSE"),
            vec![row("Widgets", &[700])],
        );
        assert_eq!((sc.terminal_id, sc.inventory_is_ship), (None, false));
        let o = &sc.observations[0];
        assert_eq!((o.commodity_id, o.name_match), (None, 0.0));
        assert_eq!(o.price.unwrap().value, 700);
        assert_eq!(o.price.unwrap().confidence, 0.5, "nothing to confirm it");
    }

    #[test]
    fn the_terminals_price_settles_a_doubtful_name() {
        let mut s = store();
        let commodities: Vec<UexCommodity> = from_value(json!([
            {"id": 10, "name": "Taranite", "code": "TARA"},
            {"id": 11, "name": "Laranite", "code": "LARA"},
            {"id": 12, "name": "Caranite", "code": "CARA"},
            {"id": 13, "name": "Pitambu", "code": "PITA"}
        ]))
        .unwrap();
        // Levski (778) reports Laranite and Taranite; Caranite isn't traded there.
        let mut prices: Vec<UexPriceRow> = from_value(json!([
            {"id_terminal": 778, "id_commodity": 10, "price_sell": 22000.0},
            {"id_terminal": 778, "id_commodity": 11, "price_sell": 8700.0},
            {"id_terminal": 778, "id_commodity": 13, "price_sell": 53000.0},
            {"id_terminal": 100, "id_commodity": 12, "price_sell": 8700.0}
        ]))
        .unwrap();
        s.replace_static("4.5", &levski(), &commodities, &[], 1)
            .unwrap();
        s.replace_prices(&prices, 1).unwrap();
        let rows = || vec![row("aranite", &[8700]), row("Pitambu ENE", &[53000])];

        let sc = scan(&s, located(Some(Tab::Sell), "LEVSKI"), rows());
        let found: Vec<_> = sc.observations.iter().map(|o| o.commodity_id).collect();
        assert_eq!(found, [Some(11), Some(13)]);
        // Settled by price, not by name: still flagged for the player.
        let scores: Vec<_> = sc.observations.iter().map(|o| o.name_match).collect();
        assert_eq!(scores, [0.875, 0.7]);
        assert_eq!(
            sc.observations[0].price.unwrap().confidence,
            AGREED_CONFIDENCE
        );

        // No Terminal, or no tab: nothing to settle it.
        for l in [
            located(Some(Tab::Sell), "SOMEWHERE ELSE"),
            located(None, "LEVSKI"),
        ] {
            let sc = scan(&s, l, rows());
            assert!(sc.observations.iter().all(|o| o.commodity_id.is_none()));
        }

        // Two near names agree: unmatched.
        prices.push(
            from_value(json!({"id_terminal": 778, "id_commodity": 12, "price_sell": 8800.0}))
                .unwrap(),
        );
        s.replace_prices(&prices, 1).unwrap();
        let sc = scan(&s, located(Some(Tab::Sell), "LEVSKI"), rows());
        assert_eq!(sc.observations[0].commodity_id, None);
    }

    #[test]
    fn a_screenshot_is_saved_once() {
        let mut s = store();
        let sc = scan(
            &s,
            located(Some(Tab::Sell), "Levski"),
            vec![row("Agricium", &[2500])],
        );
        assert!(s.insert_scan(&sc).unwrap().is_some());
        assert_eq!(s.insert_scan(&sc).unwrap(), None);
    }

    #[test]
    fn review_edits_clear_the_flags() {
        use crate::store::ObservationEdit;
        let mut s = store();
        let sc = scan(
            &s,
            located(None, "CRUSADER C2 HERCULES STARLIFTER"),
            vec![row("Agricium", &[2500]), row("Widgets", &[700])],
        );
        let id = s.insert_scan(&sc).unwrap().unwrap();
        let list = s.scans().unwrap();
        assert_eq!(
            (list[0].rows, list[0].flagged, list[0].inventory_is_ship),
            (2, 2, true)
        );

        s.edit_scan(id, Some(778), Some(Tab::Sell)).unwrap();
        let edit = ObservationEdit {
            commodity_id: Some(1),
            scu: Some(12),
            level: Some(4),
            price: Some(2500),
        };
        s.edit_observation(id, 0, &edit).unwrap();
        let list = s.scans().unwrap();
        assert_eq!(list[0].terminal_id, Some(778));
        assert_eq!(list[0].tab.as_deref(), Some("sell"));
        assert!(!list[0].inventory_is_ship);
        assert_eq!(list[0].flagged, 1);
        let rows = s.observations(id).unwrap();
        assert!(!rows[0].flagged && rows[1].flagged);
        assert_eq!(rows[0].level, Some(4));

        // A row added by hand is kept, marked, and counts as sendable.
        let add = ObservationEdit {
            commodity_id: Some(1),
            scu: Some(5),
            level: Some(3),
            price: Some(900),
        };
        assert!(s.add_observation(id, &add).unwrap());
        let rows = s.observations(id).unwrap();
        assert_eq!(rows.len(), 3);
        assert!(rows[2].by_hand && !rows[2].flagged && !rows[0].by_hand);
        assert_eq!((rows[2].position, rows[2].price), (2, Some(900)));
        let bad = ObservationEdit {
            commodity_id: Some(-1),
            ..add
        };
        assert!(!s.add_observation(id, &bad).unwrap());

        s.discard_scan(id).unwrap();
        assert!(s.scans().unwrap().is_empty() && s.observations(id).unwrap().is_empty());
    }
}
