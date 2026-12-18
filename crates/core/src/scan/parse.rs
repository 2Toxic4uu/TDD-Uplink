//! Parses the OCR text of one commodity row card on a Terminal's Shop Inventory
//! panel ("Titanium / Medium Inventory / 3,760 SCU / ¤7,700/SCU").
//! Every field gets a confidence from 0.0 to 1.0 so the review screen can flag it.
//! Known misreads come from real screenshots (see PLAN.md, Phase 2).

/// A parsed value with how sure we are about it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Read<T> {
    pub value: T,
    pub confidence: f32,
}

impl<T> Read<T> {
    fn new(value: T, confidence: f32) -> Self {
        Self {
            value,
            confidence: confidence.clamp(0.0, 1.0),
        }
    }
}

/// Stock or Demand level as UEX numbers it (`status_buy` / `status_sell`):
/// 1 = Out of Stock … 7 = Maximum Inventory.
pub type Level = u8;

/// Above this, a quantity is treated as a misread. Real panels show up to 250,000 SCU (Waste).
const ABSURD_SCU: u32 = 1_000_000;

/// OCR letters that are really digits on the terminal font.
pub(crate) fn as_digit(c: char) -> Option<(char, bool)> {
    match c {
        '0'..='9' => Some((c, false)),
        'o' | 'O' | 'D' | 'Q' => Some(('0', true)),
        'l' | 'I' | 'i' | '|' | '!' => Some(('1', true)),
        'Z' | 'z' => Some(('2', true)),
        'S' | 's' => Some(('5', true)),
        'G' | 'b' => Some(('6', true)),
        'B' => Some(('8', true)),
        _ => None,
    }
}

/// Reads an integer written with `,` or `.` thousands separators, fixing letters
/// misread for digits. Returns the number and how many characters had to be fixed.
fn read_integer(text: &str) -> Option<(u32, usize)> {
    let mut digits = String::new();
    let mut fixed = 0;
    for c in text.trim().chars() {
        match c {
            // The game never shows decimals here, so both are thousands separators.
            ',' | '.' | ' ' | '\'' => {}
            _ => {
                let (d, was_fixed) = as_digit(c)?;
                digits.push(d);
                fixed += usize::from(was_fixed);
            }
        }
    }
    if digits.is_empty() {
        return None;
    }
    digits.parse().ok().map(|n| (n, fixed))
}

/// An integer, or the short form older patches used ("3.78399991K" = 3,784, seen on
/// 2026-02 screenshots): there the dot is a decimal point, with float noise behind it.
fn read_amount(text: &str) -> Option<(u32, usize)> {
    let t = text.trim();
    let (number, scale) = match t.chars().last() {
        Some('K' | 'k') => (&t[..t.len() - 1], 1e3),
        Some('M') => (&t[..t.len() - 1], 1e6),
        _ => return read_integer(t),
    };
    let mut decimal = String::new();
    let mut fixed = 0;
    for c in number.trim().chars() {
        if c == '.' {
            decimal.push('.');
        } else {
            let (d, was_fixed) = as_digit(c)?;
            decimal.push(d);
            fixed += usize::from(was_fixed);
        }
    }
    let v: f64 = decimal.parse().ok()?;
    let n = (v * scale).round();
    (n < f64::from(u32::MAX)).then_some((n as u32, fixed))
}

fn confidence_after_fixes(fixed: usize) -> f32 {
    1.0 - 0.25 * fixed as f32
}

/// "3,760 SCU", "0 SCU", "o SCU" (o read for 0).
pub fn parse_quantity(text: &str) -> Option<Read<u32>> {
    let t = text.trim();
    let number = if t.len() >= 3 && t.as_bytes()[t.len() - 3..].eq_ignore_ascii_case(b"scu") {
        &t[..t.len() - 3]
    } else {
        t
    };
    let (n, fixed) = read_integer(number)?;
    let mut confidence = confidence_after_fixes(fixed);
    if n > ABSURD_SCU {
        confidence = confidence.min(0.1);
    }
    Some(Read::new(n, confidence))
}

