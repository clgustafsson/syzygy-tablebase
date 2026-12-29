//! Checks move generation, `make_move` and `unmake_move` against known perft
//! node counts and against python-chess.

use syzygy_tablebase::{Error, Move, Position};

/// Counts the leaf nodes of the move tree, playing each move on the same
/// position and taking it back again.
fn perft(position: &mut Position, depth: u32) -> u64 {
    if depth == 0 {
        return 1;
    }
    let moves = position.legal_moves();
    if depth == 1 {
        return moves.len() as u64;
    }
    let mut nodes = 0;
    for mv in moves {
        position.make_move(mv).unwrap();
        nodes += perft(position, depth - 1);
        assert_eq!(position.unmake_move(), Some(mv));
    }
    nodes
}

/// Returns a copy of `position` with `mv` played.
fn played(position: &Position, mv: Move) -> Position {
    let mut after = position.clone();
    after.make_move(mv).unwrap();
    after
}

fn find_move(position: &Position, uci: &str) -> Move {
    position
        .legal_moves()
        .into_iter()
        .find(|mv| mv.to_string() == uci)
        .unwrap_or_else(|| panic!("{uci} is not legal"))
}

fn check(fen: &str, expected: &[u64]) {
    let mut position = Position::from_fen(fen).unwrap();
    for (i, &nodes) in expected.iter().enumerate() {
        let depth = i as u32 + 1;
        assert_eq!(perft(&mut position, depth), nodes, "{fen} at depth {depth}");
        assert_eq!(
            position.to_fen(),
            fen_normalized(fen),
            "perft changed the position"
        );
    }
}

/// The FEN as `to_fen` writes it, for positions whose fields are already complete.
fn fen_normalized(fen: &str) -> String {
    Position::from_fen(fen).unwrap().to_fen()
}

#[test]
fn perft_with_en_passant_and_pins() {
    // Chess programming wiki "position 3": en passant, pins, discovered checks.
    check(
        "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        &[14, 191, 2812, 43238],
    );
}

#[test]
fn perft_with_promotions() {
    check("n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1", &[24, 496, 9483]);
}

#[test]
fn start_position_without_castling_depth_four() {
    check(
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1",
        &[20, 400, 8902, 197281],
    );
}

#[test]
fn checkmate_and_stalemate() {
    let mated = Position::from_fen("R6k/8/6K1/8/8/8/8/8 b - - 0 1").unwrap();
    assert!(mated.is_check());
    assert!(mated.is_checkmate());
    let stalemate = Position::from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap();
    assert!(!stalemate.is_check());
    assert!(stalemate.legal_moves().is_empty());
}

#[test]
fn fen_round_trip_details() {
    let position = Position::from_fen("8/8/8/3pP3/8/8/8/K6k w - d6 3 10").unwrap();
    assert_eq!(position.en_passant().unwrap().to_string(), "d6");
    assert_eq!(position.halfmove_clock(), 3);
    assert!(!position.castling_rights());
    let moves: Vec<String> = position
        .legal_moves()
        .iter()
        .map(|m| m.to_string())
        .collect();
    assert!(moves.contains(&"e5d6".to_string()), "{moves:?}");
    let after = played(&position, find_move(&position, "e5d6"));
    // The captured pawn on d5 is removed and the clock resets.
    assert!(
        after
            .piece_at(syzygy_tablebase::Square::from_algebraic("d5").unwrap())
            .is_none()
    );
    assert_eq!(after.halfmove_clock(), 0);
}

#[test]
fn invalid_fens_are_rejected() {
    for fen in [
        "",
        "8/8/8/8/8/8/8 w - - 0 1",
        "8/8/8/8/8/8/8/9 w - - 0 1",
        "8/8/8/8/8/8/8/8 x - - 0 1",
        "8/8/8/8/8/8/8/7X w - - 0 1",
        "8/8/8/8/8/8/8/8 w - z9 0 1",
    ] {
        assert!(Position::from_fen(fen).is_err(), "{fen:?}");
    }
}

