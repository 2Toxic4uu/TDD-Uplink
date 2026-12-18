//! Submissions: a reviewed Scan as a UEX `data_submit` price report.

use crate::scan::panel::Tab;
use crate::store::QueuedScan;
use crate::uex::UexError;
use crate::uex::types::{UexSubmission, UexSubmitPrice};

/// UEX takes reports dated within the last 30 days.
pub const MAX_AGE_S: i64 = 30 * 24 * 60 * 60;

/// Why a queued Scan can't be sent, before asking UEX.
pub fn not_sendable(scan: &QueuedScan, now: i64) -> Option<&'static str> {
    if scan.environment != "LIVE" {
        // shortcut: PTU needs the PTU version string and UEX may refuse PTU reports
        // (`ptu_reports_not_allowed`); add it when a player asks.
        return Some("PTU Submissions aren't supported yet.");
    }
    if now - scan.taken_at > MAX_AGE_S {
        return Some("The screenshot is older than 30 days; UEX doesn't take it.");
    }
    if scan.rows.is_empty() && scan.superseded > 0 {
        return Some("Every row here was read earlier in this Visit; discard this screenshot.");
    }
    if scan.rows.is_empty() {
        return Some("No row has both a commodity and a price.");
    }
    None
}

/// The reason line for a Scan the app stopped before asking UEX.
pub fn not_sent(reason: &str) -> String {
    format!("Not sent: {reason}")
}

/// The reason line for a failed call to UEX: who stopped the Scan, in plain words, and what
/// to do. Unknown UEX statuses show UEX's message as is.
pub fn uex_failure(e: &UexError) -> String {
    match e {
        UexError::Network(_) | UexError::RateLimited | UexError::Decode(_) => {
            not_sent(&e.to_string())
        }
        UexError::Http(code) => format!("UEX refused: it answered HTTP {code}; try again later."),
        UexError::Api { status, message } => {
            let said = match status.as_str() {
                "duplicated_report" => "UEX already has this report; nothing to do.",
                "ptu_reports_not_allowed" => "UEX doesn't take PTU reports; discard this Scan.",
                _ if message.is_empty() => status,
                _ => message,
            };
            format!("UEX refused: {said}")
        }
    }
}

