//! Finds the Shop Inventory panel in a screenshot. The panel moves and scales
//! with where the player stands, so a fixed crop can't work. OCR reads two
//! regions where the terminal's text always is: the right part at full
//! resolution (the panel's anchors "SHOP INVENTORY", "Buy", "Local Market
//! Value", and its rows) and the top-left corner shrunk (the station name under
//! "YOUR INVENTORIES"). The anchors then fix the panel's edges and tab.

use image::RgbImage;
use image::imageops::{self, FilterType};

use super::ocr::{Ocr, OcrError, TextBox};

/// Height the station corner is scaled to, as if the whole screenshot were this
/// tall. 720 read the station name on all 134 terminal screenshots tested (576 missed 4).
pub const FIND_HEIGHT: u32 = 720;

/// Regions as fractions of the screenshot (x0, y0, x1, y1). On all 464 terminal
/// screenshots tested the panel's left edge sat at 59-71% of the width and its top
/// at 10-26% of the height. Reading only these cut a Scan from ~5 s to ~1.7 s with
/// the game running (issue #4); the 3D scene in the middle costs OCR time for nothing.
const SHOP_REGION: [f32; 4] = [0.55, 0.05, 1.0, 1.0];
const STATION_REGION: [f32; 4] = [0.0, 0.0, 0.45, 0.45];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// "Buy": what the player pays.
    Buy,
    /// "Local Market Value": what the Terminal pays the player.
    Sell,
}

/// A pixel rectangle, `x1`/`y1` exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Located {
    /// The panel in full-resolution pixels, starting below CURRENT BALANCE.
    pub panel: Rect,
    /// `None` when the tab colors don't tell (flag it in review).
    pub tab: Option<Tab>,
    /// Raw text under "YOUR INVENTORIES": the station, or a ship the player
    /// picked there for auto-unloading. Matched against UEX later.
    pub inventory: Option<String>,
}

/// Reads a region of the screenshot, shrunk by `scale` (<= 1), with boxes in
/// full-resolution screenshot coordinates.
fn read_region(
    ocr: &dyn Ocr,
    shot: &RgbImage,
    [x0, y0, x1, y1]: [f32; 4],
    scale: f32,
) -> Result<Vec<TextBox>, OcrError> {
    let (w, h) = (shot.width() as f32, shot.height() as f32);
    let (px, py) = ((x0 * w) as u32, (y0 * h) as u32);
    let mut region =
        imageops::crop_imm(shot, px, py, ((x1 - x0) * w) as u32, ((y1 - y0) * h) as u32).to_image();
    if scale < 1.0 {
        region = imageops::resize(
            &region,
            ((region.width() as f32 * scale) as u32).max(1),
            ((region.height() as f32 * scale) as u32).max(1),
            FilterType::Triangle,
        );
    }
    Ok(ocr
        .read(&region)?
        .into_iter()
        .map(|b| TextBox {
            x0: b.x0 / scale + px as f32,
            y0: b.y0 / scale + py as f32,
            x1: b.x1 / scale + px as f32,
            y1: b.y1 / scale + py as f32,
            ..b
        })
        .collect())
}

/// Finds the panel and returns it with the OCR boxes inside it (screenshot
/// coordinates); `None` if it isn't a terminal screenshot.
pub fn locate(ocr: &dyn Ocr, shot: &RgbImage) -> Result<Option<(Located, Vec<TextBox>)>, OcrError> {
    let mut boxes = read_region(ocr, shot, SHOP_REGION, 1.0)?;
    let shop = boxes.len();
    // No anchors: not a terminal screenshot, so skip the station corner.
    if locate_in(&boxes, shot).is_none() {
        return Ok(None);
    }
    let scale = (FIND_HEIGHT as f32 / shot.height() as f32).min(1.0);
    boxes.extend(read_region(ocr, shot, STATION_REGION, scale)?);
    let Some(located) = locate_in(&boxes, shot) else {
        return Ok(None);
    };
    let r = located.panel;
    let inside = boxes[..shop]
        .iter()
        .filter(|b| {
            b.x0 >= r.x0 as f32 && b.y0 >= r.y0 as f32 && b.x1 <= r.x1 as f32 && b.y1 <= r.y1 as f32
        })
        .cloned()
        .collect();
    Ok(Some((located, inside)))
}

