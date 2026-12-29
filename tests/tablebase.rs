//! Tests that probe the real table files in `tablebase/`.
//! They are skipped when the directory does not exist.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use syzygy_tablebase::{Dtz, Error, Material, Position, RankedMove, Tablebase, Wdl};

fn table_directory() -> Option<PathBuf> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tablebase");
    if directory.is_dir() {
        Some(directory)
    } else {
        eprintln!("skipping: {} does not exist", directory.display());
        None
    }
}

fn open() -> Option<Tablebase> {
    let mut tablebase = Tablebase::new();
    tablebase.add_directory(table_directory()?).unwrap();
    Some(tablebase)
}

fn fen(text: &str) -> Position {
    Position::from_fen(text).unwrap()
}

/// Probes a position given as FEN. A bad FEN becomes `Error::InvalidFen`.
fn probe_wdl(tablebase: &Tablebase, text: &str) -> Result<Wdl, Error> {
    tablebase.probe_wdl(&Position::from_fen(text)?)
}

fn probe_dtz(tablebase: &Tablebase, text: &str) -> Result<Dtz, Error> {
    tablebase.probe_dtz(&Position::from_fen(text)?)
}

fn rank_moves(tablebase: &Tablebase, text: &str) -> Result<Vec<RankedMove>, Error> {
    tablebase.rank_moves(&Position::from_fen(text)?)
}

/// Small deterministic random number generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Places the pieces of `name` (such as "KRPvKR") on random squares and
/// picks a random side to move. Returns a FEN string; the position may be illegal.
fn random_position(name: &str, rng: &mut Rng) -> String {
    let (white, black) = name.split_once('v').unwrap();
    let mut free: Vec<usize> = (0..64).collect();
    let mut board = [None; 64];
    for (letters, lowercase) in [(white, false), (black, true)] {
        for letter in letters.chars() {
            let square = free.swap_remove(rng.below(free.len()));
            board[square] = Some(if lowercase {
                letter.to_ascii_lowercase()
            } else {
                letter
            });
        }
    }
    let mut fen = String::new();
    for rank in (0..8).rev() {
        let mut empty = 0;
        for file in 0..8 {
            match board[rank * 8 + file] {
                Some(piece) => {
                    if empty > 0 {
                        fen.push_str(&empty.to_string());
                        empty = 0;
                    }
                    fen.push(piece);
                }
                None => empty += 1,
            }
        }
        if empty > 0 {
            fen.push_str(&empty.to_string());
        }
        if rank > 0 {
            fen.push('/');
        }
    }
    let side = if rng.below(2) == 0 { 'w' } else { 'b' };
    format!("{fen} {side} - - 0 1")
}

fn material_names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? == "rtbw" {
                Some(path.file_stem()?.to_str()?.to_string())
            } else {
                None
            }
        })
        .collect();
    names.sort();
    names
}

#[test]
fn finds_all_tables() {
    let Some(tablebase) = open() else { return };
    assert_eq!(tablebase.max_pieces(), 5);
    assert!(tablebase.has_table(&Material::from_name("KQvK").unwrap()));
    // The flipped orientation resolves to the same table.
    assert!(tablebase.has_table(&Material::from_name("KvKQ").unwrap()));
    assert!(!tablebase.has_table(&Material::from_name("KQQQvKQQ").unwrap()));
}

#[test]
fn every_file_loads() {
    let Some(tablebase) = open() else { return };
    tablebase.preload().unwrap();
}

#[test]
fn known_endgames() {
    let Some(tablebase) = open() else { return };
    let wdl = |text: &str| probe_wdl(&tablebase, text).unwrap();

    // KQ vs K is a win, and so is the mirrored position for Black.
    assert_eq!(wdl("8/8/8/8/8/2k5/8/K2Q4 w - - 0 1"), Wdl::Win);
    assert_eq!(wdl("8/8/8/8/8/2K5/8/k2q4 b - - 0 1"), Wdl::Win);
    // The same position with the weaker side to move is lost for it.
    assert_eq!(wdl("8/8/8/8/8/2k5/8/K2Q4 b - - 0 1"), Wdl::Loss);
    // A bare knight or bishop cannot mate.
    assert_eq!(wdl("8/8/8/8/8/8/6k1/K1N5 w - - 0 1"), Wdl::Draw);
    assert_eq!(wdl("8/8/8/8/8/2k5/8/K1B5 w - - 0 1"), Wdl::Draw);
    // Stalemate is a draw.
    assert_eq!(wdl("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1"), Wdl::Draw);
    // The pawn on e2 with the king in front is a draw; the king on e6 wins.
    assert_eq!(wdl("8/8/8/8/8/4k3/4P3/4K3 w - - 0 1"), Wdl::Draw);
    assert_eq!(wdl("4k3/8/4K3/4P3/8/8/8/8 w - - 0 1"), Wdl::Win);
    // Two knights cannot force mate against a bare king.
    assert_eq!(wdl("8/8/8/4k3/8/8/8/K1NN4 w - - 0 1"), Wdl::Draw);
}

