//! Sharing Trades with UEX (#23): what to send, and the pure merge of UEX's `user_trades`
//! list into the local Trades. The store applies the result; nothing here touches the
//! network or the database.

use std::collections::{HashMap, HashSet};

use crate::store::{ShareState, TradeKind};
use crate::uex::types::{UexUserTrade, UexUserTradeIn};

/// A Trade waiting to go to UEX: an add when `uex_id` is `None`, an edit when it is `Some`.
#[derive(Debug, Clone, PartialEq)]
pub struct ShareJob {
    pub id: i64,
    pub uex_id: Option<i64>,
    pub terminal_id: i64,
    pub commodity_id: i64,
    pub kind: TradeKind,
    pub scu: u32,
    pub price: f64,
    /// The Trade's local edit time when picked; the outcome only counts if it's unchanged.
    pub modified_at: Option<i64>,
}

impl ShareJob {
    pub fn body(&self) -> UexUserTradeIn {
        UexUserTradeIn {
            id: self.uex_id,
            id_terminal: self.terminal_id,
            id_commodity: self.commodity_id,
            operation: if self.kind == TradeKind::Buy {
                "buy"
            } else {
                "sell"
            },
            scu: self.scu,
            price: self.price,
            is_production: 1,
        }
    }
}

/// How a send ended.
#[derive(Debug, Clone, PartialEq)]
pub enum ShareOutcome {
    Shared {
        uex_id: i64,
        uex_modified_at: i64,
    },
    NoSecretKey,
    NotVerified,
    Failed(String),
    /// An edit found no such Trade on UEX.
    RemovedOnUex,
}

/// The part of a local Trade the merge looks at.
#[derive(Debug, Clone, PartialEq)]
pub struct Local {
    pub id: i64,
    pub uex_id: Option<i64>,
    pub share: Option<ShareState>,
    pub modified_at: Option<i64>,
    /// What the Trade says, to recognise an add whose answer got lost (see `MergeOp::Link`).
    pub terminal_id: Option<i64>,
    pub commodity_id: i64,
    pub kind: TradeKind,
    pub scu: u32,
    pub price: Option<f64>,
}