/// Splits a box where the commodity name ran straight into the quantity
/// (e.g. `"ConstructionMaterial247 SCU"` -> `("ConstructionMaterial", "247 SCU")`).
pub(crate) fn split_name_quantity(text: &str) -> Option<(&str, &str)> {
    let t = text.trim();
    if t.contains('/') || t.len() < 4 || !t.as_bytes()[t.len() - 3..].eq_ignore_ascii_case(b"scu") {
        return None;
    }
    let before_scu = t[..t.len() - 3].trim_end();
    if before_scu.is_empty() {
        return None;
    }

    let bytes = before_scu.as_bytes();
    let num_start = if bytes.last().is_some_and(u8::is_ascii_digit) {
        let mut i = bytes.len();
        while i > 0 {
            let b = bytes[i - 1];
            if b.is_ascii_digit()
                || (matches!(b, b',' | b'.' | b'\'') && i >= 2 && bytes[i - 2].is_ascii_digit())
            {
                i -= 1;
            } else {
                break;
            }
        }
        i
    } else if matches!(bytes.last(), Some(b'O' | b'o'))
        && bytes.len() >= 2
        && bytes[bytes.len() - 2].is_ascii_whitespace()
    {
        bytes.len() - 1
    } else {
        return None;
    };

    let name = before_scu[..num_start].trim_end();
    if name.is_empty() {
        return None;
    }
    Some((name, &t[num_start..]))
}

/// "¤7,700/SCU", "1.700/SCU". When the ¤ sign is missing, OCR may have read it as
/// a digit ("821000" for "¤21,000"): both readings are returned, best first.
pub fn parse_price(text: &str) -> Vec<Read<u32>> {
    // Everything after the slash is the unit, often misread ("/SCL", "/ScU", "/SC1").
    let t = text.split('/').next().unwrap_or("").trim();
    // The ¤ sign, or a character it was misread as ("x2,900"), comes first. Letters that
    // look like digits ("B,300") are not a sign.
    let (t, had_sign) = match t.chars().next() {
        Some(c) if c == '¤' || (as_digit(c).is_none() && !matches!(c, ',' | '.' | ' ')) => {
            (t[c.len_utf8()..].trim_start(), true)
        }
        _ => (t, false),
    };
    let Some((n, fixed)) = read_amount(t) else {
        return Vec::new();
    };
    // No Terminal sells for ¤0; a 0 means digits were lost (¤3 merged into one glyph in "只00").
    if n == 0 {
        return Vec::new();
    }
    let mut base = confidence_after_fixes(fixed);
    // A signed price below 100 likely lost a leading digit merged into the sign (e.g. ¤9 in "只10").
    if had_sign && n < 100 {
        base = base.min(0.5);
    }
    if had_sign {
        return vec![Read::new(n, base)];
    }
    let mut out = vec![Read::new(n, base * 0.6)];
    // The ¤ sign misread as a leading digit: also offer the number without it.
    let digits = t.chars().filter(|&c| as_digit(c).is_some()).count();
    if digits >= 2
        && let Some(first) = t.chars().next()
        && let Some((rest, fixed_rest)) = read_amount(&t[first.len_utf8()..])
    {
        out.push(Read::new(rest, confidence_after_fixes(fixed_rest) * 0.5));
    }
    out
}

/// Picks the price reading closest to a reference (e.g. the latest Reported Price),
/// so a stray leading digit loses to the plausible value.
pub fn pick_price(candidates: &[Read<u32>], reference: Option<u32>) -> Option<Read<u32>> {
    let Some(reference) = reference.filter(|r| *r > 0) else {
        return candidates.first().copied();
    };
    let distance = |v: u32| (f64::from(v.max(1)) / f64::from(reference)).ln().abs();
    candidates
        .iter()
        .min_by(|a, b| distance(a.value).total_cmp(&distance(b.value)))
        .copied()
}

