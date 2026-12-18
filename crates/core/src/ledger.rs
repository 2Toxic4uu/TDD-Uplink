//! Runs, Sessions and Profit, worked out from the Trades every time (nothing is stored but
//! the player's split and merge marks), so an edited or deleted Trade can never leave a
//! stale Run behind.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::store::{Trade, TradeKind};

/// Default break that starts a new Session; the Settings value wins.
pub const SESSION_GAP_S: i64 = 2 * 3600;

/// The player's correction of where Runs begin, stored on a Trade.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunMark {
    /// This Trade starts a new Run; cargo still in the hold moves over at its Buy cost.
    Split,
    /// The Run this Trade would start continues the Ship's Run before it.
    Merge,
}

impl RunMark {
    pub fn db(self) -> &'static str {
        match self {
            Self::Split => "split",
            Self::Merge => "merge",
        }
    }
    pub fn from_db(s: &str) -> Option<Self> {
        match s {
            "split" => Some(Self::Split),
            "merge" => Some(Self::Merge),
            _ => None,
        }
    }
}

/// Cargo in a hold: SCU and what was paid for it.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    pub commodity_id: i64,
    pub scu: u32,
    pub cost: f64,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub ship_id: i64,
    pub environment: String,
    /// In time order.
    pub trade_ids: Vec<i64>,
    pub started_at: i64,
    pub ended_at: i64,
    /// The hold isn't empty yet.
    pub open: bool,
    /// What's still in the hold (empty once closed).
    pub hold: Vec<Held>,
    /// Money from Sells, less their cargo auto-load fees.
    pub revenue: f64,
    /// What the SCU sold or written off cost, at the average Buy Price in the Run (Buy fees
    /// are part of what was paid).
    pub cost: f64,
    /// Of `cost`, what Write-offs lost.
    pub written_off: f64,
    /// `revenue - cost`, only once the Run is closed.
    pub profit: Option<f64>,
    /// SCU sold beyond what the hold had (counted at zero cost).
    pub sold_without_buy: u32,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub started_at: i64,
    pub ended_at: i64,
    /// Newest first.
    pub runs: Vec<Run>,
    /// Profit of its closed Runs.
    pub profit: f64,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Ledger {
    /// Newest first.
    pub sessions: Vec<Session>,
    /// Trades without a Ship (removed Ship, or imported from UEX), newest first.
    pub unassigned: Vec<i64>,
    /// Imported Trades the player kept as history, outside Runs and Profit; newest first.
    pub history: Vec<i64>,
}

/// A Trade with the player's mark on it, if any.
type Marked<'a> = (&'a Trade, Option<RunMark>);

/// One open Run while walking a Ship's Trades.
struct Working {
    run: Run,
    hold: BTreeMap<i64, (u32, f64)>,
}

impl Working {
    fn new(t: &Trade, ship_id: i64, hold: BTreeMap<i64, (u32, f64)>) -> Self {
        Self {
            run: Run {
                ship_id,
                environment: t.environment.clone(),
                trade_ids: Vec::new(),
                started_at: t.traded_at,
                ended_at: t.traded_at,
                open: true,
                hold: Vec::new(),
                revenue: 0.0,
                cost: 0.0,
                written_off: 0.0,
                profit: None,
                sold_without_buy: 0,
            },
            hold,
        }
    }

    /// Takes up to `scu` of a commodity out of the hold; returns (taken, its cost).
    fn take(&mut self, commodity_id: i64, scu: u32) -> (u32, f64) {
        let Some((held, cost)) = self.hold.get_mut(&commodity_id) else {
            return (0, 0.0);
        };
        let taken = scu.min(*held);
        // Average cost: what's left keeps the same price per SCU.
        let part = *cost * f64::from(taken) / f64::from(*held);
        *held -= taken;
        *cost -= part;
        if *held == 0 {
            self.hold.remove(&commodity_id);
        }
        (taken, part)
    }