#[test]
fn fullmove_number_is_kept_and_advances_after_black_moves() {
    let white = Position::from_fen("4k3/8/8/8/8/8/4P3/4K3 w - - 0 7").unwrap();
    assert_eq!(white.fullmove_number(), 7);
    assert_eq!(white.to_fen(), "4k3/8/8/8/8/8/4P3/4K3 w - - 0 7");

    let after_white = played(&white, white.legal_moves()[0]);
    assert_eq!(after_white.fullmove_number(), 7);
    let after_black = played(&after_white, after_white.legal_moves()[0]);
    assert_eq!(after_black.fullmove_number(), 8);
    assert!(after_black.to_fen().ends_with(" 8"));

    // The counter is optional and must be at least 1.
    assert_eq!(
        Position::from_fen("4k3/8/8/8/8/8/8/4K3 w")
            .unwrap()
            .fullmove_number(),
        1
    );
    assert!(Position::from_fen("4k3/8/8/8/8/8/8/4K3 w - - 0 0").is_err());
}

#[test]
fn perft_with_castling() {
    // "Kiwipete": castling, pins, en passant and promotions all occur.
    check(
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        &[48, 2039, 97862],
    );
}

#[test]
fn castling_rights_survive_a_round_trip() {
    let text = "r3k2r/8/8/8/8/8/8/R3K2R w Kq - 0 1";
    assert_eq!(Position::from_fen(text).unwrap().to_fen(), text);
}

#[test]
fn a_knight_may_land_on_the_en_passant_square() {
    // After e2-e4 the square e3 is the en passant square. A knight moving
    // there is an ordinary move and must not remove the pawn on e4.
    let position = Position::from_fen("4k3/8/8/3n4/4P3/8/8/4K3 b - e3 0 1").unwrap();
    let after = played(&position, find_move(&position, "d5e3"));
    assert_eq!(after.to_fen(), "4k3/8/8/8/4P3/4n3/8/4K3 w - - 1 2");
}

#[test]
fn malformed_fens_do_not_panic() {
    for fen in [
        "4k3/8/8/8/8/8/8/4K3 w - e3 0 1", // en passant with no pawn that moved
        "4k3/8/8/8/8/8/8/4K3 w KQ - 0 1", // fine: rights without rooks are accepted
        "4k3/8/8/8/8/8/8/4K3 w - - +1 1",
        "4k3/8/8/8/8/8/8/4K3 w - - 0 +1",
        "4k3/8/8/8/8/8/8/4K3 w - - 0 1 extra",
        "4k3/88/8/8/8/8/8/4K3 w - - 0 1",
        "4k3/8/8/8/8/8/8/4K3 w Z - 0 1",
        "9999999999999999999999999999/8/8/8/8/8/8/8 w - - 0 1",
        "\u{1F600}",
    ] {
        let _ = Position::from_fen(fen);
    }
}