/// Distances checked against python-chess, an independent implementation.
#[test]
fn known_distances_to_zeroing() {
    let Some(tablebase) = open() else { return };
    let dtz = |text: &str| probe_dtz(&tablebase, text).unwrap().0;

    assert_eq!(dtz("8/8/8/8/8/2k5/8/K2Q4 w - - 0 1"), 11);
    assert_eq!(dtz("8/8/8/8/8/2k5/8/K2Q4 b - - 0 1"), -12);
    assert_eq!(dtz("8/8/8/8/8/2k5/8/K3R3 w - - 0 1"), 27);
    assert_eq!(dtz("8/8/8/8/8/2k5/8/K1R5 b - - 0 1"), -30);
    assert_eq!(dtz("8/8/8/8/2k5/8/8/K2BB3 w - - 0 1"), 34);
    assert_eq!(dtz("8/8/8/8/8/2k5/8/K2BN3 w - - 0 1"), 60);
    // A pawn push or a capture wins immediately.
    assert_eq!(dtz("8/5P2/8/8/8/2k5/8/K7 w - - 0 1"), 1);
    assert_eq!(dtz("8/8/8/8/8/2k5/4p3/K2Q4 w - - 0 1"), 1);
    assert_eq!(dtz("4k3/8/4K3/4P3/8/8/8/8 w - - 0 1"), 3);
}

#[test]
fn dtz_of_a_mate_in_one_is_one() {
    let Some(tablebase) = open() else { return };
    // White mates with Qb7#... Black king h8, white king g6, queen on a7.
    let text = "7k/Q7/6K1/8/8/8/8/8 w - - 0 1";
    let mut position = fen(text);
    assert_eq!(probe_wdl(&tablebase, text).unwrap(), Wdl::Win);
    assert_eq!(probe_dtz(&tablebase, text).unwrap(), Dtz(1));
    let ranked = rank_moves(&tablebase, text).unwrap();
    assert_eq!(ranked[0].wdl, Wdl::Win);
    assert!(ranked[0].dtz.0 > 0);
    position.make_move(ranked[0].mv).unwrap();
    assert!(position.is_checkmate(), "{}", ranked[0].mv);
}

#[test]
fn dtz_and_wdl_flip_sign_with_side_to_move() {
    let Some(tablebase) = open() else { return };
    let rook_up = "8/8/8/8/8/2k5/8/K1R5 b - - 0 1";
    assert_eq!(probe_wdl(&tablebase, rook_up).unwrap(), Wdl::Loss);
    let Dtz(distance) = probe_dtz(&tablebase, rook_up).unwrap();
    assert!(distance < 0);
}

