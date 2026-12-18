//! Groups the OCR text of a Shop Inventory panel into commodity rows. Every
//! card ends with an "AVAILABLE CARGO SIZE" line, so those lines split the
//! panel into cards; inside a card the quantity has "SCU", the price a "/",
//! the level reads "… Inventory" or "Out of Stock", and the rest of the left
//! column is the commodity name (possibly two lines).

use super::ocr::TextBox;
use super::parse::{
    Level, Read, as_digit, parse_level, parse_price, parse_quantity, split_name_quantity,
    split_trailing_level,
};

/// One commodity card as read from the panel, before matching it to UEX.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanRow {
    /// The name as read, lines joined ("Ship Ammunition - Size 2"). Empty when the card has
    /// SCU and a price but its name was too short to read ("Tin" read as "in").
    pub name: String,
    pub scu: Option<Read<u32>>,
    pub level: Option<Read<Level>>,
    /// Price readings, best first; resolve with `pick_price` and a reference price.
    pub prices: Vec<Read<u32>>,
}

/// Letters only, upper case.
fn letters(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// "AVAILABLE CARGO SIZE (SCU)", often split into several boxes or misread ("CARG0", "STZE").
/// "CARGO" alone isn't enough: the commodity Carbon reads "CARBON". A box that starts with
/// "CARG" is the line when the OCR lost "AVAILABLE" and "SIZE" ("CARG0", "CARG0O").
fn is_cargo_line(k: &str) -> bool {
    k.contains("AVAIL")
        || k.starts_with("CARG")
        || (k.contains("CAR") && (k.contains("SIZ") || k.contains("STZ")))
}

/// Panel labels and section headers that are never part of a card's data.
// shortcut: English labels only; translated ones come from global.ini (Phase 2, last step).
fn is_label(k: &str) -> bool {
    k.starts_with("SHOP")
        || k == "BUY"
        || k.contains("OCALMARK")
        || k.contains("MARKETVAL")
        || matches!(
            k,
            "INSTOCK" | "INDEMAND" | "NODEMAND" | "SELLABLECARGO" | "CANNOTSELL" | "SCU"
        )
}

fn is_price(text: &str) -> bool {
    text.contains('/') && text.chars().any(|c| c.is_ascii_digit())
}

fn is_quantity(text: &str) -> bool {
    let k = letters(text);
    // A digit, or the O that 0 is often read as; "[SCU]" from a cargo line is not a quantity.
    let has_number = text.chars().any(|c| c.is_ascii_digit()) || k.starts_with('O');
    !text.contains('/') && k.contains("SC") && k.len() <= 4 && has_number
}

/// A number box and a lone "SCU" box side by side on one line ("0" + "SCU"), joined into
/// one box. Never invents a quantity: both boxes must exist and sit together.
fn pair_quantity(card: &[&TextBox]) -> Option<TextBox> {
    card.iter()
        .filter(|u| u.text.trim().eq_ignore_ascii_case("scu"))
        .find_map(|unit| {
            let h = unit.y1 - unit.y0;
            card.iter()
                .filter(|n| {
                    !is_price(&n.text)
                        && n.x0 < unit.x0
                        && unit.x0 - n.x1 < h
                        && (n.y0 - unit.y0).abs() < h * 0.6
                        && n.text.chars().any(|c| c.is_ascii_alphanumeric())
                        && parse_quantity(&n.text).is_some()
                })
                .max_by(|a, b| a.x0.total_cmp(&b.x0))
                .map(|n| TextBox {
                    text: format!("{} SCU", n.text.trim()),
                    x0: n.x0,
                    x1: unit.x1,
                    y0: n.y0.min(unit.y0),
                    y1: n.y1.max(unit.y1),
                    confidence: n.confidence.min(unit.confidence),
                })
        })
}

/// Reads all complete cards from the panel's OCR boxes (any coordinate space).
pub fn read_rows(boxes: &[TextBox]) -> Vec<ScanRow> {
    let cargo_boxes: Vec<&TextBox> = boxes
        .iter()
        .filter(|b| is_cargo_line(&letters(&b.text)))
        .collect();
    let mut cargo_lines: Vec<f32> = cargo_boxes.iter().map(|b| b.y0).collect();
    cargo_lines.sort_by(f32::total_cmp);
    // One card's cargo line can come as several boxes at the same height.
    cargo_lines.dedup_by(|a, b| (*a - *b).abs() < 10.0);

    let mut rows = Vec::new();
    let mut from = f32::MIN;
    for (i, &line) in cargo_lines
        .iter()
        .chain(std::iter::once(&f32::MAX))
        .enumerate()
    {
        let card: Vec<&TextBox> = boxes
            .iter()
            .filter(|b| {
                let mid = (b.y0 + b.y1) / 2.0;
                // Anything on a cargo line's own row belongs to it, also the pieces the OCR
                // split it into ("AVA" + "ILABLE", "SIZE") that aren't recognisable alone.
                mid > from && mid < line && !cargo_boxes.iter().any(|c| mid >= c.y0 && mid <= c.y1)
            })
            .collect();
        from = line;
        let trailing = i == cargo_lines.len();
        if let Some(row) = read_card(&card)
            // A card cut off at the bottom has no cargo line; keep it only if its price shows.
            && (!trailing || !row.prices.is_empty())
            // Cut off at the top, the name is gone, and with it the quantity and price beside
            // it: what's left of that line ("HCUUUISLU") is not a row. A level only counts
            // under a name, so one here means the name really is there. (A nameless row from
            // `read_card` always has SCU and a price, so it passes this too.)
            && (i > 0 || row.scu.is_some() || row.level.is_some() || !row.prices.is_empty())
        {
            rows.push(row);
        }
    }
    rows
}

fn read_card(card: &[&TextBox]) -> Option<ScanRow> {
    let price_box = card.iter().find(|b| is_price(&b.text)).copied();
    let mut qty_box = card.iter().find(|b| is_quantity(&b.text)).copied();
    // The OCR can read "0" and "SCU" as two boxes (blue Terminals); join them.
    let paired = if qty_box.is_none() {
        pair_quantity(card)
    } else {
        None
    };
    if paired.is_some() {
        qty_box = paired.as_ref();
    }
    let mut split_boxes: Option<(usize, TextBox, TextBox)> = None;
    if qty_box.is_none() {
        for (idx, &b) in card.iter().enumerate() {
            if !is_price(&b.text)
                && let Some((name_part, qty_part)) = split_name_quantity(&b.text)
                && letters(name_part).len() >= 3
                && !is_label(&letters(name_part))
            {
                let frac = name_part.len() as f32 / b.text.len() as f32;
                let split_x = b.x0 + (b.x1 - b.x0) * frac;
                let name_tb = TextBox {
                    text: name_part.to_string(),
                    // Keep x1 at x0 so proportional split_x never clips against price_box.x0.
                    x1: b.x0,
                    ..b.clone()
                };
                let qty_tb = TextBox {
                    text: qty_part.to_string(),
                    x0: split_x,
                    ..b.clone()
                };
                split_boxes = Some((idx, name_tb, qty_tb));
                break;
            }
        }
    }
    if let Some((_, _, ref qty_tb)) = split_boxes {
        qty_box = Some(qty_tb);
    }

    // Names sit left of the quantity/price column; overlays (hangar markers) sit inside it.
    let column = [price_box, qty_box]
        .into_iter()
        .flatten()
        .map(|b| b.x0)
        .fold(f32::MAX, f32::min);

    let merged_idx = split_boxes.as_ref().map(|(i, _, _)| *i);
    let mut words: Vec<&TextBox> = card
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != merged_idx)
        .map(|(_, &b)| b)
        .chain(split_boxes.as_ref().map(|(_, name_tb, _)| name_tb))
        .filter(|b| {
            let k = letters(&b.text);
            // Fewer than 3 letters: element symbols on the icons ("Hte", "Tng" read as "1E40"),
            // button digits and stray marks. Every commodity name has at least 3; a real name
            // read shorter than that leaves a nameless row below.
            k.len() >= 3
                && !is_label(&k)
                && !is_price(&b.text)
                && !is_quantity(&b.text)
                && b.x0 < column
        })
        .collect();
    // An icon label ("Tng" read as "Teg") sits left of the name, on its line, at under half its
    // height. Without this it can be 3 px higher and win as the first name line (#123).
    let all = words.clone();
    words.retain(|b| {
        !all.iter()
            .any(|n| b.x1 < n.x0 && b.y0 < n.y1 && b.y1 > n.y0 && (b.y1 - b.y0) * 2.0 < n.y1 - n.y0)
    });
    // A long name ("YEAR OF THE RAT ENVELOPE") may reach into the column, but only when it
    // starts at the text column's left edge; a stray box further right is no name.
    let left = words
        .iter()
        .filter(|b| b.x1 <= column + 5.0)
        .map(|b| b.x0)
        .fold(f32::MAX, f32::min);
    words.retain(|b| b.x1 <= column + 5.0 || b.x0 < left + 20.0);
    words.sort_by(|a, b| a.y0.total_cmp(&b.y0).then(a.x0.total_cmp(&b.x0)));

    // The level is the line under the name. "OUT OF STOCK" above the name is a section header.
    let mut level = None;
    let mut name_parts: Vec<&TextBox> = Vec::new();
    for b in words {
        // "NAME LEVEL" in one box is a name; the level is split off below.
        let as_level = if split_trailing_level(&b.text).1.is_some() {
            None
        } else {
            parse_level(&b.text)
        };
        match as_level {
            Some(l) if !name_parts.is_empty() => level = level.or(Some(l)),
            Some(_) => {}
            None if level.is_none() => {
                // A second name line starts where the first did; icon labels ("XXX") sit further left.
                let aligned = name_parts
                    .first()
                    .is_none_or(|first| (b.x0 - first.x0).abs() < 2.0 * (first.y1 - first.y0));
                if aligned {
                    name_parts.push(b);
                }
            }
            None => {}
        }
    }
    let mut scu = qty_box.and_then(|b| parse_quantity(&b.text));
    // A quantity split off a merged box is a guess where the name ends: a name drawn over
    // "212 SCU" leaves a cleanly read "2" (#96). Flag it (under 0.8) for the player.
    if split_boxes.is_some() {
        scu = scu.map(|r| Read {
            confidence: r.confidence.min(0.5),
            ..r
        });
    }
    let prices = price_box.map(|b| parse_price(&b.text)).unwrap_or_default();
    if name_parts.is_empty() {
        // A name too short to survive the 3-letter filter ("Tin" read as "in") still has its
        // numbers: keep the card so the player only picks the commodity. Both numbers must
        // read, or it is stray marks. The level stays empty: with no name, a level line can't
        // be told from a section header.
        return (scu.is_some() && !prices.is_empty()).then_some(ScanRow {
            name: String::new(),
            scu,
            level: None,
            prices,
        });
    }

    let joined = name_parts
        .iter()
        .map(|b| b.text.trim())
        .collect::<Vec<_>>()
        .join(" ");
    // The OCR can merge the level line under the name into the name ("QUARTZ OUT").
    let (name, merged_level) = split_trailing_level(&joined);
    let level = level.or(merged_level);
    // "0 SCU" drawn over the end of a long name leaves one box, no readable number and only
    // the tail of "SCU" ("Compoi$eU"). Out of Stock makes 0 likely, not certain (the sell tab shows 442 SCU
    // Out of Stock), so it gets flagged for the player.
    let upper = name.to_ascii_uppercase();
    if qty_box.is_none()
        && level.is_some_and(|l| l.value == 1)
        && name_parts.last().is_some_and(|b| b.x1 > column)
        && (upper.ends_with("EU") || upper.ends_with("CU"))
    {
        scu = Some(Read {
            value: 0,
            confidence: 0.5,
        });
    }

    Some(ScanRow {
        name: name.to_string(),
        scu,
        level,
        prices,
    })
}

