//! The panel finder with the real OCR engine.

use std::path::PathBuf;

use uplink_core::scan::image;
use uplink_core::scan::ocr::Ocr;
use uplink_core::scan::panel::{Tab, locate, locate_in};
use uplink_ocr::PpOcr;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn engine() -> PpOcr {
    PpOcr::load(&root().join("src-tauri/resources/ocr"), None).unwrap()
}

#[test]
fn finds_the_selected_tab_on_every_test_panel() {
    let ocr = engine();
    let dir = root().join("crates/core/tests/fixtures/scans");
    let mut checked = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "jpg") {
            continue;
        }
        let expected: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path.with_extension("json")).unwrap())
                .unwrap();
        let tab = match expected["tab"].as_str().unwrap() {
            "buy" => Tab::Buy,
            _ => Tab::Sell,
        };
        let img = image::open(&path).unwrap().to_rgb8();
        // The test panels are crops, not screenshots, so the finder reads them whole.
        let found = locate_in(&ocr.read(&img).unwrap(), &img).expect("panel found");
        assert_eq!(found.tab, Some(tab), "{}", path.display());
        checked += 1;
    }
    assert_eq!(checked, 16);
}

/// Runs over a real screenshots folder: `UPLINK_SCREENSHOTS=<folder> cargo test -p uplink-ocr -- --ignored --nocapture`.
#[test]
#[ignore = "needs the player's screenshots folder"]
fn finds_panels_in_a_screenshots_folder() {
    let Ok(dir) = std::env::var("UPLINK_SCREENSHOTS") else {
        panic!("set UPLINK_SCREENSHOTS");
    };
    let ocr = engine();
    let (mut shots, mut found, mut tabs, mut names) = (0, 0, 0, 0);
    let mut slowest = std::time::Duration::ZERO;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let img = image::open(&path).unwrap().to_rgb8();
        shots += 1;
        let t = std::time::Instant::now();
        let located = locate(&ocr, &img).unwrap().map(|(l, _)| l);
        slowest = slowest.max(t.elapsed());
        let Some(l) = located else {
            println!("no panel: {}", path.display());
            continue;
        };
        found += 1;
        tabs += l.tab.is_some() as u32;
        names += l.inventory.is_some() as u32;
        println!(
            "{:?} {:?} {:?} {}",
            l.tab,
            l.inventory,
            l.panel,
            path.file_name().unwrap().to_string_lossy()
        );
    }
    println!(
        "{shots} screenshots, panel {found}, tab {tabs}, inventory {names}, slowest {slowest:?}"
    );
}
