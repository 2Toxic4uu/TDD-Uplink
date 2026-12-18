//! Route maths: pure functions over prices and Observations, no database or network.
//! A Route is one commodity Bought at one Terminal and Sold at another.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// One Reported Price row for a Terminal and commodity.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceIn {
    pub terminal_id: i64,
    pub commodity_id: i64,
    pub buy_price: Option<f64>,
    pub sell_price: Option<f64>,
    pub stock_scu: Option<f64>,
    pub demand_scu: Option<f64>,
    pub demand_avg_scu: Option<f64>,
    pub buy_avg: Option<f64>,
    pub sell_avg: Option<f64>,
    pub container_sizes: Vec<u32>,
    pub reported_at: i64,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ObservationIn {
    pub terminal_id: i64,
    pub commodity_id: i64,
    pub side: Side,
    pub price: f64,
    pub scu: Option<f64>,
    pub seen_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TerminalIn {
    pub id: i64,
    pub star_system: Option<String>,
    pub max_container_size: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommodityIn {
    pub id: i64,
    pub is_illegal: bool,
    pub is_volatile: bool,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RouteSort {
    ExpectedProfit,
    Roi,
    Margin,
    PlannedAmount,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteQuery {
    pub capacity_scu: u32,
    pub ship_containers: Vec<u32>,
    pub budget: Option<f64>,
    /// None = All star systems.
    pub star_system: Option<String>,
    pub sort: RouteSort,
    pub limit: usize,
    /// Leave out illegal commodities.
    #[serde(default)]
    pub legal_only: bool,
    /// Only Routes that Buy at this Terminal (the "From" filter). None = any.
    #[serde(default)]
    pub buy_terminal_id: Option<i64>,
}

/// The Demand to show and plan with. UEX's 0 means "not reported", so the typical (average)
/// Demand stands in; `None` is unknown.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Demand {
    pub scu: f64,
    pub typical: bool,
}

impl Demand {
    pub fn of(current: Option<f64>, avg: Option<f64>) -> Option<Demand> {
        let above_zero = |v: Option<f64>| v.filter(|d| *d > 0.0);
        above_zero(current)
            .map(|scu| Demand {
                scu,
                typical: false,
            })
            .or_else(|| above_zero(avg).map(|scu| Demand { scu, typical: true }))
    }
}

/// What capped the Planned amount.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Limit {
    Capacity,
    Budget,
    Stock,
    Demand,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerFit {
    Ok,
    /// Largest box offered at the Buy Terminal is smaller than the Ship's largest.
    SmallBoxes,
    /// Even the smallest box offered is larger than the Ship's largest.
    NoneFits,
    Unknown,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub commodity_id: i64,
    pub buy_terminal_id: i64,
    pub sell_terminal_id: i64,
    pub buy_price: f64,
    pub sell_price: f64,
    pub buy_seen_at: i64,
    pub sell_seen_at: i64,
    pub buy_from_scan: bool,
    pub sell_from_scan: bool,
    pub stock_scu: Option<f64>,
    pub demand_scu: Option<f64>,
    pub demand_is_typical: bool,
    pub demand_unknown: bool,
    pub planned_scu: u32,
    pub limit: Limit,
    pub cost: f64,
    pub expected_profit: f64,
    pub roi: f64,
    pub margin: f64,
    pub illegal: bool,
    pub volatile: bool,
    pub container_fit: ContainerFit,
    /// Largest box (SCU) the Buy Terminal sells this commodity in, if known.
    pub buy_box_max: Option<u32>,
    /// Sell Terminal's max container size, when smaller than the largest box you'd load.
    pub sell_box_limit: Option<u32>,
    /// price / average - 1, only for Reported Prices.
    pub buy_vs_avg: Option<f64>,
    pub sell_vs_avg: Option<f64>,
}

/// The price a Route uses at one Terminal and side, after choosing Observation or Reported Price.
struct Quote {
    terminal_id: i64,
    price: f64,
    seen_at: i64,
    from_scan: bool,
    /// Buy side: Stock. Sell side: Demand.
    scu: Option<f64>,
    avg: Option<f64>,
    demand_avg: Option<f64>,
    containers: Vec<u32>,
}

fn quote(row: Option<&PriceIn>, obs: Option<&ObservationIn>, side: Side) -> Option<Quote> {
    let reported = row.and_then(|r| {
        let (p, avg, scu) = match side {
            Side::Buy => (r.buy_price, r.buy_avg, r.stock_scu),
            Side::Sell => (r.sell_price, r.sell_avg, r.demand_scu),
        };
        p.filter(|p| *p > 0.0).map(|p| (p, avg, scu, r.reported_at))
    });
    let demand_avg = row.and_then(|r| r.demand_avg_scu);
    let containers = row.map(|r| r.container_sizes.clone()).unwrap_or_default();
    let terminal_id = row.map(|r| r.terminal_id).or(obs.map(|o| o.terminal_id))?;
    match (reported, obs.filter(|o| o.price > 0.0)) {
        (Some((_, _, _, at)), Some(o)) if o.seen_at <= at => {
            let (p, avg, scu, at) = reported?;
            Some(Quote {
                terminal_id,
                price: p,
                seen_at: at,
                from_scan: false,
                scu,
                avg,
                demand_avg,
                containers,
            })
        }
        (_, Some(o)) => {
            // Observation wins: its SCU replaces Stock/Demand only when it has one.
            let rep_scu = reported.and_then(|r| r.2);
            Some(Quote {
                terminal_id,
                price: o.price,
                seen_at: o.seen_at,
                from_scan: true,
                scu: o.scu.or(rep_scu),
                avg: None,
                demand_avg,
                containers,
            })
        }
        (Some((p, avg, scu, at)), None) => Some(Quote {
            terminal_id,
            price: p,
            seen_at: at,
            from_scan: false,
            scu,
            avg,
            demand_avg,
            containers,
        }),
        (None, None) => None,
    }
}

fn newest<'a>(map: &mut HashMap<(i64, i64, bool), &'a ObservationIn>, o: &'a ObservationIn) {
    let e = map
        .entry((o.terminal_id, o.commodity_id, o.side == Side::Buy))
        .or_insert(o);
    if o.seen_at > e.seen_at {
        *e = o;
    }
}

pub fn plan_routes(
    prices: &[PriceIn],
    observations: &[ObservationIn],
    terminals: &[TerminalIn],
    commodities: &[CommodityIn],
    q: &RouteQuery,
) -> Vec<Route> {
    let terms: HashMap<i64, &TerminalIn> = terminals.iter().map(|t| (t.id, t)).collect();
    let comms: HashMap<i64, &CommodityIn> = commodities.iter().map(|c| (c.id, c)).collect();
    let mut newest_obs = HashMap::new();
    for o in observations {
        newest(&mut newest_obs, o);
    }
    let rows: HashMap<(i64, i64), &PriceIn> = prices
        .iter()
        .map(|p| ((p.terminal_id, p.commodity_id), p))
        .collect();
    // Every (terminal, commodity) with a row or an Observation.
    let mut keys: Vec<(i64, i64)> = rows.keys().copied().collect();
    keys.extend(newest_obs.keys().map(|k| (k.0, k.1)));
    keys.sort_unstable();
    keys.dedup();

    let in_system = |t: i64| match (&q.star_system, terms.get(&t)) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(s), Some(t)) => t.star_system.as_deref() == Some(s.as_str()),
    };
    let mut buys: HashMap<i64, Vec<Quote>> = HashMap::new();
    let mut sells: HashMap<i64, Vec<Quote>> = HashMap::new();
    for (t, c) in keys {
        if !in_system(t) {
            continue;
        }
        let row = rows.get(&(t, c)).copied();
        if let Some(b) = quote(row, newest_obs.get(&(t, c, true)).copied(), Side::Buy) {
            buys.entry(c).or_default().push(b);
        }
        if let Some(s) = quote(row, newest_obs.get(&(t, c, false)).copied(), Side::Sell) {
            sells.entry(c).or_default().push(s);
        }
    }

    let ship_max = q.ship_containers.iter().copied().max();
    let mut out = Vec::new();
    for (&c, bs) in &buys {
        let Some(ss) = sells.get(&c) else { continue };
        let flags = comms.get(&c);
        if q.legal_only && flags.is_some_and(|f| f.is_illegal) {
            continue;
        }
        for b in bs {
            if b.scu.is_some_and(|s| s <= 0.0)
                || q.buy_terminal_id.is_some_and(|t| t != b.terminal_id)
            {
                continue;
            }
            let fit = match (
                ship_max,
                b.containers.iter().max(),
                b.containers.iter().min(),
            ) {
                (Some(sm), Some(&hi), Some(&lo)) => {
                    if lo > sm {
                        ContainerFit::NoneFits
                    } else if hi < sm {
                        ContainerFit::SmallBoxes
                    } else {
                        ContainerFit::Ok
                    }
                }
                _ => ContainerFit::Unknown,
            };
            let load_max = match (ship_max, b.containers.iter().max()) {
                (Some(sm), Some(&hi)) => Some(sm.min(hi)),
                _ => None,
            };
            for s in ss {
                if s.terminal_id == b.terminal_id || s.price <= b.price {
                    continue;
                }
                if let Some(r) = build(b, s, c, flags.copied(), fit, load_max, &terms, q) {
                    out.push(r);
                }
            }
        }
    }
    let key = |r: &Route| match q.sort {
        RouteSort::ExpectedProfit => r.expected_profit,
        RouteSort::Roi => r.roi,
        RouteSort::Margin => r.margin,
        RouteSort::PlannedAmount => f64::from(r.planned_scu),
    };
    out.sort_by(|a, b| {
        key(b)
            .total_cmp(&key(a))
            .then(b.expected_profit.total_cmp(&a.expected_profit))
            .then(a.commodity_id.cmp(&b.commodity_id))
            .then(a.buy_terminal_id.cmp(&b.buy_terminal_id))
            .then(a.sell_terminal_id.cmp(&b.sell_terminal_id))
    });
    out.truncate(q.limit);
    out
}