/// Letters and digits, upper case: what names are compared on.
fn name_key(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn edit_distance(a: &[u8], b: &[u8]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push(
                (prev[j] + usize::from(ca != cb))
                    .min(prev[j + 1] + 1)
                    .min(cur[j] + 1),
            );
        }
        prev = cur;
    }
    prev[b.len()]
}

fn similarity(a: &[u8], b: &[u8]) -> f32 {
    let d = edit_distance(a, b);
    1.0 - d as f32 / a.len().max(b.len()) as f32
}

/// Below this similarity a read name matches nothing (the player picks in review).
pub const NAME_MATCH_MIN: f32 = 0.75;

/// Best match for a read name among `(id, name)` candidates, with similarity 0–1.
/// Digits count, so "Size 2" never matches "Size 3" exactly. A tie between
/// differently-named candidates is no match; look-alike digits at the end
/// (e.g. "Sizeb") are read as digits before scoring.
pub fn match_name<T: Copy>(read: &str, candidates: &[(T, String)]) -> Option<(T, f32)> {
    let scored = scores(read, candidates)?;

    // First best wins: a later equal score does not displace the earlier entry.
    let mut best: Option<&(T, &String, f32)> = None;
    for entry in &scored {
        match best {
            None => best = Some(entry),
            Some(b) if entry.2 > b.2 => best = Some(entry),
            _ => {}
        }
    }
    let best = best?;

    if best.2 >= 1.0 {
        return Some((best.0, best.2));
    }

    let tied = scored
        .iter()
        .any(|(_, name, s)| *name != best.1 && (*s - best.2).abs() < f32::EPSILON);
    if tied {
        return None;
    }

    (best.2 >= NAME_MATCH_MIN).then_some((best.0, best.2))
}

