//! Row reading with the real OCR engine, scored against the test panels' expected values.

use std::path::PathBuf;

use uplink_core::scan::image;
use uplink_core::scan::ocr::Ocr;
use uplink_core::scan::parse::pick_price;
use uplink_core::scan::rows::{match_name, read_rows};
use uplink_ocr::PpOcr;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn reads_the_rows_of_every_test_panel() {
    let ocr = PpOcr::load(&root().join("src-tauri/resources/ocr"), None).unwrap();
    let dir = root().join("crates/core/tests/fixtures/scans");
    let mut panels = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "jpg") {
            let expected: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(path.with_extension("json")).unwrap(),
            )
            .unwrap();
            panels.push((path, expected));
        }
    }
    // Stands in for UEX's commodity list: every name in the test set.
    let mut names: Vec<(usize, String)> = Vec::new();
    for (_, e) in &panels {
        for r in e["rows"].as_array().unwrap() {
            let n = r["commodity"].as_str().unwrap().to_string();
            if !names.iter().any(|(_, m)| *m == n) {
                names.push((names.len(), n));
            }
        }
    }

    let (mut total, mut named, mut scu, mut level, mut price, mut extra) = (0, 0, 0, 0, 0, 0);
    let mut misses = Vec::new();
    for (path, expected) in &panels {
        let file = path.file_stem().unwrap().to_string_lossy().to_string();
        let img = image::open(path).unwrap().to_rgb8();
        let rows = read_rows(&ocr.read(&img).unwrap());
        if std::env::var_os("SHOW_ROWS").is_some() {
            println!(
                "{file}: {:#?}",
                rows.iter()
                    .map(|r| (
                        &r.name,
                        r.scu.map(|s| s.value),
                        r.level.map(|l| l.value),
                        r.prices.iter().map(|p| p.value).collect::<Vec<_>>()
                    ))
                    .collect::<Vec<_>>()
            );
        }
        let mut matched = vec![false; rows.len()];
        // A row marked "knownMiss" (an open issue) isn't scored; the OCR may read it as one
        // garbled extra row, which is let through (at most one per marked row).
        let mut known = 0;
        for want in expected["rows"].as_array().unwrap() {
            if want["knownMiss"].as_bool() == Some(true) {
                known += 1;
                continue;
            }
            total += 1;
            let name = want["commodity"].as_str().unwrap();
            let found = rows.iter().enumerate().find(|(i, r)| {
                !matched[*i]
                    && match_name(&r.name, &names).is_some_and(|(id, _)| names[id].1 == name)
            });
            let Some((i, row)) = found else {
                misses.push(format!("{file}: no row for {name}"));
                continue;
            };
            matched[i] = true;
            named += 1;
            let check = |ok: bool, what: &str, got: String, misses: &mut Vec<String>| {
                if !ok {
                    misses.push(format!("{file}: {name} {what}: got {got}"));
                }
                ok as u32
            };
            scu += check(
                row.scu.map(|r| r.value) == want["scu"].as_u64().map(|v| v as u32),
                "scu",
                format!("{:?}", row.scu),
                &mut misses,
            );
            level += check(
                row.level.map(|r| r.value as u64) == want["level"].as_u64(),
                "level",
                format!("{:?}", row.level),
                &mut misses,
            );
            // A reference price near the truth stands in for UEX's latest price.
            let p = want["price"].as_u64().unwrap() as u32;
            price += check(
                pick_price(&row.prices, Some(p * 21 / 20)).map(|r| r.value) == Some(p),
                "price",
                format!("{:?}", row.prices),
                &mut misses,
            );
        }
        for (row, m) in rows.iter().zip(&matched) {
            if !m {
                if known > 0 {
                    known -= 1;
                    continue;
                }
                extra += 1;
                misses.push(format!("{file}: extra row {:?}", row.name));
            }
        }
    }
    println!("rows {named}/{total}, scu {scu}, level {level}, price {price}, extra {extra}");
    for m in &misses {
        println!("  {m}");
    }
    // Two prices can't be read and get flagged for the player: Waste on blue-buy-overlay
    // (under a hangar marker) and Argon on red-buy-tilted ("¤300" read as "只00").
    assert!(
        named == total && scu == total && level == total,
        "{misses:#?}"
    );
    assert!(price >= total - 2, "{misses:#?}");
    assert_eq!(extra, 0, "{misses:#?}");
}