/// "Out of Stock", "Medium Inventory", … to UEX's 1–7. Letters only, so stray
/// punctuation or spacing from OCR does not matter.
// All seven names confirmed on real Shop Inventory panels (2026-12-11).
pub fn parse_level(text: &str) -> Option<Read<Level>> {
    let t = level_key(text);
    if let Some(l) = exact_level(&t) {
        return Some(Read::new(l, 1.0));
    }
    // The fuzzy words below ("med", "low", "max", "high") also sit inside commodity names
    // ("Medical Supplies", "Golden Medmon"), so they only count with a piece of "inventory".
    let inventory = t.contains("inv") || t.contains("ven") || t.contains("tory");
    let level = match t.as_str() {
        _ if t.contains("outof") || t.contains("stock") => 1,
        _ if !inventory => return None,
        _ if t.contains("verylow") => 2,
        _ if t.contains("veryhigh") => 6,
        _ if t.contains("low") => 3,
        _ if t.contains("med") => 4,
        _ if t.contains("high") => 5,
        _ if t.contains("max") => 7,
        _ => return None,
    };
    Some(Read::new(level, 0.6))
}

/// Lower-case letters of a level phrase, with the OCR slips seen on the terminal font:
/// "×" for x, "0" for o, "₁" for i, "LOH" for "LOW".
fn level_key(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '×' => 'x',
            '0' => 'o',
            '₁' => 'i',
            c => c,
        })
        .filter(char::is_ascii_alphabetic)
        .collect::<String>()
        .to_ascii_lowercase()
        .replace("loh", "low")
}

fn exact_level(t: &str) -> Option<Level> {
    Some(match t {
        "out" | "outofstock" => 1,
        // "ery": the V of "Very" lost.
        "verylowinventory" | "erylowinventory" => 2,
        "lowinventory" => 3,
        "mediuminventory" => 4,
        "highinventory" => 5,
        "veryhighinventory" | "eryhighinventory" => 6,
        "maximuminventory" | "maxinventory" => 7,
        _ => return None,
    })
}