    fn apply(&mut self, t: &Trade) {
        self.run.trade_ids.push(t.id);
        self.run.ended_at = t.traded_at;
        match t.kind {
            TradeKind::Buy => {
                let e = self.hold.entry(t.commodity_id).or_insert((0, 0.0));
                e.0 += t.scu;
                e.1 += f64::from(t.scu) * t.price.unwrap_or(0.0) + f64::from(t.fee.unwrap_or(0));
            }
            TradeKind::Sell => {
                let (taken, cost) = self.take(t.commodity_id, t.scu);
                self.run.revenue +=
                    f64::from(t.scu) * t.price.unwrap_or(0.0) - f64::from(t.fee.unwrap_or(0));
                self.run.cost += cost;
                self.run.sold_without_buy += t.scu - taken;
            }
            TradeKind::WriteOff => {
                // At most what the hold had at that time; the rest has nothing to lose.
                let (_, cost) = self.take(t.commodity_id, t.scu);
                self.run.cost += cost;
                self.run.written_off += cost;
            }
        }
    }

    fn finish(mut self) -> (Run, BTreeMap<i64, (u32, f64)>) {
        self.run.open = !self.hold.is_empty();
        self.run.profit = (!self.run.open).then_some(self.run.revenue - self.run.cost);
        self.run.hold = self
            .hold
            .iter()
            .map(|(&commodity_id, &(scu, cost))| Held {
                commodity_id,
                scu,
                cost,
            })
            .collect();
        (self.run, self.hold)
    }
}

/// Works out the Runs of one Ship in one Environment; `trades` in time order.
fn runs_of(ship_id: i64, trades: &[Marked]) -> Vec<Run> {
    let mut done: Vec<Run> = Vec::new();
    let mut open: Option<Working> = None;
    for &(t, mark) in trades {
        if mark == Some(RunMark::Split)
            && let Some(mut w) = open.take()
        {
            // The cargo moves on, so the Run before closes with an empty hold.
            let carried = std::mem::take(&mut w.hold);
            done.push(w.finish().0);
            open = Some(Working::new(t, ship_id, carried));
        }
        let mut w = match open.take() {
            Some(w) => w,
            None if mark == Some(RunMark::Merge) && !done.is_empty() => {
                // Reopen the Run before; its hold is empty, or it would still be open.
                let mut w = Working::new(t, ship_id, BTreeMap::new());
                w.run = done.pop().expect("checked non-empty");
                w.run.profit = None;
                w
            }
            None => Working::new(t, ship_id, BTreeMap::new()),
        };
        w.apply(t);
        if w.hold.is_empty() {
            done.push(w.finish().0);
        } else {
            open = Some(w);
        }
    }
    if let Some(w) = open {
        done.push(w.finish().0);
    }
    done
}