/// The best Route per commodity and Buy Terminal, with the other places to sell it.
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteGroup {
    pub best: Route,
    /// The other Sell Terminals, in the same order as the Routes came.
    pub others: Vec<Route>,
}

/// Groups Routes already sorted best first by commodity and Buy Terminal, keeping that
/// order, and returns the first `limit` groups.
pub fn group_routes(sorted: Vec<Route>, limit: usize) -> Vec<RouteGroup> {
    let mut out: Vec<RouteGroup> = Vec::new();
    let mut at: HashMap<(i64, i64), usize> = HashMap::new();
    for r in sorted {
        let key = (r.commodity_id, r.buy_terminal_id);
        match at.get(&key) {
            Some(&i) => out[i].others.push(r),
            None => {
                at.insert(key, out.len());
                out.push(RouteGroup {
                    best: r,
                    others: Vec::new(),
                });
            }
        }
    }
    out.truncate(limit);
    out
}

#[allow(clippy::too_many_arguments)]
fn build(
    b: &Quote,
    s: &Quote,
    commodity_id: i64,
    flags: Option<&CommodityIn>,
    container_fit: ContainerFit,
    load_max: Option<u32>,
    terms: &HashMap<i64, &TerminalIn>,
    q: &RouteQuery,
) -> Option<Route> {
    let stock = b.scu;
    let demand = Demand::of(s.scu, s.demand_avg);
    // Caps in priority order; a later one only wins when strictly smaller.
    let mut caps = vec![(f64::from(q.capacity_scu), Limit::Capacity)];
    if let Some(bud) = q.budget {
        caps.push(((bud / b.price).floor(), Limit::Budget));
    }
    if let Some(st) = stock {
        caps.push((st.floor(), Limit::Stock));
    }
    if let Some(d) = demand {
        caps.push((d.scu.floor(), Limit::Demand));
    }
    let (mut planned, mut limit) = caps[0];
    for &(v, l) in &caps[1..] {
        if v < planned {
            (planned, limit) = (v, l);
        }
    }
    if planned < 1.0 {
        return None;
    }
    let margin = s.price - b.price;
    let cost = planned * b.price;
    let expected_profit = planned * margin;
    let sell_box_limit = terms
        .get(&s.terminal_id)
        .and_then(|t| t.max_container_size)
        .filter(|m| load_max.is_some_and(|l| *m < l));
    let vs = |price: f64, q: &Quote| q.avg.filter(|a| *a > 0.0).map(|a| price / a - 1.0);
    Some(Route {
        commodity_id,
        buy_terminal_id: b.terminal_id,
        sell_terminal_id: s.terminal_id,
        buy_price: b.price,
        sell_price: s.price,
        buy_seen_at: b.seen_at,
        sell_seen_at: s.seen_at,
        buy_from_scan: b.from_scan,
        sell_from_scan: s.from_scan,
        stock_scu: stock,
        demand_scu: demand.map(|d| d.scu),
        demand_is_typical: demand.is_some_and(|d| d.typical),
        demand_unknown: demand.is_none(),
        planned_scu: planned as u32,
        limit,
        cost,
        expected_profit,
        roi: expected_profit / cost,
        margin,
        illegal: flags.is_some_and(|c| c.is_illegal),
        volatile: flags.is_some_and(|c| c.is_volatile),
        container_fit,
        buy_box_max: b.containers.iter().max().copied(),
        sell_box_limit,
        buy_vs_avg: if b.from_scan { None } else { vs(b.price, b) },
        sell_vs_avg: if s.from_scan { None } else { vs(s.price, s) },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(t: i64, c: i64) -> PriceIn {
        PriceIn {
            terminal_id: t,
            commodity_id: c,
            buy_price: None,
            sell_price: None,
            stock_scu: None,
            demand_scu: None,
            demand_avg_scu: None,
            buy_avg: None,
            sell_avg: None,
            container_sizes: vec![],
            reported_at: 100,
        }
    }
    fn buy(t: i64, price: f64, stock: Option<f64>) -> PriceIn {
        PriceIn {
            buy_price: Some(price),
            stock_scu: stock,
            ..row(t, 1)
        }
    }
    fn sell(t: i64, price: f64, demand: Option<f64>) -> PriceIn {
        PriceIn {
            sell_price: Some(price),
            demand_scu: demand,
            ..row(t, 1)
        }
    }
    fn terms() -> Vec<TerminalIn> {
        vec![
            TerminalIn {
                id: 1,
                star_system: Some("Stanton".into()),
                max_container_size: None,
            },
            TerminalIn {
                id: 2,
                star_system: Some("Stanton".into()),
                max_container_size: Some(8),
            },
            TerminalIn {
                id: 3,
                star_system: Some("Pyro".into()),
                max_container_size: None,
            },
            TerminalIn {
                id: 4,
                star_system: Some("Stanton".into()),
                max_container_size: None,
            },
        ]
    }
    fn query() -> RouteQuery {
        RouteQuery {
            capacity_scu: 100,
            ship_containers: vec![],
            budget: None,
            star_system: None,
            sort: RouteSort::ExpectedProfit,
            limit: 50,
            legal_only: false,
            buy_terminal_id: None,
        }
    }

    #[test]
    fn from_filter_keeps_routes_buying_there() {
        let p = [buy(1, 10.0, None), buy(4, 11.0, None), sell(2, 15.0, None)];
        assert_eq!(plan(&p, &[], &query()).len(), 2);
        let q = RouteQuery {
            buy_terminal_id: Some(4),
            ..query()
        };
        let r = plan(&p, &[], &q);
        assert_eq!((r.len(), r[0].buy_terminal_id), (1, 4));
        // A Terminal that only sells: no Routes from there.
        let q = RouteQuery {
            buy_terminal_id: Some(2),
            ..query()
        };
        assert!(plan(&p, &[], &q).is_empty());
    }

    #[test]
    fn legal_only_leaves_out_illegal() {
        let p = [buy(1, 10.0, None), sell(2, 15.0, None)];
        let q = RouteQuery {
            legal_only: true,
            ..query()
        };
        assert!(plan(&p, &[], &q).is_empty());
        assert_eq!(plan(&p, &[], &query()).len(), 1);
    }

    #[test]
    fn groups_by_commodity_and_buy_terminal_in_order() {
        // Buy at 1 or 3, sell at 2 or 4: four Routes, two Buy Terminals.
        let p = [
            buy(1, 10.0, None),
            buy(3, 12.0, None),
            sell(2, 20.0, None),
            sell(4, 18.0, None),
        ];
        let routes = plan(&p, &[], &query());
        let ids = |r: &Route| (r.buy_terminal_id, r.sell_terminal_id);
        let g = group_routes(routes, 10);
        assert_eq!(g.len(), 2);
        assert_eq!(ids(&g[0].best), (1, 2));
        assert_eq!(g[0].others.iter().map(ids).collect::<Vec<_>>(), [(1, 4)]);
        assert_eq!(ids(&g[1].best), (3, 2));
        assert_eq!(group_routes(plan(&p, &[], &query()), 1).len(), 1);
    }
    fn plan(p: &[PriceIn], o: &[ObservationIn], q: &RouteQuery) -> Vec<Route> {
        let c = [CommodityIn {
            id: 1,
            is_illegal: true,
            is_volatile: false,
        }];
        plan_routes(p, o, &terms(), &c, q)
    }
    fn one(p: &[PriceIn], q: &RouteQuery) -> Route {
        let r = plan(p, &[], q);
        assert_eq!(r.len(), 1, "{r:?}");
        r[0].clone()
    }
    fn obs(t: i64, side: Side, price: f64, scu: Option<f64>, at: i64) -> ObservationIn {
        ObservationIn {
            terminal_id: t,
            commodity_id: 1,
            side,
            price,
            scu,
            seen_at: at,
        }
    }

    #[test]
    fn capacity_limit_and_maths() {
        let r = one(&[buy(1, 10.0, None), sell(2, 15.0, None)], &query());
        assert_eq!((r.planned_scu, r.limit), (100, Limit::Capacity));
        assert_eq!(
            (r.cost, r.expected_profit, r.margin, r.roi),
            (1000.0, 500.0, 5.0, 0.5)
        );
        assert!(r.demand_unknown && r.illegal);
    }

    #[test]
    fn each_limit() {
        let p = [buy(1, 10.0, Some(60.0)), sell(2, 15.0, Some(40.0))];
        let r = one(&p, &query());
        assert_eq!((r.planned_scu, r.limit), (40, Limit::Demand));
        let p = [buy(1, 10.0, Some(30.5)), sell(2, 15.0, Some(40.0))];
        let r = one(&p, &query());
        assert_eq!((r.planned_scu, r.limit), (30, Limit::Stock));
        let q = RouteQuery {
            budget: Some(255.0),
            ..query()
        };
        let r = one(&p, &q);
        assert_eq!((r.planned_scu, r.limit), (25, Limit::Budget));
    }

    #[test]
    fn ties_prefer_capacity_budget_stock_demand() {
        let q = RouteQuery {
            budget: Some(1000.0),
            ..query()
        };
        let r = one(&[buy(1, 10.0, Some(100.0)), sell(2, 15.0, Some(100.0))], &q);
        assert_eq!(r.limit, Limit::Capacity);
        let q = RouteQuery {
            budget: Some(500.0),
            ..query()
        };
        let r = one(&[buy(1, 10.0, Some(50.0)), sell(2, 15.0, Some(50.0))], &q);
        assert_eq!(r.limit, Limit::Budget);
        let r = one(
            &[buy(1, 10.0, Some(50.0)), sell(2, 15.0, Some(50.0))],
            &query(),
        );
        assert_eq!(r.limit, Limit::Stock);
    }

    #[test]
    fn zero_stock_and_zero_budget_drop() {
        assert!(
            plan(
                &[buy(1, 10.0, Some(0.0)), sell(2, 15.0, None)],
                &[],
                &query()
            )
            .is_empty()
        );
        let q = RouteQuery {
            budget: Some(5.0),
            ..query()
        };
        assert!(plan(&[buy(1, 10.0, None), sell(2, 15.0, None)], &[], &q).is_empty());
    }

    #[test]
    fn demand_zero_is_not_reported() {
        let of = |current, avg| Demand::of(current, avg).map(|d| (d.scu, d.typical));
        assert_eq!(of(Some(105.0), Some(49.0)), Some((105.0, false)));
        assert_eq!(of(Some(0.0), Some(49.0)), Some((49.0, true)));
        assert_eq!(of(Some(0.0), None), None);
    }

    #[test]
    fn demand_zero_uses_typical_or_unknown() {
        let mut s = sell(2, 15.0, Some(0.0));
        let r = one(&[buy(1, 10.0, None), s.clone()], &query());
        assert!(r.demand_unknown && !r.demand_is_typical && r.planned_scu == 100);
        s.demand_avg_scu = Some(20.0);
        let r = one(&[buy(1, 10.0, None), s], &query());
        assert!(r.demand_is_typical && !r.demand_unknown);
        assert_eq!(
            (r.planned_scu, r.limit, r.demand_scu),
            (20, Limit::Demand, Some(20.0))
        );
    }

    #[test]
    fn observation_newer_or_older() {
        let p = [buy(1, 10.0, Some(500.0)), sell(2, 15.0, Some(500.0))];
        let o = [
            obs(1, Side::Buy, 11.0, Some(30.0), 200),
            obs(2, Side::Sell, 20.0, Some(10.0), 200),
        ];
        let r = &plan(&p, &o, &query())[0];
        assert!(r.buy_from_scan && r.sell_from_scan);
        assert_eq!(
            (r.buy_price, r.sell_price, r.stock_scu, r.demand_scu),
            (11.0, 20.0, Some(30.0), Some(10.0))
        );
        assert_eq!(r.planned_scu, 10);
        let o = [
            obs(1, Side::Buy, 11.0, Some(30.0), 50),
            obs(2, Side::Sell, 20.0, Some(10.0), 100),
        ];
        let r = &plan(&p, &o, &query())[0];
        assert!(!r.buy_from_scan && !r.sell_from_scan);
        assert_eq!(
            (r.buy_price, r.sell_price, r.stock_scu),
            (10.0, 15.0, Some(500.0))
        );
        // Observation without SCU keeps the Reported Stock.
        let o = [obs(1, Side::Buy, 11.0, None, 200)];
        assert_eq!(plan(&p, &o, &query())[0].stock_scu, Some(500.0));
    }

    #[test]
    fn observation_only_terminal() {
        let o = [
            obs(1, Side::Buy, 10.0, None, 5),
            obs(2, Side::Sell, 12.0, None, 5),
        ];
        assert_eq!(plan(&[], &o, &query()).len(), 1);
    }

    #[test]
    fn star_system_filter() {
        let p = [buy(1, 10.0, None), sell(2, 15.0, None), sell(3, 30.0, None)];
        assert_eq!(plan(&p, &[], &query()).len(), 2);
        let q = RouteQuery {
            star_system: Some("Stanton".into()),
            ..query()
        };
        let r = plan(&p, &[], &q);
        assert_eq!((r.len(), r[0].sell_terminal_id), (1, 2));
        let q = RouteQuery {
            star_system: Some("Pyro".into()),
            ..query()
        };
        assert!(plan(&p, &[], &q).is_empty());
        // Unknown Terminal is skipped.
        assert!(plan(&[buy(1, 10.0, None), sell(9, 15.0, None)], &[], &query()).is_empty());
    }

    #[test]
    fn same_terminal_and_unprofitable_excluded() {
        let both = PriceIn {
            buy_price: Some(10.0),
            sell_price: Some(15.0),
            ..row(1, 1)
        };
        assert!(plan(&[both], &[], &query()).is_empty());
        assert!(plan(&[buy(1, 10.0, None), sell(2, 10.0, None)], &[], &query()).is_empty());
        assert!(plan(&[buy(1, 10.0, None), sell(2, 9.0, None)], &[], &query()).is_empty());
    }

    #[test]
    fn container_fit() {
        let fit = |sizes: Vec<u32>, ship: Vec<u32>| {
            let b = PriceIn {
                container_sizes: sizes,
                ..buy(1, 10.0, None)
            };
            one(
                &[b, sell(2, 15.0, None)],
                &RouteQuery {
                    ship_containers: ship,
                    ..query()
                },
            )
        };
        assert_eq!(fit(vec![], vec![8]).container_fit, ContainerFit::Unknown);
        assert_eq!(fit(vec![1, 2], vec![]).container_fit, ContainerFit::Unknown);
        assert_eq!(
            fit(vec![1, 2, 4], vec![1, 2, 4, 8]).container_fit,
            ContainerFit::SmallBoxes
        );
        assert_eq!(fit(vec![1, 2, 4], vec![8]).buy_box_max, Some(4));
        assert_eq!(fit(vec![], vec![8]).buy_box_max, None);
        assert_eq!(
            fit(vec![16, 32], vec![1, 2, 4, 8]).container_fit,
            ContainerFit::NoneFits
        );
        assert_eq!(
            fit(vec![1, 8, 16], vec![1, 2, 4, 8]).container_fit,
            ContainerFit::Ok
        );
        // Sell Terminal 2 takes boxes up to 8: limit shows when smaller than the load.
        assert_eq!(fit(vec![4, 16], vec![32]).sell_box_limit, Some(8));
        assert_eq!(fit(vec![1, 4], vec![32]).sell_box_limit, None);
    }

    #[test]
    fn vs_avg_only_for_reported() {
        let b = PriceIn {
            buy_avg: Some(8.0),
            ..buy(1, 10.0, None)
        };
        let s = PriceIn {
            sell_avg: Some(0.0),
            ..sell(2, 15.0, None)
        };
        let r = one(&[b.clone(), s.clone()], &query());
        assert_eq!((r.buy_vs_avg, r.sell_vs_avg), (Some(0.25), None));
        let o = [obs(1, Side::Buy, 10.0, None, 200)];
        assert_eq!(plan(&[b, s], &o, &query())[0].buy_vs_avg, None);
    }

    #[test]
    fn sort_and_limit() {
        let mut p = vec![buy(1, 10.0, None), sell(2, 15.0, None), sell(3, 12.0, None)];
        let mut q = query();
        let r = plan(&p, &[], &q);
        assert_eq!((r[0].sell_terminal_id, r[1].sell_terminal_id), (2, 3));
        q.limit = 1;
        assert_eq!(plan(&p, &[], &q).len(), 1);
        // Roi and Margin order; PlannedAmount ties fall back to Expected Profit.
        p.push(PriceIn {
            commodity_id: 2,
            ..buy(1, 100.0, Some(5.0))
        });
        p.push(PriceIn {
            commodity_id: 2,
            ..sell(2, 130.0, None)
        });
        q.limit = 10;
        q.sort = RouteSort::Margin;
        assert_eq!(plan(&p, &[], &q)[0].commodity_id, 2);
        q.sort = RouteSort::Roi;
        assert_eq!(plan(&p, &[], &q)[0].commodity_id, 1);
        q.sort = RouteSort::PlannedAmount;
        let r = plan(&p, &[], &q);
        assert_eq!((r[0].planned_scu, r[0].sell_terminal_id), (100, 2));
        assert_eq!(r.last().unwrap().planned_scu, 5);
    }
}
