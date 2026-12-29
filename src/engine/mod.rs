//! Bitboard move generator.
//!
//! These modules come from the author's chess engine and are kept as close to
//! the original as possible so that they are easy to update. The changes are:
//!
//! * The `use` paths point to this module, and the code is formatted with rustfmt.
//! * The move lists are larger, see `MAX_NUMBER_OF_LEGAL_MOVES` in `legalmoves.rs`.
//! * Magic bitboards are replaced by [`sliding`], so nothing has to be
//!   initialized before use. The attack tables for kings and knights are
//!   computed at compile time.
//!
//! Square numbering differs from the rest of this crate: here h1 is 0, g1 is 1,
//! a1 is 7, h2 is 8 and so on. Convert with [`from_engine_square`].
#![allow(unused, deprecated, clippy::all)]

pub mod board;
pub mod legalmoves;
pub mod makemove;
pub mod masks;
pub mod mve;
pub mod piece;
pub mod sliding;

use crate::types::{PieceType, Square};

/// Converts a square from this module's numbering (h1 = 0) to the crate's
/// numbering (a1 = 0), and the other way round. The mapping flips the file
/// within each rank, so it is its own inverse.
pub fn flip_square_index(index: usize) -> usize {
    (index & !7) | (7 - (index & 7))
}

/// Converts an engine square to a [`Square`].
pub fn from_engine_square(square: u8) -> Square {
    Square::from_index(flip_square_index(square as usize)).expect("square is below 64")
}

/// Index of each [`PieceType`] in the engine's piece arrays, in the order of
/// `PieceType::ALL`: pawn, knight, bishop, rook, queen, king.
pub const ENGINE_PIECE_INDEX: [usize; 6] = [
    piece::PAWN,
    piece::KNIGHT,
    piece::BISHOP,
    piece::ROOK,
    piece::QUEEN,
    piece::KING,
];

/// The piece type of each engine piece index.
pub const ENGINE_PIECE_TYPE: [PieceType; 6] = [
    PieceType::Knight, // piece::KNIGHT = 0
    PieceType::Bishop, // piece::BISHOP = 1
    PieceType::Rook,   // piece::ROOK = 2
    PieceType::Queen,  // piece::QUEEN = 3
    PieceType::Pawn,   // piece::PAWN = 4
    PieceType::King,   // piece::KING = 5
];

#[cfg(test)]
mod tests {
    use super::board::Bitboard;
    use super::masks::{bishop_all_blockers_mask, bishop_mask, rook_all_blockers_mask, rook_mask};
    use super::sliding::{bishop_attacks, rook_attacks};

    /// Every blocker configuration of every square must give the same attack
    /// set as walking the rays square by square.
    #[test]
    fn sliding_attacks_match_ray_walking_for_every_blocker_set() {
        let mut checked = 0u64;
        for square in 0..64u8 {
            let bit: Bitboard = 1 << square;
            for (relevant, is_rook) in [
                (rook_all_blockers_mask(square), true),
                (bishop_all_blockers_mask(square), false),
            ] {
                // Visit every subset of the relevant squares (carry-rippler).
                let mut subset: Bitboard = 0;
                loop {
                    let (fast, slow) = if is_rook {
                        (rook_attacks(square, subset), rook_mask(bit, subset))
                    } else {
                        (bishop_attacks(square, subset), bishop_mask(bit, subset))
                    };
                    assert_eq!(fast, slow, "rook: {is_rook}, square {square}");
                    checked += 1;
                    subset = subset.wrapping_sub(relevant) & relevant;
                    if subset == 0 {
                        break;
                    }
                }
            }
        }
        // 64 squares, 2^10..2^14 rook subsets and 2^5..2^9 bishop subsets each.
        assert_eq!(checked, 102_400 + 5_248);
    }

    /// Random occupancies, including blockers on the board edge and on the
    /// slider's own square.
    #[test]
    fn sliding_attacks_match_ray_walking_for_random_occupancies() {
        let mut state: u64 = 0x1234_5678_9abc_def0;
        let mut next = || {
            // xorshift64*
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            state.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        for _ in 0..500_000 {
            let square = (next() % 64) as u8;
            let occupancy = match next() % 3 {
                0 => next(),
                1 => next() & next(),
                _ => next() & next() & next(),
            };
            let bit: Bitboard = 1 << square;
            assert_eq!(rook_attacks(square, occupancy), rook_mask(bit, occupancy));
            assert_eq!(
                bishop_attacks(square, occupancy),
                bishop_mask(bit, occupancy)
            );
        }
    }

    // Node counts of the standard perft test positions, from
    // https://www.chessprogramming.org/Perft_Results and the "tricky"
    // positions collected by Martin Sedlak.
    const SUITE: [(&str, &[u64]); 9] = [
        (
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            &[20, 400, 8_902, 197_281, 4_865_609, 119_060_324],
        ),
        (
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            &[48, 2_039, 97_862, 4_085_603, 193_690_690],
        ),
        (
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            &[14, 191, 2_812, 43_238, 674_624, 11_030_083],
        ),
        (
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            &[6, 264, 9_467, 422_333, 15_833_292],
        ),
        (
            "r2q1rk1/pP1p2pp/Q4n2/bbp1p3/Np6/1B3NBn/pPPP1PPP/R3K2R b KQ - 0 1",
            &[6, 264, 9_467, 422_333, 15_833_292],
        ),
        (
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            &[44, 1_486, 62_379, 2_103_487, 89_941_194],
        ),
        (
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
            &[46, 2_079, 89_890, 3_894_594, 164_075_551],
        ),
        (
            "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1",
            &[24, 496, 9_483, 182_838, 3_605_103],
        ),
        (
            "3k4/3p4/8/K1P4r/8/8/8/8 b - - 0 1",
            &[18, 92, 1_670, 10_138, 185_429, 1_134_888],
        ),
    ];

    fn perft(position: &mut super::board::Position, depth: u8) -> u64 {
        let (moves, count) = position.legal_moves();
        if depth == 1 {
            return count as u64;
        }
        moves[..count]
            .iter()
            .map(|&mv| {
                let mut next = position.clone();
                next.make_move(mv);
                perft(&mut next, depth - 1)
            })
            .sum()
    }

    fn run_suite(max_nodes: u64) {
        for (fen, counts) in SUITE {
            let mut position = super::board::Position::from_fen(fen);
            for (index, &expected) in counts.iter().enumerate() {
                if expected > max_nodes {
                    break;
                }
                let depth = index as u8 + 1;
                assert_eq!(
                    perft(&mut position, depth),
                    expected,
                    "{fen} at depth {depth}"
                );
            }
        }
    }

    /// Up to about 5 million nodes per position, so it stays quick in debug builds.
    #[test]
    fn standard_perft_suite() {
        run_suite(5_000_000);
    }

    /// Everything up to 200 million nodes. Run with
    /// `cargo test --release -- --ignored`.
    #[test]
    #[ignore = "slow in debug builds, run with --release"]
    fn standard_perft_suite_deep() {
        run_suite(200_000_000);
    }
}