/// Works out every Run and Session. `trades` in any order; `marks` by Trade id.
pub fn work_out(trades: &[Trade], marks: &BTreeMap<i64, RunMark>, gap_s: i64) -> Ledger {
    let mut sorted: Vec<&Trade> = trades.iter().collect();
    sorted.sort_by_key(|t| (t.traded_at, t.id));

    let mut by_ship: BTreeMap<(i64, &str), Vec<Marked>> = BTreeMap::new();
    let mut unassigned = Vec::new();
    let mut history = Vec::new();
    for t in &sorted {
        if t.history {
            history.push(t.id);
            continue;
        }
        match t.ship_id {
            Some(ship) => by_ship
                .entry((ship, t.environment.as_str()))
                .or_default()
                .push((t, marks.get(&t.id).copied())),
            None => unassigned.push(t.id),
        }
    }
    unassigned.reverse();
    history.reverse();

    // Session boundaries over every assigned Trade, all Ships together.
    let mut sessions: Vec<Session> = Vec::new();
    for t in sorted.iter().filter(|t| t.ship_id.is_some() && !t.history) {
        match sessions.last_mut() {
            Some(s) if t.traded_at - s.ended_at <= gap_s => s.ended_at = t.traded_at,
            _ => sessions.push(Session {
                started_at: t.traded_at,
                ended_at: t.traded_at,
                runs: Vec::new(),
                profit: 0.0,
            }),
        }
    }

    for ((ship, _), trades) in &by_ship {
        for run in runs_of(*ship, trades) {
            // The Session of the Run's first Trade: the last one starting at or before it.
            let i = sessions
                .iter()
                .rposition(|s| s.started_at <= run.started_at)
                .unwrap_or(0);
            sessions[i].profit += run.profit.unwrap_or(0.0);
            sessions[i].runs.push(run);
        }
    }
    for s in &mut sessions {
        s.runs
            .sort_by_key(|r| std::cmp::Reverse((r.started_at, r.trade_ids[0])));
    }
    sessions.reverse();
    Ledger {
        sessions,
        unassigned,
        history,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIP: i64 = 1;

    fn trade(id: i64, at: i64, kind: TradeKind, commodity: i64, scu: u32, price: f64) -> Trade {
        Trade {
            id,
            ship_id: Some(SHIP),
            terminal_id: (kind != TradeKind::WriteOff).then_some(10),
            commodity_id: commodity,
            kind,
            scu,
            price: (kind != TradeKind::WriteOff).then_some(price),
            fee: None,
            traded_at: at,
            environment: "LIVE".into(),
            patch: None,
            share: None,
            share_error: None,
            history: false,
            uex_id: None,
            run_mark: None,
        }
    }
    use TradeKind::{Buy, Sell, WriteOff};

    fn ledger(trades: &[Trade]) -> Ledger {
        work_out(trades, &BTreeMap::new(), SESSION_GAP_S)
    }
    fn runs(l: &Ledger) -> Vec<&Run> {
        let mut r: Vec<&Run> = l.sessions.iter().flat_map(|s| &s.runs).collect();
        r.sort_by_key(|r| r.started_at);
        r
    }

    #[test]
    fn a_run_goes_from_the_first_buy_until_the_hold_is_empty() {
        let l = ledger(&[
            trade(1, 100, Buy, 7, 100, 10.0),
            trade(2, 200, Buy, 8, 50, 20.0),
            trade(3, 300, Sell, 7, 100, 15.0),
            trade(4, 400, Sell, 8, 50, 30.0),
            trade(5, 500, Buy, 7, 10, 10.0),
        ]);
        let r = runs(&l);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].trade_ids, vec![1, 2, 3, 4]);
        assert!(!r[0].open);
        // 100×15 + 50×30 − (100×10 + 50×20)
        assert_eq!(r[0].profit, Some(1000.0));
        assert!(r[1].open);
        assert_eq!(r[1].profit, None, "an open Run has no Profit yet");
        assert_eq!(
            r[1].hold,
            vec![Held {
                commodity_id: 7,
                scu: 10,
                cost: 100.0
            }]
        );
    }

    #[test]
    fn write_offs_count_at_the_average_buy_price_of_the_run() {
        let l = ledger(&[
            trade(1, 100, Buy, 7, 100, 10.0),
            trade(2, 200, Buy, 7, 100, 20.0),
            trade(3, 300, WriteOff, 7, 50, 0.0),
            trade(4, 400, Sell, 7, 150, 30.0),
        ]);
        let r = runs(&l);
        assert_eq!(r.len(), 1);
        // Average Buy Price 15: the Write-off costs 750, the Sell's 150 SCU cost 2,250.
        assert_eq!(r[0].written_off, 750.0);
        assert_eq!(r[0].profit, Some(150.0 * 30.0 - 3000.0));
    }

    #[test]
    fn fees_lower_profit_and_a_write_off_carries_its_share_of_the_buy_fee() {
        let mut buy = trade(1, 100, Buy, 7, 100, 10.0);
        buy.fee = Some(1000);
        let mut sell = trade(3, 300, Sell, 7, 50, 30.0);
        sell.fee = Some(200);
        let r = ledger(&[buy.clone(), trade(2, 200, WriteOff, 7, 50, 0.0), sell]);
        let r = runs(&r);
        // Held cost 1000 + 1000 fee: 50 SCU written off cost 1000, the Sell's 50 SCU cost 1000.
        assert_eq!(r[0].written_off, 1000.0);
        assert_eq!(r[0].profit, Some(1500.0 - 200.0 - 2000.0));
        let no_fee = ledger(&[
            trade(1, 100, Buy, 7, 100, 10.0),
            trade(2, 200, Sell, 7, 100, 30.0),
        ]);
        let fee = ledger(&[buy, trade(2, 200, Sell, 7, 100, 30.0)]);
        assert_eq!(runs(&no_fee)[0].profit, Some(2000.0));
        assert_eq!(runs(&fee)[0].profit, Some(1000.0));
    }

    #[test]
    fn a_write_off_is_capped_at_the_hold_at_its_time() {
        // Written off before the second Buy: only the 10 SCU held then can be lost.
        let l = ledger(&[
            trade(1, 100, Buy, 7, 10, 10.0),
            trade(2, 200, WriteOff, 7, 50, 0.0),
            trade(3, 300, Buy, 7, 40, 10.0),
            trade(4, 400, Sell, 7, 40, 20.0),
        ]);
        let r = runs(&l);
        assert_eq!(r.len(), 2, "the Write-off emptied the hold: {r:#?}");
        assert_eq!(r[0].written_off, 100.0);
        assert_eq!(r[0].profit, Some(-100.0));
        assert_eq!(r[1].profit, Some(400.0));
    }

    #[test]
    fn a_sell_beyond_the_hold_is_flagged_and_counted_at_zero_cost() {
        let l = ledger(&[
            trade(1, 100, Buy, 7, 10, 10.0),
            trade(2, 200, Sell, 7, 30, 20.0),
            trade(3, 300, Sell, 9, 5, 100.0),
        ]);
        let r = runs(&l);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].sold_without_buy, 20);
        assert_eq!(r[0].profit, Some(600.0 - 100.0));
        // A Sell into an empty hold is a Run of its own.
        assert_eq!(r[1].sold_without_buy, 5);
        assert_eq!(r[1].profit, Some(500.0));
    }

    #[test]
    fn split_and_merge_marks_survive_being_worked_out_again() {
        let trades = [
            trade(1, 100, Buy, 7, 100, 10.0),
            trade(2, 200, Sell, 7, 40, 20.0),
            trade(3, 300, Sell, 7, 60, 20.0),
            trade(4, 400, Buy, 8, 10, 5.0),
            trade(5, 500, Sell, 8, 10, 6.0),
        ];
        let marks = BTreeMap::from([(3, RunMark::Split), (4, RunMark::Merge)]);
        let r = work_out(&trades, &marks, SESSION_GAP_S);
        let r = runs(&r);
        // Split at 3: the 60 SCU left move over at cost 600. Merge at 4: 4 and 5 join that Run.
        assert_eq!(r.len(), 2, "{r:#?}");
        assert_eq!(r[0].trade_ids, vec![1, 2]);
        assert_eq!(r[0].profit, Some(800.0 - 400.0));
        assert_eq!(r[1].trade_ids, vec![3, 4, 5]);
        assert_eq!(r[1].profit, Some(1200.0 - 600.0 + 10.0));

        // An edit (a Trade's price) changes the numbers, not where the marks put the Runs.
        let mut edited = trades.clone();
        edited[4].price = Some(7.0);
        let again = work_out(&edited, &marks, SESSION_GAP_S);
        let again = runs(&again);
        assert_eq!(again[1].trade_ids, vec![3, 4, 5]);
        assert_eq!(again[1].profit, Some(1200.0 - 600.0 + 20.0));
    }

    #[test]
    fn sessions_split_at_a_long_break_and_runs_belong_to_their_first_trade() {
        let h = 3600;
        let mut other_ship = trade(4, 5 * h, Buy, 7, 10, 1.0);
        other_ship.ship_id = Some(2);
        let mut ptu = trade(5, 5 * h + 60, Buy, 7, 10, 1.0);
        ptu.environment = "PTU".into();
        let mut removed_ship = trade(6, 5 * h + 120, Buy, 7, 10, 1.0);
        removed_ship.ship_id = None;
        let l = ledger(&[
            trade(1, 0, Buy, 7, 10, 10.0),
            trade(2, h, Sell, 7, 10, 20.0),
            // A Run starting before the break and ending after it stays in the first Session.
            trade(3, 2 * h, Buy, 8, 10, 10.0),
            trade(7, 5 * h + 300, Sell, 8, 10, 30.0),
            other_ship,
            ptu,
            removed_ship,
        ]);
        assert_eq!(l.sessions.len(), 2, "{l:#?}");
        let (newer, older) = (&l.sessions[0], &l.sessions[1]);
        assert_eq!(older.runs.len(), 2);
        assert_eq!(older.profit, 100.0 + 200.0);
        assert_eq!(newer.runs.len(), 2, "ship 2 and the PTU Run");
        assert!(newer.runs.iter().all(|r| r.open));
        assert!(newer.runs.iter().any(|r| r.environment == "PTU"));
        assert_eq!(l.unassigned, vec![6]);
    }

    #[test]
    fn history_trades_stay_out_of_runs_sessions_and_unassigned() {
        let mut h = trade(9, 100, Buy, 7, 10, 10.0);
        h.ship_id = None;
        h.history = true;
        let mut u = trade(10, 100, Buy, 7, 10, 10.0);
        u.ship_id = None;
        let l = ledger(&[h, u]);
        assert!(l.sessions.is_empty());
        assert_eq!((l.unassigned, l.history), (vec![10], vec![9]));
    }
}