/// Node counts from python-chess for 700 positions: the standard perft
/// positions, positions with impossible castling rights, and positions reached by
/// random play (so castling, en passant, promotions and pins all occur).
#[test]
fn perft_matches_python_chess() {
    let mut failures = Vec::new();
    let mut total = 0;
    for line in include_str!("fixtures/perft.txt").lines() {
        let mut fields = line.split('|');
        let fen = fields.next().unwrap();
        let depth: u32 = fields.next().unwrap().parse().unwrap();
        let expected: u64 = fields.next().unwrap().parse().unwrap();
        let mut position = Position::from_fen(fen).unwrap();
        total += 1;
        let nodes = perft(&mut position, depth);
        if nodes != expected {
            failures.push(format!(
                "{fen} depth {depth}: expected {expected}, got {nodes}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {total} differ:\n{}",
        failures.len(),
        failures
            .iter()
            .take(10)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn impossible_castling_rights_are_dropped() {
    let position = Position::from_fen("4k3/8/8/8/8/8/8/R3K1NR w KQkq - 0 1").unwrap();
    // Black has no rooks, so its rights are dropped. White keeps both, but the
    // knight on g1 blocks castling kingside.
    assert_eq!(position.to_fen(), "4k3/8/8/8/8/8/8/R3K1NR w KQ - 0 1");
    let moves: Vec<String> = position
        .legal_moves()
        .iter()
        .map(|m| m.to_string())
        .collect();
    assert!(moves.contains(&"e1c1".to_string()));
    assert!(!moves.contains(&"e1g1".to_string()));

    let none = Position::from_fen("4k3/8/8/8/8/8/8/4K3 w KQkq - 0 1").unwrap();
    assert!(!none.castling_rights());
    assert_eq!(none.to_fen(), "4k3/8/8/8/8/8/8/4K3 w - - 0 1");
}

#[test]
fn huge_move_counters_are_rejected() {
    assert!(Position::from_fen("4k3/8/8/8/8/8/8/4K3 w - - 4294967295 1").is_err());
    assert!(Position::from_fen("4k3/8/8/8/8/8/8/4K3 w - - 0 4294967295").is_err());
    assert!(Position::from_fen("4k3/8/8/8/8/8/8/4K3 w - - 99 100").is_ok());
}

/// Runs perft checks written as `fen|depth|nodes` lines and reports every mismatch.
fn check_fixture(name: &str, fixture: &str) {
    let mut failures = Vec::new();
    let mut total = 0;
    for line in fixture.lines() {
        let mut fields = line.split('|');
        let fen = fields.next().unwrap();
        let depth: u32 = fields.next().unwrap().parse().unwrap();
        let expected: u64 = fields.next().unwrap().parse().unwrap();
        let mut position = Position::from_fen(fen).unwrap();
        total += 1;
        let nodes = perft(&mut position, depth);
        if nodes != expected {
            failures.push(format!(
                "{fen} depth {depth}: expected {expected}, got {nodes}"
            ));
        }
    }
    assert!(total > 0, "{name} is empty");
    assert!(
        failures.is_empty(),
        "{name}: {} of {total} differ:\n{}",
        failures.len(),
        failures
            .iter()
            .take(10)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// 1,300 sparse positions with few pieces: promotions, pins, discovered
/// checks, and 401 with an en passant capture available.
#[test]
fn perft_of_endgame_positions_matches_python_chess() {
    check_fixture(
        "perft_endgames.txt",
        include_str!("fixtures/perft_endgames.txt"),
    );
}

/// Per-move node counts. When a total differs, this shows which move is wrong.
#[test]
fn perft_divide_matches_python_chess() {
    for line in include_str!("fixtures/perft_divide.txt").lines() {
        let mut fields = line.split('|');
        let fen = fields.next().unwrap();
        let depth: u32 = fields.next().unwrap().parse().unwrap();
        let expected = fields.next().unwrap();

        let mut position = Position::from_fen(fen).unwrap();
        let mut moves = position.legal_moves();
        moves.sort_by_key(|mv| mv.to_string());
        let mut actual = Vec::new();
        for mv in moves {
            position.make_move(mv).unwrap();
            actual.push(format!("{mv}:{}", perft(&mut position, depth - 1)));
            position.unmake_move().unwrap();
        }
        assert_eq!(actual.join(","), expected, "{fen} at depth {depth}");
    }
}

/// A position written with `to_fen` must parse again to the same position. This
/// catches en passant squares and castling rights that `make_move` produces
/// but the strict parser would refuse.
#[test]
fn positions_after_every_move_survive_a_fen_round_trip() {
    for line in include_str!("fixtures/perft.txt").lines().take(300) {
        let fen = line.split('|').next().unwrap();
        let position = Position::from_fen(fen).unwrap();
        for mv in position.legal_moves() {
            let after = played(&position, mv);
            let reparsed = Position::from_fen(&after.to_fen())
                .unwrap_or_else(|e| panic!("{fen} after {mv}: {e}"));
            assert_eq!(reparsed.to_fen(), after.to_fen(), "{fen} after {mv}");
            assert_eq!(reparsed.legal_moves().len(), after.legal_moves().len());
        }
    }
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

#[test]
fn unmake_restores_every_earlier_position() {
    let mut rng = Rng(7);
    for line in include_str!("fixtures/perft.txt")
        .lines()
        .step_by(3)
        .take(150)
    {
        let fen = line.split('|').next().unwrap();
        let mut position = Position::from_fen(fen).unwrap();
        let start = position.to_fen();

        // Play up to 60 random moves and remember each position and move.
        let mut seen = vec![(start.clone(), None)];
        for _ in 0..60 {
            let moves = position.legal_moves();
            if moves.is_empty() {
                break;
            }
            let mv = moves[rng.below(moves.len())];
            position.make_move(mv).unwrap();
            seen.push((position.to_fen(), Some(mv)));
        }

        // Take them back one by one and compare with what was recorded.
        for index in (1..seen.len()).rev() {
            assert_eq!(position.to_fen(), seen[index].0, "{fen}");
            assert_eq!(position.unmake_move(), seen[index].1, "{fen}");
        }
        assert_eq!(position.to_fen(), start);
        assert_eq!(position.unmake_move(), None);
    }
}

#[test]
fn unmake_without_a_move_does_nothing() {
    let mut position = Position::from_fen("4k3/8/8/8/8/8/8/4K3 w - - 0 1").unwrap();
    assert_eq!(position.unmake_move(), None);
    assert_eq!(position.to_fen(), "4k3/8/8/8/8/8/8/4K3 w - - 0 1");
}

/// `make_move_unchecked` works out castling, en passant, double pushes and
/// promotions on its own. It must agree with `make_move` for every legal move.
#[test]
fn unchecked_moves_agree_with_checked_moves() {
    let mut total = 0;
    for fixture in [
        include_str!("fixtures/perft.txt"),
        include_str!("fixtures/perft_endgames.txt"),
    ] {
        let mut seen = std::collections::HashSet::new();
        for line in fixture.lines() {
            let fen = line.split('|').next().unwrap();
            if !seen.insert(fen) {
                continue;
            }
            let position = Position::from_fen(fen).unwrap();
            for mv in position.legal_moves() {
                let checked = played(&position, mv);
                let mut unchecked = position.clone();
                unchecked.make_move_unchecked(mv);
                assert_eq!(unchecked.to_fen(), checked.to_fen(), "{fen} after {mv}");
                assert_eq!(unchecked.unmake_move(), Some(mv));
                assert_eq!(unchecked.to_fen(), position.to_fen());
                total += 1;
            }
        }
    }
    assert!(total > 20_000, "only {total} moves compared");
}

#[test]
fn illegal_moves_are_refused_and_change_nothing() {
    // The rook on e2 is pinned against the king on e1 by the rook on e8.
    let mut position = Position::from_fen("4r1k1/8/8/8/8/8/4R3/4K3 w - - 0 1").unwrap();
    let before = position.to_fen();
    let pinned_rook_move = Move {
        from: syzygy_tablebase::Square::from_algebraic("e2").unwrap(),
        to: syzygy_tablebase::Square::from_algebraic("a2").unwrap(),
        promotion: None,
    };
    let no_piece = Move {
        from: syzygy_tablebase::Square::from_algebraic("c4").unwrap(),
        to: syzygy_tablebase::Square::from_algebraic("c5").unwrap(),
        promotion: None,
    };
    let into_check = Move {
        from: syzygy_tablebase::Square::from_algebraic("e1").unwrap(),
        to: syzygy_tablebase::Square::from_algebraic("d1").unwrap(),
        promotion: None,
    };
    for mv in [pinned_rook_move, no_piece, into_check] {
        // Moving the king to d1 is actually fine here, so only check the other two.
        if mv == into_check {
            assert!(position.make_move(mv).is_ok());
            position.unmake_move().unwrap();
        } else {
            assert_eq!(position.make_move(mv), Err(Error::IllegalMove(mv)));
        }
        assert_eq!(position.to_fen(), before);
    }
    assert_eq!(
        position.unmake_move(),
        None,
        "a refused move must not be recorded"
    );
}

#[test]
#[should_panic(expected = "no piece of the side to move")]
fn unchecked_move_without_a_piece_panics() {
    let mut position = Position::from_fen("4k3/8/8/8/8/8/8/4K3 w - - 0 1").unwrap();
    let square = |name| syzygy_tablebase::Square::from_algebraic(name).unwrap();
    // The piece on e8 belongs to Black, who is not to move.
    position.make_move_unchecked(Move {
        from: square("e8"),
        to: square("e7"),
        promotion: None,
    });
}

#[test]
fn positions_that_cannot_occur_are_rejected() {
    for (fen, reason) in [
        ("k7/K7/8/8/8/8/8/Q7 w - - 0 1", "adjacent kings"),
        (
            "R3k3/8/8/8/8/8/8/4K3 w - - 0 1",
            "side not to move in check",
        ),
        ("P3k3/8/8/8/8/8/8/4K3 w - - 0 1", "pawn on the last rank"),
        ("4k3/8/8/8/8/8/8/p3K3 w - - 0 1", "pawn on the first rank"),
        ("4k3/pppppppp/p7/8/8/8/8/4K3 w - - 0 1", "nine pawns"),
        (
            "4k3/8/8/8/8/QQQQQQQQ/QQQQQQQQ/QQ2K3 w - - 0 1",
            "seventeen pieces",
        ),
        ("8/8/8/8/8/8/8/K7 w - - 0 1", "missing king"),
    ] {
        assert!(Position::from_fen(fen).is_err(), "{reason}: {fen}");
    }
}

/// Fifteen queens can have more moves than the 218 that any real game position
/// allows. The move list must be big enough for them.
#[test]
fn many_queens_can_have_more_than_218_moves() {
    let mut position =
        Position::from_fen("1QQ4Q/Q3Q3/6k1/Q2Q4/Q4Q2/1Q5Q/4Q3/Q1Q1Q1K1 w - - 0 1").unwrap();
    assert_eq!(position.legal_moves().len(), 220); // python-chess agrees
    // Black has no reply to any of them, as python-chess confirms.
    assert_eq!(perft(&mut position, 2), 0);
}

/// Random piece placements that pass the FEN checks must never make the move
/// generator panic, however odd they look.
#[test]
fn odd_but_accepted_positions_do_not_panic() {
    let mut rng = Rng(2025);
    let letters = ['P', 'N', 'B', 'R', 'Q', 'p', 'n', 'b', 'r', 'q'];
    let mut accepted = 0;
    for _ in 0..4000 {
        let mut board = [' '; 64];
        let mut free: Vec<usize> = (0..64).collect();
        for king in ['K', 'k'] {
            board[free.swap_remove(rng.below(free.len()))] = king;
        }
        for _ in 0..rng.below(24) {
            board[free.swap_remove(rng.below(free.len()))] = letters[rng.below(letters.len())];
        }
        let mut fen = String::new();
        for rank in (0..8).rev() {
            let mut empty = 0;
            for file in 0..8 {
                match board[rank * 8 + file] {
                    ' ' => empty += 1,
                    piece => {
                        if empty > 0 {
                            fen.push_str(&empty.to_string());
                            empty = 0;
                        }
                        fen.push(piece);
                    }
                }
            }
            if empty > 0 {
                fen.push_str(&empty.to_string());
            }
            if rank > 0 {
                fen.push('/');
            }
        }
        fen.push_str(if rng.below(2) == 0 {
            " w - - 0 1"
        } else {
            " b - - 0 1"
        });
        let Ok(mut position) = Position::from_fen(&fen) else {
            continue;
        };
        accepted += 1;

        let moves = position.legal_moves();
        for mv in moves.into_iter().take(40) {
            position.make_move(mv).unwrap();
            let _ = position.legal_moves();
            let _ = position.is_check();
            position.unmake_move().unwrap();
        }
    }
    assert!(
        accepted > 500,
        "only {accepted} random positions were accepted"
    );
}
