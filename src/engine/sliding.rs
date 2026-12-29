//! Attacks of rooks and bishops without lookup tables.
//!
//! Not part of the original engine: it replaces the magic bitboards, which
//! need about 50 ms of work at startup to find their magic numbers.
//!
//! The method is "hyperbola quintessence". For one line through a square (a
//! rank, a file or a diagonal), subtracting twice the slider's bit from the
//! occupancy of the line makes the carry run up to the first blocker above
//! the slider. Doing the same on the bit-reversed board finds the first
//! blocker below it. XOR of the two results, masked to the line, is the set of
//! reachable squares. It works for any numbering in which the squares of a
//! line are ordered along the line, which holds for this engine's numbering.
//!
//! The per-square line masks are computed at compile time.

use super::board::{Bitboard, FILE, RANK, Square};

/// Squares reached by repeatedly shifting `start` by `shift` bits until it
/// touches one of the `stop` squares. `start` itself is not included.
const fn walk(start: Bitboard, shift_left: bool, shift: u32, stop: Bitboard) -> Bitboard {
    let mut mask = 0;
    let mut square = start;
    while square & stop == 0 {
        square = if shift_left {
            square << shift
        } else {
            square >> shift
        };
        mask |= square;
    }
    mask
}

const fn rank_lines() -> [Bitboard; 64] {
    let mut lines = [0; 64];
    let mut square = 0;
    while square < 64 {
        lines[square] = RANK[square / 8] & !(1 << square);
        square += 1;
    }
    lines
}

const fn file_lines() -> [Bitboard; 64] {
    let mut lines = [0; 64];
    let mut square = 0;
    while square < 64 {
        lines[square] = FILE[7 - square % 8] & !(1 << square);
        square += 1;
    }
    lines
}

/// The diagonal running from bottom left to top right (shifts of 7 bits).
const fn rising_lines() -> [Bitboard; 64] {
    let mut lines = [0; 64];
    let mut square = 0;
    while square < 64 {
        let bit = 1 << square;
        lines[square] =
            walk(bit, true, 7, RANK[7] | FILE[7]) | walk(bit, false, 7, RANK[0] | FILE[0]);
        square += 1;
    }
    lines
}

/// The diagonal running from top left to bottom right (shifts of 9 bits).
const fn falling_lines() -> [Bitboard; 64] {
    let mut lines = [0; 64];
    let mut square = 0;
    while square < 64 {
        let bit = 1 << square;
        lines[square] =
            walk(bit, true, 9, RANK[7] | FILE[0]) | walk(bit, false, 9, RANK[0] | FILE[7]);
        square += 1;
    }
    lines
}

static RANK_LINE: [Bitboard; 64] = rank_lines();
static FILE_LINE: [Bitboard; 64] = file_lines();
static RISING_LINE: [Bitboard; 64] = rising_lines();
static FALLING_LINE: [Bitboard; 64] = falling_lines();

/// Squares a slider on `square` reaches along `line`, given the occupied
/// squares. A blocker is included, whatever its color. `line` must not
/// contain `square` itself.
#[inline]
fn line_attacks(square: Square, occupancy: Bitboard, line: Bitboard) -> Bitboard {
    let slider = 1u64 << square;
    let on_line = occupancy & line;
    let upward = on_line.wrapping_sub(slider << 1);
    let downward = on_line
        .reverse_bits()
        .wrapping_sub(slider.reverse_bits() << 1)
        .reverse_bits();
    (upward ^ downward) & line
}

/// Squares attacked by a rook on `square`.
#[inline]
pub fn rook_attacks(square: Square, occupancy: Bitboard) -> Bitboard {
    line_attacks(square, occupancy, RANK_LINE[square as usize])
        | line_attacks(square, occupancy, FILE_LINE[square as usize])
}

/// Squares attacked by a bishop on `square`.
#[inline]
pub fn bishop_attacks(square: Square, occupancy: Bitboard) -> Bitboard {
    line_attacks(square, occupancy, RISING_LINE[square as usize])
        | line_attacks(square, occupancy, FALLING_LINE[square as usize])
}