/// Letters only, upper case: OCR spacing and stray marks don't matter.
fn key(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

// shortcut: anchors are the English labels; non-English clients need the
// translated ones from global.ini (Phase 2, last step).
fn is_market_value(k: &str) -> bool {
    // "ocal Market" is a common partial read of "Local Market Value".
    k.contains("OCALMARK") || k.contains("MARKETVAL")
}

fn is_buy(k: &str) -> bool {
    k == "BUY"
}

fn is_shop_inventory(k: &str) -> bool {
    k.contains("SHOPINVENT")
}

/// The panel geometry and tab from the finding pass's boxes (full-resolution coordinates).
pub fn locate_in(boxes: &[TextBox], shot: &RgbImage) -> Option<Located> {
    let keyed: Vec<(String, &TextBox)> = boxes.iter().map(|b| (key(&b.text), b)).collect();
    let market = keyed
        .iter()
        .find(|(k, _)| is_market_value(k))
        .map(|(_, b)| *b);
    let buy = keyed.iter().find(|(k, _)| is_buy(k)).map(|(_, b)| *b);
    let header = keyed
        .iter()
        .find(|(k, _)| is_shop_inventory(k))
        .map(|(_, b)| *b);
    let anchors: Vec<&TextBox> = [market, buy, header].into_iter().flatten().collect();
    if anchors.is_empty() {
        return None;
    }

    // Text height scales with the panel, and unlike width it survives partial reads.
    let mut heights: Vec<f32> = anchors.iter().map(|b| b.y1 - b.y0).collect();
    heights.sort_by(f32::total_cmp);
    let h = heights[heights.len() / 2].max(1.0);

    let left = anchors.iter().map(|b| b.x0).fold(f32::MAX, f32::min) - 1.5 * h;
    let top = anchors.iter().map(|b| b.y0).fold(f32::MAX, f32::min) - 0.5 * h;
    // The panel's own text (quantities, prices, levels) marks its right and bottom edges.
    // 30 text heights is wider than any panel seen; it keeps far-right HUD text out.
    let content: Vec<&TextBox> = boxes
        .iter()
        .filter(|b| b.x0 >= left && b.y0 >= top && b.x0 < left + 30.0 * h)
        .collect();
    let right = content.iter().map(|b| b.x1).fold(left, f32::max) + 1.5 * h;
    let bottom = content.iter().map(|b| b.y1).fold(top, f32::max) + 1.5 * h;

    let clamp = |v: f32, max: u32| v.clamp(0.0, max as f32) as u32;
    let panel = Rect {
        x0: clamp(left, shot.width()),
        y0: clamp(top, shot.height()),
        x1: clamp(right, shot.width()),
        y1: clamp(bottom, shot.height()),
    };
    if panel.x1 <= panel.x0 || panel.y1 <= panel.y0 {
        return None;
    }

    Some(Located {
        panel,
        tab: tab(shot, market, buy, header),
        inventory: inventory_name(&keyed),
    })
}

/// The selected tab is filled: measured 97–118 mean brightness vs 62–73 for
/// the other one on real screenshots (both terminal styles).
fn tab(
    shot: &RgbImage,
    market: Option<&TextBox>,
    buy: Option<&TextBox>,
    header: Option<&TextBox>,
) -> Option<Tab> {
    let market = market?;
    // Without a "Buy" read, measure the strip left of "Local Market Value" where the Buy tab sits.
    let buy_area = match buy {
        Some(b) => (b.x0, b.y0, b.x1, b.y1),
        None => {
            let w = market.y1 - market.y0;
            let x0 = header.map_or(market.x0 - 4.0 * w, |h| h.x0);
            (x0, market.y0, market.x0 - w, market.y1)
        }
    };
    let b = brightness(shot, buy_area)?;
    let m = brightness(shot, (market.x0, market.y0, market.x1, market.y1))?;
    // Too close to call: better to ask the player than to guess.
    if (b - m).abs() < 15.0 {
        return None;
    }
    Some(if b > m { Tab::Buy } else { Tab::Sell })
}

fn brightness(shot: &RgbImage, (x0, y0, x1, y1): (f32, f32, f32, f32)) -> Option<f32> {
    let (x0, y0) = (x0.max(0.0) as u32, y0.max(0.0) as u32);
    let (x1, y1) = (
        (x1.max(0.0) as u32).min(shot.width()),
        (y1.max(0.0) as u32).min(shot.height()),
    );
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (mut sum, mut n) = (0u64, 0u64);
    for y in y0..y1 {
        for x in x0..x1 {
            let [r, g, b] = shot.get_pixel(x, y).0;
            sum += (r as u64 * 299 + g as u64 * 587 + b as u64 * 114) / 1000;
            n += 1;
        }
    }
    Some(sum as f32 / n as f32)
}

/// The first line under "YOUR INVENTORIES" in the same column.
fn inventory_name(keyed: &[(String, &TextBox)]) -> Option<String> {
    let label = keyed
        .iter()
        .find(|(k, _)| k.contains("INVENTORIES"))
        .map(|(_, b)| *b)?;
    let h = label.y1 - label.y0;
    keyed
        .iter()
        // Older patches list categories under the station; when the station isn't read,
        // the first category must not stand in for it.
        // Matched loosely: they are often misread ("ND DEMANC").
        .filter(|(k, _)| {
            !(k.contains("DEMAN")
                || k.contains("STOCK")
                || k.contains("CANNOTSELL")
                || k.contains("SUBCAT"))
        })
        .map(|(_, b)| *b)
        .filter(|b| {
            b.y0 > label.y1 - 2.0
                && b.y0 < label.y1 + 3.0 * h
                && b.x0 < label.x1 + 4.0 * h
                && b.x1 > label.x0 - 2.0 * h
        })
        .min_by(|a, b| a.y0.total_cmp(&b.y0))
        .map(|b| b.text.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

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

    /// Boxes as the finding pass read ScreenShot-2026-11-22_22-08-59 (2560×1440, red, Sell tab).
    fn megumi() -> Vec<TextBox> {
        vec![
            tb("YOUR INVENTORIES", 308, 200, 516, 232),
            tb("MEGUMI REFUELING", 340, 250, 600, 282),
            tb("CURRENT BALANCE:", 1984, 104, 2208, 136),
            tb("7.787.444 aUEC", 2032, 134, 2216, 166),
            tb("SHOP INVENTORY", 1716, 210, 1902, 238),
            tb("Buy", 1738, 258, 1800, 294),
            tb("Local Market Value", 1926, 260, 2220, 294),
            tb("O SCU", 2194, 358, 2272, 388),
            tb("84,300/SCU", 2160, 394, 2278, 418),
            tb("Lindinium", 1900, 1040, 2066, 1074),
            tb("846.000/SCU", 2270, 1080, 2410, 1110),
        ]
    }

    fn fill(img: &mut RgbImage, b: &TextBox, v: u8) {
        for y in b.y0 as u32..b.y1 as u32 {
            for x in b.x0 as u32..b.x1 as u32 {
                img.put_pixel(x, y, Rgb([v, v, v]));
            }
        }
    }

    fn shot() -> RgbImage {
        RgbImage::from_pixel(2560, 1440, Rgb([60, 60, 60]))
    }

    #[test]
    fn panel_spans_the_shop_text_and_stays_below_the_balance() {
        let found = locate_in(&megumi(), &shot()).unwrap();
        let p = found.panel;
        assert!(p.x0 < 1716 && p.x0 > 1600, "{p:?}");
        assert!(p.y0 > 166 && p.y0 < 210, "balance must stay out: {p:?}");
        assert!(p.x1 > 2410 && p.y1 > 1110, "{p:?}");
        assert_eq!(found.inventory.as_deref(), Some("MEGUMI REFUELING"));
    }

    #[test]
    fn a_category_is_never_taken_for_the_station() {
        let mut boxes = megumi();
        for misread in ["IN DEMAND", "ND DEMANC"] {
            boxes[1] = tb(misread, 340, 250, 500, 282);
            assert_eq!(locate_in(&boxes, &shot()).unwrap().inventory, None);
        }
    }

    #[test]
    fn brighter_tab_is_the_selected_one() {
        let boxes = megumi();
        let (buy, market) = (&boxes[5], &boxes[6]);

        let mut sell = shot();
        fill(&mut sell, market, 110);
        assert_eq!(locate_in(&boxes, &sell).unwrap().tab, Some(Tab::Sell));

        let mut buying = shot();
        fill(&mut buying, buy, 110);
        assert_eq!(locate_in(&boxes, &buying).unwrap().tab, Some(Tab::Buy));

        // Same brightness: don't guess.
        assert_eq!(locate_in(&boxes, &shot()).unwrap().tab, None);
    }

    #[test]
    fn tab_without_a_buy_read_uses_the_strip_left_of_market_value() {
        let boxes: Vec<TextBox> = megumi().into_iter().filter(|b| b.text != "Buy").collect();
        let mut buying = shot();
        fill(&mut buying, &tb("", 1716, 260, 1900, 294), 110);
        assert_eq!(locate_in(&boxes, &buying).unwrap().tab, Some(Tab::Buy));
    }

    #[test]
    fn partial_market_value_read_still_anchors() {
        let boxes = vec![
            tb("ocal Market", 1882, 352, 2032, 384),
            tb("0 SCU", 2100, 450, 2180, 480),
        ];
        let found = locate_in(&boxes, &shot()).unwrap();
        assert!(found.panel.x0 < 1882 && found.panel.x1 > 2180);
        assert_eq!(found.inventory, None);
    }

    #[test]
    fn no_anchors_means_not_a_terminal_screenshot() {
        let boxes = vec![tb("Hangar 03", 100, 100, 300, 130)];
        assert_eq!(locate_in(&boxes, &shot()), None);
        assert_eq!(locate_in(&[], &shot()), None);
    }
}