/// The report for one Scan. `screenshot` is the image file as plain base64.
pub fn report(
    scan: &QueuedScan,
    screenshot: String,
    patch: Option<String>,
    is_production: bool,
) -> UexSubmission {
    let prices = scan
        .rows
        .iter()
        .map(|&(id_commodity, price, scu, level)| match scan.tab {
            Tab::Buy => UexSubmitPrice {
                id_commodity,
                price_buy: Some(price),
                scu_buy: scu,
                status_buy: level,
                ..Default::default()
            },
            Tab::Sell => UexSubmitPrice {
                id_commodity,
                price_sell: Some(price),
                scu_sell: scu,
                status_sell: level,
                ..Default::default()
            },
        })
        .collect();
    UexSubmission {
        id_terminal: scan.terminal_id,
        kind: "commodity",
        is_production: u8::from(is_production),
        prices,
        game_version: patch,
        screenshot,
        date_added: scan.taken_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::panel::Rect;
    use crate::scan::parse::Read;
    use crate::scan::watch::Environment;
    use crate::scan::{Observation, Scan};
    use crate::store::{ObservationEdit, Store, VISIT_GAP_S};

    fn obs(commodity: i64, price: u32) -> Observation {
        let sure = |value| {
            Some(Read {
                value,
                confidence: 1.0,
            })
        };
        Observation {
            name_read: String::new(),
            commodity_id: Some(commodity),
            name_match: 1.0,
            scu: sure(10),
            level: Some(Read {
                value: 4,
                confidence: 1.0,
            }),
            price: sure(price),
        }
    }

    fn scan(path: &str, taken_at: i64, tab: Option<Tab>, observations: Vec<Observation>) -> Scan {
        Scan {
            environment: Environment::Live,
            path: path.into(),
            taken_at,
            panel: Rect {
                x0: 0,
                y0: 0,
                x1: 1,
                y1: 1,
            },
            tab,
            inventory: Some("Levski".into()),
            terminal_id: Some(778),
            inventory_is_ship: false,
            observations,
        }
    }

    #[test]
    fn first_screenshot_wins_and_sent_scans_are_locked() {
        let mut s = Store::open_in_memory().unwrap();
        let old = s
            .insert_scan(&scan(
                "a.jpg",
                100,
                Some(Tab::Sell),
                vec![obs(1, 500), obs(2, 900)],
            ))
            .unwrap()
            .unwrap();
        let new = s
            .insert_scan(&scan("b.jpg", 200, Some(Tab::Sell), vec![obs(1, 510)]))
            .unwrap()
            .unwrap();
        // Same commodity on the other tab is other data: kept.
        let buy = s
            .insert_scan(&scan("c.jpg", 150, Some(Tab::Buy), vec![obs(1, 450)]))
            .unwrap()
            .unwrap();
        let no_tab = s
            .insert_scan(&scan("d.jpg", 300, None, vec![obs(3, 1)]))
            .unwrap()
            .unwrap();
        assert_eq!(s.queue_scans(&[old, new, buy, no_tab]).unwrap(), 3);

        // Oldest first: the first read wins, so the old Sell Scan keeps both rows.
        let first = s.next_queued().unwrap().unwrap();
        assert_eq!(first.id, old);
        assert_eq!(
            first.rows,
            vec![(1, 500, Some(10), Some(4)), (2, 900, Some(10), Some(4))]
        );
        let r = report(&first, "AAAA".into(), Some("4.5".into()), false);
        assert_eq!(
            (
                r.is_production,
                r.prices[0].price_sell,
                r.prices[0].price_buy
            ),
            (0, Some(500), None)
        );
        assert_eq!(not_sendable(&first, 200), None);
        assert_eq!(first.superseded, 0);
        assert!(not_sendable(&first, 100 + MAX_AGE_S + 1).is_some());

        // A queued Scan can't be edited.
        let edit = ObservationEdit {
            commodity_id: Some(9),
            scu: None,
            level: None,
            price: Some(1),
        };
        s.edit_observation(old, 1, &edit).unwrap();
        assert_eq!(s.observations(old).unwrap()[1].commodity_id, Some(2));

        s.finish_sending(old, Ok(()), 400).unwrap();
        s.finish_sending(buy, Err("duplicated_report"), 400)
            .unwrap();
        let next = s.next_queued().unwrap().unwrap();
        assert_eq!((next.id, next.tab), (new, Tab::Sell));
        assert_eq!((next.rows.len(), next.superseded), (0, 1)); // commodity 1 was read first in a.jpg
        assert_eq!(report(&next, String::new(), None, true).is_production, 1);

        let states: Vec<_> = s
            .scans()
            .unwrap()
            .into_iter()
            .map(|x| (x.id, x.send_state, x.send_error))
            .collect();
        assert!(states.contains(&(old, Some("sent".into()), None)));
        assert!(states.contains(&(buy, Some("failed".into()), Some("duplicated_report".into()))));
        assert!(states.contains(&(no_tab, None, None)));
        // A failed Scan can be queued again.
        assert_eq!(s.queue_scans(&[buy, old]).unwrap(), 1);
    }

    #[test]
    fn reason_lines_say_who_stopped_the_scan() {
        let api = |status: &str, message: &str| UexError::Api {
            status: status.into(),
            message: message.into(),
        };
        assert_eq!(
            uex_failure(&api("duplicated_report", "Agricium")),
            "UEX refused: UEX already has this report; nothing to do."
        );
        assert!(uex_failure(&api("ptu_reports_not_allowed", "")).starts_with("UEX refused: "));
        assert_eq!(
            uex_failure(&api("something_new", "Try later")),
            "UEX refused: Try later"
        );
        assert_eq!(
            uex_failure(&api("something_new", "")),
            "UEX refused: something_new"
        );
        assert!(uex_failure(&UexError::Http(500)).starts_with("UEX refused: "));
        assert!(uex_failure(&UexError::Network("down".into())).starts_with("Not sent: "));
        assert_eq!(not_sent("Nope."), "Not sent: Nope.");
    }

    #[test]
    fn out_of_stock_rows_with_a_price_are_sent_and_a_covered_scan_says_why() {
        let mut s = Store::open_in_memory().unwrap();
        let out_of_stock = |commodity, price| Observation {
            scu: Some(Read {
                value: 0,
                confidence: 1.0,
            }),
            level: Some(Read {
                value: 1,
                confidence: 1.0,
            }),
            ..obs(commodity, price)
        };
        let rows = || vec![out_of_stock(1, 500), out_of_stock(2, 900)];
        let old = s
            .insert_scan(&scan("a.jpg", 100, Some(Tab::Sell), rows()))
            .unwrap()
            .unwrap();
        let new = s
            .insert_scan(&scan("b.jpg", 200, Some(Tab::Sell), rows()))
            .unwrap()
            .unwrap();
        s.queue_scans(&[old, new]).unwrap();

        // The first read wins: the old Scan is sent, the new one only repeats it.
        let sent = s.next_queued().unwrap().unwrap();
        assert_eq!(sent.id, old);
        assert_eq!(
            sent.rows,
            vec![(1, 500, Some(0), Some(1)), (2, 900, Some(0), Some(1))]
        );
        assert_eq!(not_sendable(&sent, 200), None);
        s.finish_sending(old, Ok(()), 300).unwrap();

        let covered = s.next_queued().unwrap().unwrap();
        assert_eq!(
            (covered.id, covered.rows.len(), covered.superseded),
            (new, 0, 2)
        );
        assert!(
            not_sendable(&covered, 200)
                .unwrap()
                .starts_with("Every row here was read earlier")
        );
    }

    #[test]
    fn a_scan_without_terminal_takes_the_one_before_until_confirmed() {
        let mut s = Store::open_in_memory().unwrap();
        let without = |path: &str, taken_at: i64, env: Environment| Scan {
            environment: env,
            terminal_id: None,
            inventory_is_ship: true,
            ..scan(path, taken_at, Some(Tab::Sell), vec![obs(1, 500)])
        };
        let read = s
            .insert_scan(&scan("a.jpg", 100, Some(Tab::Sell), vec![obs(1, 500)]))
            .unwrap()
            .unwrap();
        let ship = s
            .insert_scan(&without("b.jpg", 200, Environment::Live))
            .unwrap()
            .unwrap();
        // The Scan before may itself be guessed: a row of ship Scans stays one Visit.
        let chained = s
            .insert_scan(&without("c.jpg", 300, Environment::Live))
            .unwrap()
            .unwrap();
        let ptu = s
            .insert_scan(&without("d.jpg", 310, Environment::Ptu))
            .unwrap()
            .unwrap();
        let late = s
            .insert_scan(&without("e.jpg", 310 + VISIT_GAP_S + 1, Environment::Live))
            .unwrap()
            .unwrap();
        let terminal = |s: &Store, id| {
            let x = s.scans().unwrap().into_iter().find(|x| x.id == id).unwrap();
            (x.terminal_id, x.terminal_guessed, x.inventory_is_ship)
        };
        assert_eq!(terminal(&s, read), (Some(778), false, false));
        assert_eq!(terminal(&s, ship), (Some(778), true, true));
        assert_eq!(terminal(&s, chained), (Some(778), true, true));
        assert_eq!(terminal(&s, ptu), (None, false, true));
        assert_eq!(terminal(&s, late), (None, false, true));

        // Unconfirmed: not sent, and changing only the tab keeps it unconfirmed.
        assert_eq!(s.queue_scans(&[ship, chained]).unwrap(), 0);
        s.edit_scan(ship, Some(778), Some(Tab::Buy)).unwrap();
        assert_eq!(terminal(&s, ship), (Some(778), true, false));

        // Confirming settles it; picking another Terminal does too.
        s.confirm_terminals(&[ship]).unwrap();
        assert_eq!(terminal(&s, ship), (Some(778), false, false));
        s.edit_scan(chained, Some(786), Some(Tab::Sell)).unwrap();
        assert_eq!(terminal(&s, chained), (Some(786), false, false));
        assert_eq!(s.queue_scans(&[ship, chained]).unwrap(), 2);
    }
}