/// The result of a position must follow from the results of the positions
/// after each legal move. This holds for the 50-move-rule-free ("theoretical")
/// result, which is the sign of the WDL value. A wrong table index would
/// break it for most positions.
#[test]
fn wdl_agrees_with_one_move_lookahead() {
    let Some(directory) = table_directory() else {
        return;
    };
    let mut tablebase = Tablebase::new();
    tablebase.add_directory(&directory).unwrap();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);

    let sign = |wdl: Wdl| match wdl {
        Wdl::Loss | Wdl::BlessedLoss => -1,
        Wdl::Draw => 0,
        Wdl::CursedWin | Wdl::Win => 1,
    };

    let mut checked = 0;
    for name in material_names(&directory) {
        let mut taken = 0;
        let mut attempts = 0;
        while taken < 25 && attempts < 20_000 {
            attempts += 1;
            let text = random_position(&name, &mut rng);
            let Ok(wdl) = probe_wdl(&tablebase, &text) else {
                continue;
            };
            taken += 1;

            // Play each move on the same position and take it back again.
            let mut position = fen(&text);
            let moves = position.legal_moves();
            let expected = if moves.is_empty() {
                if position.is_check() { -1 } else { 0 }
            } else {
                let mut best = -1;
                for mv in moves {
                    position.make_move(mv).unwrap();
                    best = best.max(-sign(tablebase.probe_wdl(&position).unwrap()));
                    position.unmake_move().unwrap();
                }
                best
            };
            assert_eq!(
                position.to_fen(),
                text,
                "unmake_move restored a different position"
            );
            assert_eq!(sign(wdl), expected, "{name}: {position:?} is {wdl:?}");
            checked += 1;
        }
        assert!(taken > 0, "no legal random position found for {name}");
    }
    assert!(checked > 3000, "only {checked} positions checked");
}

/// Plays winning endgames from both sides, always choosing the best ranked
/// move, and checks that the winner delivers mate.
#[test]
fn ranked_moves_play_out_to_checkmate() {
    let Some(tablebase) = open() else { return };
    let starts = [
        "8/8/8/8/8/2k5/8/K2Q4 w - - 0 1",
        "8/8/8/8/8/2k5/8/K3R3 w - - 0 1",
        "8/8/8/8/2k5/8/8/K2BB3 w - - 0 1",
        "8/8/8/8/8/2k5/8/K2BN3 w - - 0 1",
        "8/8/8/8/3k4/8/8/KQ4r1 w - - 0 1",
        "8/8/8/8/8/2k5/4p3/K2Q4 w - - 0 1",
        "8/5P2/8/8/8/2k5/8/K7 w - - 0 1",
    ];
    for start in starts {
        let mut position = fen(start);
        let winner = if tablebase.probe_wdl(&position).unwrap() > Wdl::Draw {
            position.side_to_move()
        } else {
            position.side_to_move().opposite()
        };
        let mut plies = 0;
        while !position.is_checkmate() {
            assert!(plies < 300, "{start}: no mate after {plies} plies");
            assert!(
                !position.legal_moves().is_empty(),
                "{start}: stalemate reached"
            );
            let ranked = tablebase.rank_moves(&position).unwrap();
            let best = ranked[0];
            if position.side_to_move() == winner {
                assert!(
                    best.wdl >= Wdl::CursedWin,
                    "{start}: winner lost the win after {plies} plies"
                );
            }
            position.make_move(best.mv).unwrap();
            plies += 1;
        }
        assert_eq!(position.side_to_move(), winner.opposite(), "{start}");
    }
}

#[test]
fn probing_works_from_many_threads() {
    let Some(tablebase) = open() else { return };
    let tablebase = Arc::new(tablebase);
    let directory = table_directory().unwrap();
    let names = Arc::new(material_names(&directory));

    let mut expected: HashMap<usize, Vec<Result<Wdl, Error>>> = HashMap::new();
    let mut handles = Vec::new();
    for worker in 0..4usize {
        let tablebase = Arc::clone(&tablebase);
        let names = Arc::clone(&names);
        handles.push(thread::spawn(move || {
            // Every worker uses the same random sequence, so results must agree.
            let mut rng = Rng(42);
            (0..300)
                .map(|_| {
                    let name = &names[rng.below(names.len())];
                    probe_wdl(&tablebase, &random_position(name, &mut rng))
                })
                .collect::<Vec<_>>()
        }));
        expected.insert(worker, Vec::new());
    }
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    for other in &results[1..] {
        assert_eq!(&results[0], other);
    }
}