impl Local {
    /// A failed add that UEX may have stored anyway (timeout, lost answer): same Trade.
    fn same_as(&self, u: &UexUserTrade) -> bool {
        self.uex_id.is_none()
            && self.share == Some(ShareState::Failed)
            && self.terminal_id == Some(u.id_terminal)
            && self.commodity_id == u.id_commodity
            && Some(self.kind) == kind_of(u)
            && i64::from(self.scu) == u.scu
            && self.price.is_some_and(|p| (p - u.price).abs() < 0.005)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MergeOp {
    /// Take terminal, commodity, kind, SCU and price from UEX; Ship, fee, time and
    /// Environment stay.
    Update { id: i64, uex: UexUserTrade },
    /// Unknown here: lands Unassigned.
    Insert(UexUserTrade),
    /// A failed add UEX stored after all: the local Trade gets its id and is Shared.
    Link { id: i64, uex: UexUserTrade },
    /// Shared here, gone from UEX.
    RemovedOnUex { id: i64 },
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub updated: u32,
    pub added: u32,
    pub removed: u32,
}

/// What a UEX Trade's `operation` means here; anything but buy/sell is skipped.
pub fn kind_of(uex: &UexUserTrade) -> Option<TradeKind> {
    match uex.operation.as_deref() {
        Some("buy") => Some(TradeKind::Buy),
        Some("sell") => Some(TradeKind::Sell),
        _ => None,
    }
}

/// Latest edit wins; an unsent local edit (Queued) always wins. Call only with the list of a
/// successful GET: an empty list from a failed call would mark everything removed.
pub fn merge(uex: &[UexUserTrade], local: &[Local]) -> Vec<MergeOp> {
    let by_uex: HashMap<i64, &Local> = local
        .iter()
        .filter_map(|l| l.uex_id.map(|u| (u, l)))
        .collect();
    let mut seen = HashSet::new();
    let mut linked = HashSet::new();
    let mut ops = Vec::new();
    for u in uex.iter().filter(|u| kind_of(u).is_some()) {
        if !seen.insert(u.id) {
            continue;
        }
        match by_uex.get(&u.id) {
            Some(l) => {
                let newer = l.modified_at.is_none_or(|m| u.date_modified > m);
                if newer && l.share != Some(ShareState::Queued) {
                    ops.push(MergeOp::Update {
                        id: l.id,
                        uex: u.clone(),
                    });
                }
            }
            None => match local
                .iter()
                .find(|l| l.same_as(u) && !linked.contains(&l.id))
            {
                Some(l) => {
                    linked.insert(l.id);
                    ops.push(MergeOp::Link {
                        id: l.id,
                        uex: u.clone(),
                    });
                }
                None => ops.push(MergeOp::Insert(u.clone())),
            },
        }
    }
    for l in local {
        if let Some(u) = l.uex_id
            && l.share == Some(ShareState::Shared)
            && !uex.iter().any(|x| x.id == u)
        {
            ops.push(MergeOp::RemovedOnUex { id: l.id });
        }
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(id: i64, modified: i64) -> UexUserTrade {
        UexUserTrade {
            id,
            id_terminal: 1,
            id_commodity: 2,
            operation: Some("buy".into()),
            scu: 5,
            price: 3.0,
            date_added: 10,
            date_modified: modified,
        }
    }
    fn l(id: i64, uex: Option<i64>, share: Option<ShareState>, m: Option<i64>) -> Local {
        Local {
            id,
            uex_id: uex,
            share,
            modified_at: m,
            terminal_id: Some(1),
            commodity_id: 2,
            kind: TradeKind::Buy,
            scu: 5,
            price: Some(3.0),
        }
    }

    #[test]
    fn a_failed_add_uex_stored_anyway_is_linked_not_duplicated() {
        let failed = l(1, None, Some(ShareState::Failed), None);
        let ops = merge(&[u(9, 5), u(10, 5)], &[failed]);
        // Linked once; the second identical UEX Trade is a real one and lands Unassigned.
        assert_eq!(
            ops,
            [
                MergeOp::Link {
                    id: 1,
                    uex: u(9, 5)
                },
                MergeOp::Insert(u(10, 5))
            ]
        );
        // Queued or local Trades are never linked, nor a Failed one that differs.
        let mut other = l(3, None, Some(ShareState::Failed), None);
        other.scu = 6;
        let ops = merge(
            &[u(9, 5)],
            &[
                l(2, None, Some(ShareState::Queued), None),
                l(4, None, None, None),
                other,
            ],
        );
        assert_eq!(ops, [MergeOp::Insert(u(9, 5))]);
    }
    const SHARED: Option<ShareState> = Some(ShareState::Shared);

    #[test]
    fn uex_newer_wins_and_older_does_not() {
        let local = [
            l(1, Some(7), SHARED, Some(100)),
            l(2, Some(8), SHARED, Some(100)),
        ];
        let ops = merge(&[u(7, 200), u(8, 50)], &local);
        assert_eq!(
            ops,
            [MergeOp::Update {
                id: 1,
                uex: u(7, 200)
            }]
        );
        // No local edit time: UEX wins.
        let ops = merge(&[u(7, 1)], &[l(1, Some(7), SHARED, None)]);
        assert_eq!(ops.len(), 1);
    }

    #[test]
    fn an_unsent_local_edit_wins() {
        let local = [l(1, Some(7), Some(ShareState::Queued), Some(100))];
        assert!(merge(&[u(7, 999)], &local).is_empty());
    }

    #[test]
    fn unknown_uex_trade_is_inserted_once() {
        let ops = merge(&[u(9, 5), u(9, 5)], &[l(1, None, None, None)]);
        assert_eq!(ops, [MergeOp::Insert(u(9, 5))]);
        let mut odd = u(10, 5);
        odd.operation = Some("trade".into());
        assert!(merge(&[odd], &[]).is_empty());
    }

    #[test]
    fn a_shared_trade_missing_from_uex_is_removed_on_uex() {
        let local = [
            l(1, Some(7), SHARED, Some(1)),
            l(2, Some(8), Some(ShareState::Queued), Some(1)),
            l(3, None, None, None),
            l(4, Some(9), Some(ShareState::RemovedOnUex), None),
        ];
        assert_eq!(merge(&[], &local), [MergeOp::RemovedOnUex { id: 1 }]);
    }
}
