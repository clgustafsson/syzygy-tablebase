//! Compares probes against values produced by python-chess (an independent
//! Syzygy implementation) for random positions of every 3-4-5 piece table.
//!
//! Needs the table files in `tablebase/`; the test is skipped if they are absent.

use std::path::Path;
use syzygy_tablebase::{Dtz, Position, Tablebase, Wdl};

fn wdl_value(wdl: Wdl) -> i32 {
    match wdl {
        Wdl::Loss => -2,
        Wdl::BlessedLoss => -1,
        Wdl::Draw => 0,
        Wdl::CursedWin => 1,
        Wdl::Win => 2,
    }
}

#[test]
fn matches_python_chess() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tablebase");
    if !directory.is_dir() {
        eprintln!("skipping: {} does not exist", directory.display());
        return;
    }
    let mut tablebase = Tablebase::new();
    tablebase.add_directory(&directory).unwrap();

    let fixtures = include_str!("fixtures/probes.txt");
    let mut failures = Vec::new();
    let mut total = 0;
    for line in fixtures.lines() {
        let mut fields = line.split('|');
        let fen = fields.next().unwrap();
        let expected_wdl: i32 = fields.next().unwrap().parse().unwrap();
        let expected_dtz: i32 = fields.next().unwrap().parse().unwrap();
        total += 1;

        let position = Position::from_fen(fen).unwrap();
        let wdl = tablebase.probe_wdl(&position).map(wdl_value);
        let dtz = tablebase.probe_dtz(&position).map(|Dtz(d)| d);
        if wdl != Ok(expected_wdl) || dtz != Ok(expected_dtz) {
            failures.push(format!(
                "{fen}: expected wdl {expected_wdl} dtz {expected_dtz}, got {wdl:?} {dtz:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {total} positions differ:\n{}",
        failures.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