/// Splits a trailing level phrase ("OUT", "VERY LOW INVENTORY") off a name the OCR
/// merged it into. Whole words only and exact phrases, so "YELLOW" stays a name.
pub fn split_trailing_level(name: &str) -> (&str, Option<Read<Level>>) {
    // A whole level phrase is a level, not a name: "VERY LOW INVENTORY" isn't "VERY" + "LOW
    // INVENTORY".
    if exact_level(&level_key(name)).is_some() {
        return (name, None);
    }
    let words: Vec<(usize, &str)> = name
        .split_whitespace()
        .map(|w| (w.as_ptr() as usize - name.as_ptr() as usize, w))
        .collect();
    // Longest phrase is "VERY HIGH INVENTORY" / "OUT OF STOCK" (3 words).
    for n in (1..=3.min(words.len().saturating_sub(1))).rev() {
        let (start, _) = words[words.len() - n];
        if let Some(l) = exact_level(&level_key(&name[start..])) {
            return (name[..start].trim_end(), Some(Read::new(l, 1.0)));
        }
    }
    (name, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantities() {
        assert_eq!(parse_quantity("3,760 SCU"), Some(Read::new(3760, 1.0)));
        assert_eq!(parse_quantity("0 SCU"), Some(Read::new(0, 1.0)));
        // Real misread: "o SCU" for "0 SCU".
        assert_eq!(parse_quantity("o SCU"), Some(Read::new(0, 0.75)));
        assert_eq!(parse_quantity("247 scu"), Some(Read::new(247, 1.0)));
        assert_eq!(parse_quantity("SCU"), None);
    }

    #[test]
    fn commodity_names_with_a_level_word_are_not_levels() {
        assert_eq!(parse_level("MEDICAL SUPPLIES"), None);
        assert_eq!(parse_level("Golden Medmon"), None);
        assert_eq!(parse_level("High lnventory").unwrap().value, 5);
    }

    #[test]
    fn splits_merged_name_and_quantity() {
        assert_eq!(
            split_name_quantity("ConstructionMaterial247 SCU"),
            Some(("ConstructionMaterial", "247 SCU"))
        );
        assert_eq!(
            split_name_quantity("ConstructionMaterial247 scu"),
            Some(("ConstructionMaterial", "247 scu"))
        );
        assert_eq!(
            split_name_quantity("Ship Ammunition - Size 2 12,000 SCU"),
            Some(("Ship Ammunition - Size 2", "12,000 SCU"))
        );
        assert_eq!(
            split_name_quantity("Corundum O SCU"),
            Some(("Corundum", "O SCU"))
        );
        assert_eq!(split_name_quantity("247 SCU"), None);
        assert_eq!(split_name_quantity("¤11,000/SCU"), None);
        assert_eq!(split_name_quantity("Cargo SCU"), None);
    }

    #[test]
    fn absurd_quantities_get_very_low_confidence() {
        assert_eq!(parse_quantity("250,000 SCU"), Some(Read::new(250_000, 1.0)));
        let r = parse_quantity("3,760,000 SCU").unwrap();
        assert_eq!(r.value, 3_760_000);
        assert!(r.confidence <= 0.1);
    }

    #[test]
    fn prices() {
        assert_eq!(parse_price("¤7,700/SCU"), vec![Read::new(7700, 1.0)]);
        // Real misread: dot as thousands separator.
        assert_eq!(parse_price("¤1.700/SCU")[0].value, 1700);
        // Real misread: B for 8.
        let r = parse_price("¤B,300/SCU")[0];
        assert_eq!(r.value, 8300);
        assert!(r.confidence < 1.0);
        assert!(parse_price("/SCU").is_empty());
        // Older patches' short form, with float noise.
        assert_eq!(parse_price("¤3.78399991K/SCU")[0].value, 3784);
        assert_eq!(parse_price("¤63.90900039K/SCU")[0].value, 63909);
        assert_eq!(parse_price("¤1.2M/SCU")[0].value, 1_200_000);
        let c = parse_price("81.49100005K/SCU");
        assert_eq!((c[0].value, c[1].value), (81491, 1491));
        // Real misreads: ¤ read as "x", unit read as "ScU" or "SCL".
        assert_eq!(parse_price("x2,900/ScU"), vec![Read::new(2900, 1.0)]);
        assert_eq!(parse_price("¤5,100/SCL")[0].value, 5100);
        // Real misread: "¤300" with ¤3 merged into one glyph. The price is lost, not 0.
        assert!(parse_price("只00/SCU").is_empty());
        // Signed prices below 100: the ¤ sign merged with a lost leading digit.
        let r = parse_price("只10/SCU")[0];
        assert_eq!(r.value, 10);
        assert!(r.confidence < 0.8);
        let r = parse_price("只30/SCU")[0];
        assert_eq!(r.value, 30);
        assert!(r.confidence < 0.8);
        // Signed prices 100+ stay at full confidence.
        let r = parse_price("X420/SCU")[0];
        assert_eq!(r.value, 420);
        assert_eq!(r.confidence, 1.0);
        // "只26.000" = ¤26,000 (26 thousand): 26000 >= 100 so confidence 1.0
        let r = parse_price("只26.000/SCU")[0];
        assert_eq!(r.value, 26000);
        assert_eq!(r.confidence, 1.0);
        // "只1.8BL1" is garbage, not a price.
        assert!(parse_price("只1.8BL1/SCU").is_empty());
    }

    #[test]
    fn stray_leading_digit_resolved_by_reference_price() {
        // Real misread: "821000" for "¤21,000".
        let c = parse_price("821000/SCU");
        assert_eq!(
            c.iter().map(|r| r.value).collect::<Vec<_>>(),
            vec![821_000, 21_000]
        );
        assert_eq!(pick_price(&c, Some(20_500)).unwrap().value, 21_000);
        // Without a reference, the literal reading comes first but is not trusted.
        let first = pick_price(&c, None).unwrap();
        assert_eq!(first.value, 821_000);
        assert!(first.confidence < 1.0);
    }

    #[test]
    fn level_phrase_is_split_off_a_merged_name() {
        let lvl = |t: &str| split_trailing_level(t).1.map(|l| l.value);
        for n in ["QUARTZ", "IRON", "ALUMINUM", "TITANIUM", "ASLARITE"] {
            assert_eq!(
                split_trailing_level(&format!("{n} OUT")),
                (n, Some(Read::new(1, 1.0)))
            );
        }
        assert_eq!(split_trailing_level("CARBON-SILK 0UT").0, "CARBON-SILK");
        assert_eq!(
            split_trailing_level("OURATITE VERY LOH INVENTORY"),
            ("OURATITE", Some(Read::new(2, 1.0)))
        );
        assert_eq!(lvl("AGRICULTURAL SUPPLIES OUT OF STOCK"), Some(1));
        assert_eq!(lvl("IRON MAX INVENTORY"), Some(7));
        // Real misread: the V lost and "i" read as "₁" (#49).
        assert_eq!(
            split_trailing_level("Nitrogen ery H₁gh Inventory"),
            ("Nitrogen", Some(Read::new(6, 1.0)))
        );
        assert_eq!(parse_level("ery Low Inventory").unwrap().value, 2);
        // Nothing to strip: plain names, look-alike words, a name that is only a phrase.
        assert_eq!(split_trailing_level("YELLOW"), ("YELLOW", None));
        assert_eq!(split_trailing_level("OUT"), ("OUT", None));
        assert_eq!(
            split_trailing_level("VERY LOW INVENTORY"),
            ("VERY LOW INVENTORY", None)
        );
        assert_eq!(
            split_trailing_level("Ship Ammunition - Size 2"),
            ("Ship Ammunition - Size 2", None)
        );
    }

    #[test]
    fn levels() {
        assert_eq!(parse_level("Out of Stock"), Some(Read::new(1, 1.0)));
        assert_eq!(parse_level("Medium Inventory"), Some(Read::new(4, 1.0)));
        assert_eq!(parse_level("Very High Inventory").unwrap().value, 6);
        assert_eq!(parse_level("Maximum Inventory").unwrap().value, 7);
        // OCR noise: still found, but flagged.
        let r = parse_level("Medlum lnventory.").unwrap();
        assert_eq!(r.value, 4);
        assert!(r.confidence < 1.0);
        assert_eq!(parse_level("¤7,700"), None);
        // Real misread: × for x.
        assert_eq!(parse_level("Ma× Inventory").unwrap().value, 7);
    }

    /// Text exactly as PP-OCRv6 Small read a real Shop Inventory panel (2026-11-22).
    #[test]
    fn real_ocr_output_of_one_panel() {
        assert_eq!(parse_quantity("O SCU").unwrap().value, 0);
        assert_eq!(parse_quantity("3,760 SCU"), Some(Read::new(3760, 1.0)));
        assert_eq!(parse_level("Medium Inventory").unwrap().value, 4);
        // ¤ dropped entirely.
        assert_eq!(
            pick_price(&parse_price("4,300/SCU"), Some(4_300))
                .unwrap()
                .value,
            4_300
        );
        assert_eq!(parse_price("7.700/SCU")[0].value, 7_700);
        // ¤ read as 8: "¤12,000" and "¤46,000".
        assert_eq!(
            pick_price(&parse_price("812.000/SCU"), Some(12_500))
                .unwrap()
                .value,
            12_000
        );
        assert_eq!(
            pick_price(&parse_price("846.000/SCU"), Some(45_000))
                .unwrap()
                .value,
            46_000
        );
    }
}