#[test]
fn rejects_positions_without_a_value() {
    let Some(tablebase) = open() else { return };

    // Castling rights.
    assert_eq!(
        probe_wdl(&tablebase, "4k3/8/8/8/8/8/8/R3K3 w Q - 0 1"),
        Err(Error::CastlingRights)
    );

    // Too many pieces for the available tables.
    assert!(matches!(
        probe_wdl(&tablebase, "4k3/8/8/8/8/8/PPPP4/4K3 w - - 0 1"),
        Err(Error::MissingTable(_))
    ));

    // Illegal positions.
    for text in [
        "k7/K7/8/8/8/8/8/Q7 w - - 0 1",   // adjacent kings
        "R3k3/8/8/8/8/8/8/4K3 w - - 0 1", // side not to move is in check
        "P3k3/8/8/8/8/8/8/4K3 w - - 0 1", // pawn on the eighth rank
        "4k3/8/8/8/8/8/8/p3K3 w - - 0 1", // pawn on the first rank
    ] {
        let result = probe_wdl(&tablebase, text);
        assert!(
            matches!(result, Err(Error::InvalidFen(_))),
            "{text}: {result:?}"
        );
    }

    // A missing or extra king is rejected while reading the FEN.
    for text in ["8/8/8/8/8/8/8/K7 w - - 0 1", "k7/8/8/8/8/8/8/KK6 w - - 0 1"] {
        let result = probe_wdl(&tablebase, text);
        assert!(
            matches!(result, Err(Error::InvalidFen(_))),
            "{text}: {result:?}"
        );
    }

    // Positions next to the illegal ones above are fine.
    for text in [
        "k7/8/8/8/8/8/8/KQ6 w - - 0 1",
        "4k3/8/8/8/8/8/8/R3K3 b - - 0 1",
        "4k3/P7/8/8/8/8/8/4K3 w - - 0 1",
    ] {
        assert!(probe_wdl(&tablebase, text).is_ok(), "{text}");
    }
}

#[test]
fn damaged_files_give_errors_not_panics() {
    let Some(directory) = table_directory() else {
        return;
    };
    let scratch = std::env::temp_dir().join(format!("syzygy-damaged-{}", std::process::id()));
    fs::create_dir_all(&scratch).unwrap();

    let original = fs::read(directory.join("KQvK.rtbw")).unwrap();
    let position = "8/8/8/8/8/2k5/8/K2Q4 w - - 0 1";

    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("missing last byte", original[..original.len() - 1].to_vec()),
        (
            "cut in half",
            original[..(original.len() / 128) * 64 + 16].to_vec(),
        ),
        ("empty", Vec::new()),
        ("wrong magic", {
            let mut bytes = original.clone();
            bytes[0] ^= 0xff;
            bytes
        }),
        ("scrambled header", {
            let mut bytes = original.clone();
            for byte in bytes[5..60].iter_mut() {
                *byte = byte.wrapping_mul(31).wrapping_add(7);
            }
            bytes
        }),
    ];
    for (label, bytes) in cases {
        let case_dir = scratch.join(label.replace(' ', "-"));
        fs::create_dir_all(&case_dir).unwrap();
        fs::write(case_dir.join("KQvK.rtbw"), &bytes).unwrap();
        let mut tablebase = Tablebase::new();
        assert_eq!(tablebase.add_directory(&case_dir).unwrap(), 1);
        // Either an error or some value is acceptable for a scrambled
        // header; what matters is that it does not panic.
        let result = probe_wdl(&tablebase, position);
        if label != "scrambled header" {
            assert!(
                matches!(result, Err(Error::CorruptTable(_))),
                "{label}: {result:?}"
            );
        }
    }
    fs::remove_dir_all(&scratch).unwrap();
}

#[test]
fn missing_directory_is_an_error() {
    let mut tablebase = Tablebase::new();
    assert!(matches!(
        tablebase.add_directory("/nonexistent/tablebase"),
        Err(Error::Io(_))
    ));
}

#[test]
fn invalid_fen_is_an_error() {
    let Some(tablebase) = open() else { return };
    assert!(matches!(
        probe_wdl(&tablebase, "nonsense"),
        Err(Error::InvalidFen(_))
    ));
    assert!(matches!(
        probe_dtz(&tablebase, ""),
        Err(Error::InvalidFen(_))
    ));
    assert!(matches!(
        rank_moves(&tablebase, "8/8/8/8/8/8/8 w - - 0 1"),
        Err(Error::InvalidFen(_))
    ));
}

#[test]
fn position_round_trips_through_fen() {
    for text in [
        "8/8/8/3pP3/8/8/8/K6k w - d6 3 12",
        "4k3/8/8/8/8/8/4P3/4K3 b - - 0 1",
    ] {
        assert_eq!(fen(text).to_fen(), text);
    }
}
