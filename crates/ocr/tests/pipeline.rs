//! The whole Scan pipeline on a real screenshots folder, against a copy of the
//! app's cache. Prints match rates; run by hand:
//! `UPLINK_SCREENSHOTS=<folder> UPLINK_CACHE=<copy of cache.sqlite> cargo test -p uplink-ocr --test pipeline -- --ignored --nocapture`

use std::path::PathBuf;

use uplink_core::scan::watch::Environment;
use uplink_core::scan::{image, read_screenshot, resolve};
use uplink_core::store::Store;
use uplink_ocr::PpOcr;

#[test]
#[ignore = "needs UPLINK_SCREENSHOTS and UPLINK_CACHE"]
fn scans_a_screenshots_folder() {
    let dir = PathBuf::from(std::env::var("UPLINK_SCREENSHOTS").unwrap());
    let store = Store::open(&PathBuf::from(std::env::var("UPLINK_CACHE").unwrap())).unwrap();
    let ocr = PpOcr::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri/resources/ocr"),
        None,
    )
    .unwrap();
    let (mut scans, mut terminal, mut ship, mut rows, mut named, mut priced) = (0, 0, 0, 0, 0, 0);
    let mut unmatched = Vec::new();
    // Per month (from "ScreenShot-2026-11-24_…"): Scans, rows, priced rows.
    let mut months = std::collections::BTreeMap::<String, (u32, u32, u32)>::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let Ok(img) = image::open(&path) else {
            continue;
        };
        let Some((located, read)) = read_screenshot(&ocr, &img.to_rgb8()).unwrap() else {
            continue;
        };
        let scan = resolve(&store, Environment::Live, String::new(), 0, located, read).unwrap();
        scans += 1;
        let month: String = path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .chars()
            .skip(11)
            .take(7)
            .collect();
        let m = months.entry(month).or_default();
        m.0 += 1;
        m.1 += scan.observations.len() as u32;
        m.2 += scan
            .observations
            .iter()
            .filter(|o| o.price.is_some())
            .count() as u32;
        terminal += usize::from(scan.terminal_id.is_some());
        ship += usize::from(scan.inventory_is_ship);
        if scan.terminal_id.is_none() && !scan.inventory_is_ship {
            unmatched.push(scan.inventory.clone().unwrap_or_default());
        }
        for o in &scan.observations {
            rows += 1;
            named += usize::from(o.commodity_id.is_some());
            priced += usize::from(o.price.is_some());
            if o.price.is_none() && std::env::var("SHOW_UNPRICED").is_ok() {
                println!("no price: {:?} in {}", o.name_read, path.display());
            }
            if o.commodity_id.is_none() {
                println!("unmatched commodity: {:?}", o.name_read);
            }
        }
    }
    println!(
        "scans {scans}, terminal {terminal}, ship {ship}, rows {rows}, commodity {named}, price {priced}"
    );
    println!("unmatched inventory: {unmatched:?}");
    println!("per month (scans, rows, priced): {months:?}");
}