/// From this similarity up, a name `match_name` leaves unmatched may still be settled by its
/// price at the Terminal (see `near_names`).
pub const NAME_NEAR_MIN: f32 = 0.6;

/// The candidates `match_name` could not choose between: when it finds no match, those with
/// the best similarity, if that is at least `NAME_NEAR_MIN` (a tie, or just under
/// `NAME_MATCH_MIN`). Empty when `match_name` matches.
pub fn near_names<T: Copy>(read: &str, candidates: &[(T, String)]) -> Vec<(T, f32)> {
    if match_name(read, candidates).is_some() {
        return Vec::new();
    }
    let scored = scores(read, candidates).unwrap_or_default();
    let best = scored.iter().map(|s| s.2).fold(0.0, f32::max);
    if best < NAME_NEAR_MIN {
        return Vec::new();
    }
    scored
        .into_iter()
        .filter(|s| (s.2 - best).abs() < f32::EPSILON)
        .map(|s| (s.0, s.2))
        .collect()
}

/// Similarity 0–1 of a read name to each candidate; None for a read with no letters or digits.
fn scores<'a, T: Copy>(
    read: &str,
    candidates: &'a [(T, String)],
) -> Option<Vec<(T, &'a String, f32)>> {
    let r = name_key(read);
    if r.is_empty() {
        return None;
    }

    // RAW last alphanumeric character (before uppercasing) — the look-alike
    // mapping is case-sensitive: 'b' is 6 but 'B' is 8.
    let raw_last = read.chars().rfind(char::is_ascii_alphanumeric);

    let mut scored: Vec<(T, &String, f32)> = Vec::with_capacity(candidates.len());
    for (id, name) in candidates {
        let n = name_key(name);
        let mut score = similarity(r.as_bytes(), n.as_bytes());

        if let (Some(rc), Some(nc)) = (raw_last, n.bytes().last())
            && nc.is_ascii_digit()
            && rc.is_ascii_alphabetic()
            && let Some((digit, _)) = as_digit(rc)
            && digit as u8 == nc
        {
            // Replace the read's last key character with the digit and rescore.
            let mut r_fixed = r.clone().into_bytes();
            if let Some(last) = r_fixed.last_mut() {
                *last = nc;
            }
            score = similarity(&r_fixed, n.as_bytes());
        }

        scored.push((*id, name, score));
    }
    Some(scored)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tb(text: &str, x0: i32, y0: i32, x1: i32, y1: i32) -> TextBox {
        TextBox {
            text: text.into(),
            confidence: 0.99,
            x0: x0 as f32,
            y0: y0 as f32,
            x1: x1 as f32,
            y1: y1 as f32,
        }
    }

    // Blue Terminals: "0" and "SCU" come as two boxes (real Agricium card, #54).
    fn split_card(qty: Option<&str>, scu: Option<(i32, i32)>) -> Vec<ScanRow> {
        let mut b = vec![
            tb("[SCU]", 2170, 635, 2200, 650),
            tb("AGRICIUM", 1805, 735, 1900, 755),
            tb("OUT OF STOCK", 1804, 765, 1900, 785),
            tb("10,000/SCU", 2096, 767, 2190, 787),
        ];
        if let Some(q) = qty {
            b.push(tb(q, 2147, 736, 2160, 756));
        }
        if let Some((x0, y0)) = scu {
            b.push(tb("SCU", x0, y0, x0 + 25, y0 + 20));
        }
        read_rows(&b)
    }

    #[test]
    fn zero_and_scu_in_separate_boxes_read_as_zero() {
        for q in ["0", "O", "o"] {
            let rows = split_card(Some(q), Some((2167, 734)));
            assert_eq!(rows[0].scu.unwrap().value, 0, "{q}");
        }
    }

    #[test]
    fn a_missing_or_distant_box_is_no_quantity() {
        assert!(split_card(None, Some((2167, 734)))[0].scu.is_none());
        assert!(split_card(Some("0"), None)[0].scu.is_none());
        // Number on another line, or far left of the SCU.
        assert!(split_card(Some("0"), Some((2167, 900)))[0].scu.is_none());
        assert!(split_card(Some("0"), Some((2400, 734)))[0].scu.is_none());
    }

    #[test]
    fn a_small_icon_label_left_of_the_name_is_not_the_name() {
        // Real Stileron card (#123): the icon's "Tng" label (11 px) sits 3 px above and left of
        // the name (25 px) and used to win as the first name line.
        let boxes = vec![
            tb("Teg", 92, 642, 107, 653),
            tb("STILERON", 130, 645, 233, 670),
            tb("OUT OF STOCK", 130, 675, 250, 695),
            tb("0 SCU", 470, 645, 560, 670),
            tb("¤140,000/SCU", 450, 675, 560, 695),
            tb("AVAILABLE CARGO SIZE (SCU)", 300, 760, 560, 780),
        ];
        let rows = read_rows(&boxes);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(rows[0].name, "STILERON");
        assert_eq!(rows[0].level.unwrap().value, 1);
        assert_eq!(rows[0].scu.unwrap().value, 0);
    }

    #[test]
    fn an_icon_label_does_not_move_the_text_column_of_a_long_name() {
        // The label's x0 must not count as the column's left edge: this name starts at 130 and
        // reaches into the quantity column, which only a name at the column's edge may do.
        let boxes = vec![
            tb("Tng", 92, 642, 107, 653),
            tb("RECYCLED MATERIAL COMPOSITE", 130, 645, 470, 670),
            tb("VERY LOW INVENTORY", 130, 675, 300, 695),
            tb("12 SCU", 450, 645, 560, 670),
            tb("¤6,000/SCU", 450, 675, 560, 695),
            tb("AVAILABLE CARGO SIZE (SCU)", 300, 760, 560, 780),
        ];
        let rows = read_rows(&boxes);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(rows[0].name, "RECYCLED MATERIAL COMPOSITE");
    }

    #[test]
    fn level_merged_into_the_name_is_split_off_and_matches_the_plain_commodity() {
        let boxes = vec![
            tb("ALUMINUM OUT", 130, 100, 300, 130),
            tb("0 SCU", 470, 100, 560, 130),
            tb("¤3,800/SCU", 450, 135, 560, 160),
            tb("AVAILABLE CARGO SIZE (SCU)", 300, 200, 560, 220),
            tb("OURATITE VERY LOH INVENTORY", 130, 300, 400, 330),
            tb("11 SCU", 470, 300, 560, 330),
            tb("¤45,000/SCU", 450, 335, 560, 360),
            tb("AVAILABLE CARGO SIZE (SCU)", 300, 400, 560, 420),
        ];
        let rows = read_rows(&boxes);
        assert_eq!(rows[0].name, "ALUMINUM");
        assert_eq!(rows[0].level.unwrap().value, 1);
        assert_eq!(rows[1].name, "OURATITE");
        assert_eq!(rows[1].level.unwrap().value, 2);
        let uex = [
            (0, "Aluminum (Ore)".to_string()),
            (1, "Aluminum".to_string()),
        ];
        assert_eq!(match_name(&rows[0].name, &uex), Some((1, 1.0)));
    }

    #[test]
    fn cards_split_on_cargo_lines_with_two_line_names_and_headers() {
        let boxes = vec![
            // Top card cut off: only its buttons show.
            tb("1", 240, 10, 260, 40),
            tb("32", 520, 10, 560, 40),
            tb("Ship Ammunition -", 180, 110, 420, 140),
            tb("SHOP QUANTITY", 480, 115, 610, 135),
            tb("Size 2", 180, 145, 260, 175),
            tb("12,000 SCU", 480, 140, 610, 170),
            tb("x7,126/SCU", 510, 175, 625, 200),
            tb("Max Inventory", 185, 190, 330, 215),
            tb("AVAILABLE CARGO SIZE (SCU)", 400, 240, 650, 260),
            tb("16", 510, 270, 540, 300),
            tb("NO DEMAND", 30, 330, 150, 355),
            tb("PARTY FAVORS", 125, 375, 285, 405),
            tb("200 SCU", 465, 375, 560, 405),
            tb("MAX INVENTORY", 125, 405, 265, 425),
            tb("¤5,100/SCU", 450, 405, 560, 430),
            tb("AVAILABLE", 320, 450, 420, 470),
            tb("CARGO SIZE (SCU]", 420, 450, 570, 470),
            // Bottom card cut off before its price.
            tb("SHIP AMMUNITION -", 120, 600, 330, 630),
            tb("SHOP QUANTITY", 400, 600, 510, 620),
        ];
        let rows = read_rows(&boxes);
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(rows[0].name, "Ship Ammunition - Size 2");
        assert_eq!(rows[0].scu.unwrap().value, 12_000);
        assert_eq!(rows[0].level.unwrap().value, 7);
        assert_eq!(rows[0].prices.last().unwrap().value, 7_126);
        assert_eq!(rows[1].name, "PARTY FAVORS");
        assert_eq!(rows[1].prices[0].value, 5_100);
    }

    #[test]
    fn a_cargo_line_the_ocr_shredded_still_splits_the_cards() {
        // Real Area 18 panel: "AVAII" "LABLE" "CARG0" "SIZE" "[SCU]" and a name holding "med".
        let boxes = vec![
            tb("STIMS", 1806, 402, 1871, 426),
            tb("0 SCU", 2144, 401, 2213, 428),
            tb("OUT OF STOCK", 1806, 431, 1929, 451),
            tb("5,000/SCU", 2105, 434, 2213, 454),
            tb("AVAII", 1991, 475, 2031, 485),
            tb("LABLE", 2028, 473, 2070, 486),
            tb("CARG0", 2076, 472, 2125, 488),
            tb("SIZE", 2130, 473, 2164, 486),
            tb("[SCU]", 2176, 473, 2217, 488),
            tb("ASTATINE", 1806, 573, 1908, 596),
            tb("0 SCU", 2144, 571, 2212, 596),
            tb("OUT OF STOCK", 1806, 601, 1929, 620),
            tb("3,500/SCU", 2106, 605, 2213, 621),
            tb("AVAILABLE CARGO SIZE", 1989, 643, 2169, 658),
            tb("MEDICAL SUPPLIES", 1805, 927, 2010, 953),
            tb("0 SCU", 2144, 926, 2212, 951),
            tb("OUT OF STOCK", 1806, 957, 1931, 977),
            tb("5,500/SCU", 2105, 957, 2214, 977),
            tb("AVAILABLE CARGO SIZE", 1990, 997, 2170, 1011),
            // The name reaches into the price column; the quantity is split into "0" and "SCU".
            tb("YEAR OF THE RAT ENVELOPE", 1808, 1100, 2107, 1130),
            tb("0", 2148, 1103, 2163, 1125),
            tb("SCU", 2167, 1103, 2212, 1125),
            tb("OUT OF STOCK", 1806, 1135, 1931, 1155),
            tb("2,200,000/ScU", 2064, 1135, 2213, 1157),
            tb("AVAILABLE CARGO SIZE", 1988, 1180, 2170, 1195),
        ];
        let rows = read_rows(&boxes);
        let names: Vec<_> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "STIMS",
                "ASTATINE",
                "MEDICAL SUPPLIES",
                "YEAR OF THE RAT ENVELOPE"
            ]
        );
        assert_eq!(rows[1].prices[0].value, 3_500);
        assert_eq!(rows[2].level.unwrap().value, 1);
        assert_eq!(rows[3].prices[0].value, 2_200_000);
    }

    #[test]
    fn out_of_stock_header_above_the_name_is_not_the_level() {
        let boxes = vec![
            tb("OUT OF STOCK", 10, 0, 150, 20),
            tb("Helium", 100, 50, 200, 80),
            tb("0 SCU", 400, 50, 480, 80),
            tb("Low Inventory", 100, 85, 230, 105),
            tb("¤1,000/SCU", 380, 85, 480, 105),
            tb("AVAILABLE CARGO SIZE (SCU)", 300, 140, 480, 160),
        ];
        let rows = read_rows(&boxes);
        assert_eq!(rows[0].name, "Helium");
        assert_eq!(rows[0].level.unwrap().value, 3);
    }

    #[test]
    fn overlay_text_in_the_price_column_is_not_part_of_the_name() {
        let boxes = vec![
            tb("WASTE", 1918, 640, 1998, 674),
            tb("250,000 SCU", 2224, 664, 2384, 690),
            tb("MAX INVENTORY", 1916, 680, 2072, 698),
            tb("CERBERUS20A32/SCU", 2208, 698, 2386, 728),
            tb("LARGE HANGAR", 2218, 722, 2322, 740),
            tb("AVAILABLE CARGO SIZE (SCU)", 2124, 742, 2390, 760),
        ];
        let rows = read_rows(&boxes);
        assert_eq!(rows[0].name, "WASTE");
        assert!(
            rows[0].prices.is_empty(),
            "unreadable price stays empty: {rows:?}"
        );
    }

    #[test]
    fn merged_name_and_quantity_box_yields_both_name_and_scu() {
        let boxes = vec![
            tb("ConstructionMaterial247 SCU", 179, 343, 619, 385),
            tb("Low Inventory", 191, 390, 336, 415),
            tb("只11.000/SCU", 499, 387, 625, 413),
            tb("AVAILABLECARGO SIZE (SCU)", 405, 443, 644, 467),
        ];
        let rows = read_rows(&boxes);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(rows[0].name, "ConstructionMaterial");
        let scu = rows[0].scu.unwrap();
        assert_eq!(scu.value, 247);
        // Split off a merged box, so flagged (#96).
        assert!(scu.confidence < 0.8, "{scu:?}");
        assert_eq!(
            rows[0].level,
            Some(Read {
                value: 3,
                confidence: 1.0
            })
        );
        assert_eq!(rows[0].prices[0].value, 11_000);
    }

    #[test]
    fn a_quantity_split_off_a_merged_box_is_flagged() {
        // Real Area 18 read (#96): "Recycled Material Composite" is drawn over "212 SCU", so
        // the OCR text holds only "…COMPOSITH2 SCU". The "2" reads cleanly but is the last
        // digit of three; the player has to check it.
        let rows = read_rows(&[
            tb("AVAILABLE", 1988, 626, 2077, 644),
            tb("CARGO SIZE", 2074, 628, 2169, 641),
            tb("2", 1966, 659, 1982, 677),
            tb("32", 2191, 663, 2212, 677),
            tb("RECYCLED MATERIAL COMPOSITH2 SCU", 1805, 725, 2212, 752),
            tb("VERY LOW INVENTORY", 1803, 756, 1988, 776),
            tb("6,000/SCU", 2105, 758, 2213, 777),
            tb("CARG0", 2073, 796, 2125, 812),
            tb("SIZE", 2126, 797, 2165, 809),
        ]);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        let scu = rows[0].scu.unwrap();
        assert_eq!(scu.value, 2);
        assert!(scu.confidence < 0.8, "flagged for the player: {scu:?}");
    }

    #[test]
    fn a_card_cut_off_at_the_top_is_no_row() {
        // Real Starlight Service panel (#49): only the level and the cut price line show.
        let boxes = vec![
            tb("IOut of Stock", 128, 125, 261, 157),
            tb("HCUUUISLU", 440, 133, 545, 150),
            tb("AVAILABLECARGO SIZE (SCU)", 336, 176, 558, 199),
            tb("Tin", 157, 276, 203, 308),
            tb("0 SCU", 497, 280, 565, 305),
            tb("Out of Stock", 156, 316, 279, 339),
            tb("只3.800/SCU", 461, 315, 570, 337),
            tb("AVAILABLECARGO SIZE(SCU)", 356, 367, 583, 388),
        ];
        let rows = read_rows(&boxes);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(rows[0].name, "Tin");
    }

    #[test]
    fn a_card_with_quantity_and_price_but_no_usable_name_stays_for_the_player() {
        // Real Starlight Service sell tab (#97): "Tin" read as "in", under 3 letters.
        let card = |name: &str, qty: &str, price: &str| {
            read_rows(&[
                tb(name, 157, 276, 203, 308),
                tb(qty, 497, 280, 565, 305),
                tb("Out of Stock", 156, 316, 279, 339),
                tb(price, 461, 315, 570, 337),
                tb("AVAILABLECARGO SIZE(SCU)", 356, 367, 583, 388),
            ])
        };
        let rows = card("in", "0 SCU", "只3.800/SCU");
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(rows[0].name, "");
        assert_eq!(rows[0].scu.unwrap().value, 0);
        assert_eq!(rows[0].prices[0].value, 3_800);
        // Without both numbers it is only stray marks.
        assert!(card("in", "5", "只3.800/SCU").is_empty());
        assert!(card("in", "0 SCU", "3.800").is_empty());
    }

    #[test]
    fn a_whole_top_card_with_unread_numbers_stays_for_the_player() {
        let rows = read_rows(&[
            tb("Argon", 157, 276, 230, 308),
            tb("Out of Stock", 156, 316, 279, 339),
            tb("只00/SCU", 461, 315, 570, 337),
            tb("AVAILABLE CARGO SIZE (SCU)", 356, 367, 583, 388),
        ]);
        assert_eq!(rows.len(), 1, "{rows:#?}");
    }

    #[test]
    fn a_name_drawn_over_the_quantity_reads_out_of_stock_as_zero_to_be_checked() {
        // Real reads of "Recycled Material Composite" + "0 SCU" (#49).
        let card = |name: &str, level: &str| {
            read_rows(&[
                tb(name, 174, 534, 603, 569),
                tb(level, 177, 576, 304, 602),
                tb("只7.700/SCU", 495, 574, 609, 600),
                tb("AVAILABLECARGOSIZE (SCU)", 385, 631, 622, 653),
            ])
        };
        for name in ["RecycledMaterial Compoi$eU", "Recycled Material Compo9i6eU"] {
            let scu = card(name, "Out of Stock")[0].scu.expect(name);
            assert_eq!(scu.value, 0, "{name}");
            assert!(scu.confidence < 0.8, "a guess gets flagged");
        }
        // With stock, the hidden number is anyone's guess; a name without the SCU's tail is
        // only long.
        assert!(
            card("Recycled Material Compo9i6eU", "Low Inventory")[0]
                .scu
                .is_none()
        );
        assert!(
            card("Recycled Material Composite", "Out of Stock")[0]
                .scu
                .is_none()
        );
    }

    #[test]
    fn a_garbled_level_line_glued_to_the_name_is_split_off() {
        // Real read of "Nitrogen" + "Very High Inventory" (#49).
        let rows = read_rows(&[
            tb("Nitrogen ery H₁gh Inventory", 165, 440, 360, 505),
            tb("1,701 SCU", 468, 475, 585, 500),
            tb("¤2,439/SCU", 483, 508, 592, 532),
            tb("AVAILABLE CARGO SIZE (SCU)", 373, 553, 606, 573),
        ]);
        assert_eq!(rows[0].name, "Nitrogen");
        assert_eq!(rows[0].level.unwrap().value, 6);
    }

    #[test]
    fn names_match_despite_misreads_but_not_across_sizes() {
        let uex: Vec<(u32, String)> = [
            "Processed Food",
            "Ship Ammunition - Size 2",
            "Ship Ammunition - Size 3",
            "Terra Gateway",
            "Waste",
        ]
        .iter()
        .enumerate()
        .map(|(i, n)| (i as u32, n.to_string()))
        .collect();
        assert_eq!(match_name("PROCESSED FO0D", &uex).unwrap().0, 0);
        assert_eq!(
            match_name("Ship Ammunition - Size 3", &uex).unwrap(),
            (2, 1.0)
        );
        assert_eq!(match_name("TERRA GATEVAY", &uex).unwrap().0, 3);
        assert_eq!(match_name("DRAKE IRONCLAD ASSAULT", &uex), None);
    }

    #[test]
    fn look_alike_size_digit_and_tie_handling() {
        // Seven sizes plus "Ship Ammunition" and "Waste"
        let uex: Vec<(u32, String)> = [
            "Ship Ammunition",
            "Ship Ammunition - Size 1",
            "Ship Ammunition - Size 2",
            "Ship Ammunition - Size 3",
            "Ship Ammunition - Size 4",
            "Ship Ammunition - Size 5",
            "Ship Ammunition - Size 6",
            "Ship Ammunition - Size 7",
            "Waste",
        ]
        .iter()
        .enumerate()
        .map(|(i, n)| (i as u32, n.to_string()))
        .collect();

        // "Sizeb" -> should match Size 6 at score 1.0 (b looks like 6)
        assert_eq!(
            match_name("Ship Ammunition - Sizeb", &uex).unwrap(),
            (6, 1.0)
        );

        // "Size l" -> should match Size 1 at score 1.0 (l looks like 1)
        assert_eq!(
            match_name("Ship Ammunition - Size l", &uex).unwrap(),
            (1, 1.0)
        );

        // "Size?" -> no match (not a look-alike, tie between all sizes)
        assert_eq!(match_name("Ship Ammunition - Size?", &uex), None);

        // Exact match unchanged
        assert_eq!(
            match_name("Ship Ammunition - Size 3", &uex).unwrap(),
            (3, 1.0)
        );

        // Duplicate same-name entries: "Levsk1" still matches (not a tie)
        let dup: Vec<(u32, String)> = ["Levski", "Levski"]
            .iter()
            .enumerate()
            .map(|(i, n)| (i as u32, n.to_string()))
            .collect();
        assert_eq!(match_name("Levsk1", &dup).unwrap().0, 0);
    }

    #[test]
    fn near_names_are_ties_and_near_misses() {
        let uex: Vec<(u32, String)> = ["Taranite", "Laranite", "Caranite", "Pitambu"]
            .iter()
            .enumerate()
            .map(|(i, n)| (i as u32, n.to_string()))
            .collect();
        let ids = |read| {
            near_names(read, &uex)
                .iter()
                .map(|n| n.0)
                .collect::<Vec<_>>()
        };
        // One letter from three names: a tie.
        assert_eq!(ids("aranite"), [0, 1, 2]);
        // Extra OCR text: 0.70, under NAME_MATCH_MIN.
        assert_eq!(near_names("Pitambu ENE", &uex), [(3, 0.7)]);
        assert!(ids("Laranite").is_empty(), "matched");
        assert!(ids("Widgets").is_empty(), "too far");
    }
}
