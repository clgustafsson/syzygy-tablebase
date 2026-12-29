//! Mapping a piece placement to a table index.
//!
//! A Syzygy table stores one value per position, in an order defined by an
//! indexing scheme. The scheme first reduces a placement using board
//! symmetries (mirror files, mirror ranks, mirror along the a1-h8 diagonal),
//! then numbers the reduced placement by combining the squares of the pieces
//! with binomial coefficients. The "leading" group of pieces (the three
//! unique pieces, the two kings, or the leading pawns) gets a dedicated
//! numbering and the remaining groups of identical pieces are appended.
//!
//! The scheme is Ronald de Man's. This is a port of the `encode` and
//! `init_enc_info` routines of the MIT-licensed reference implementation.

use crate::error::{Error, Result};
use crate::material::{MAX_PIECES, Material};
use crate::tables::{DIAG, FLAP, KK_IDX, LOWER, OFF_DIAG, PAWN_TWIST, TRIANGLE};
use crate::types::{Color, PieceType};

/// `BINOMIAL[k][n]` is the number of ways to choose `k` items from `n`.
pub(crate) const BINOMIAL: [[usize; 64]; 7] = binomials();

/// `PAWN_IDX[k - 1][flap]` is the first index used by a leading pawn group of
/// `k` pawns whose first pawn belongs to the class `flap`.
const PAWN_IDX: [[usize; 24]; 6] = pawn_tables().0;

/// `PAWN_FACTOR_FILE[k - 1][file]` is the number of placements of a leading
/// group of `k` pawns when the leading pawn is on `file` (after folding the
/// board so files e-h map onto d-a).
pub(crate) const PAWN_FACTOR_FILE: [[usize; 4]; 6] = pawn_tables().1;

const fn binomials() -> [[usize; 64]; 7] {
    let mut table = [[0usize; 64]; 7];
    let mut k = 0;
    while k < 7 {
        let mut n = 0;
        while n < 64 {
            if n >= k {
                let mut numerator = 1usize;
                let mut denominator = 1usize;
                let mut i = 0;
                while i < k {
                    numerator *= n - i;
                    denominator *= i + 1;
                    i += 1;
                }
                table[k][n] = numerator / denominator;
            }
            n += 1;
        }
        k += 1;
    }
    table
}

const fn pawn_tables() -> ([[usize; 24]; 6], [[usize; 4]; 6]) {
    let mut pawn_idx = [[0usize; 24]; 6];
    let mut factor_file = [[0usize; 4]; 6];
    let mut i = 0;
    while i < 6 {
        let mut sum = 0usize;
        let mut j = 0;
        while j < 24 {
            pawn_idx[i][j] = sum;
            let square = (1 + (j % 6)) * 8 + (j / 6);
            sum += BINOMIAL[i][PAWN_TWIST[square] as usize];
            if (j + 1) % 6 == 0 {
                factor_file[i][j / 6] = sum;
                sum = 0;
            }
            j += 1;
        }
        i += 1;
    }
    (pawn_idx, factor_file)
}

/// Mirrors a square along the a1-h8 diagonal (swaps file and rank).
fn flip_diagonal(square: usize) -> usize {
    ((square >> 3) | (square << 3)) & 63
}

/// Static facts about a table that the indexing scheme depends on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    pub num_pieces: usize,
    pub has_pawns: bool,
    /// Number of pawns in the leading group and in the other group (0 if none).
    pub pawns: [usize; 2],
    /// True when only the two kings are unique pieces, which selects the
    /// king-pair encoding instead of the three-unique-piece encoding.
    pub kk_encoding: bool,
}

impl Layout {
    pub fn new(material: &Material) -> Layout {
        let white_pawns = material.count(Color::White, PieceType::Pawn) as usize;
        let black_pawns = material.count(Color::Black, PieceType::Pawn) as usize;
        let mut pawns = [white_pawns, black_pawns];
        if black_pawns > 0 && (white_pawns == 0 || white_pawns > black_pawns) {
            pawns.swap(0, 1);
        }
        Layout {
            num_pieces: material.total_pieces(),
            has_pawns: material.has_pawns(),
            pawns,
            kk_encoding: material.unique_piece_kinds() == 2,
        }
    }
}

/// Indexing parameters for one sub-table (one side to move, one leading pawn file).
#[derive(Clone, Debug, Default)]
pub(crate) struct EncInfo {
    /// Multiplier for each group of pieces, indexed by the position of the
    /// group's first piece in `pieces`.
    pub factor: [usize; MAX_PIECES],
    /// Piece codes in the order the encoder expects: 1-6 for white pawn to
    /// king, plus 8 for black.
    pub pieces: [u8; MAX_PIECES],
    /// Size of the group that starts at each position in `pieces`; 0 elsewhere.
    pub norm: [usize; MAX_PIECES],
}

/// Reads the per-sub-table header bytes at `header` and computes the indexing
/// parameters. `shift` selects the low (0) or high (4) nibble, which hold the
/// two sides to move. Returns the parameters and the number of positions.
pub(crate) fn init_enc_info(
    header: &[u8],
    layout: &Layout,
    shift: u32,
    file_class: usize,
) -> Result<(EncInfo, usize)> {
    let corrupt = Error::CorruptTable("bad encoding header");
    let n = layout.num_pieces;
    let more_pawns = layout.has_pawns && layout.pawns[1] > 0;
    let piece_offset = 1 + usize::from(more_pawns);

    let mut info = EncInfo::default();
    for (i, piece) in info.pieces[..n].iter_mut().enumerate() {
        let byte = *header.get(i + piece_offset).ok_or(corrupt.clone())?;
        *piece = (byte >> shift) & 0x0f;
    }
    let order = ((*header.first().ok_or(corrupt.clone())? >> shift) & 0x0f) as usize;
    let order2 = if more_pawns {
        ((*header.get(1).ok_or(corrupt.clone())? >> shift) & 0x0f) as usize
    } else {
        0x0f
    };

    // `k` is the number of pieces placed so far.
    let mut k = if layout.has_pawns {
        layout.pawns[0]
    } else if layout.kk_encoding {
        2
    } else {
        3
    };
    if k == 0 || k > n {
        return Err(corrupt);
    }
    info.norm[0] = k;
    if more_pawns {
        info.norm[k] = layout.pawns[1];
        k += info.norm[k];
    }
    // Group the remaining pieces: consecutive equal piece codes form a group.
    let mut i = k;
    while i < n {
        let mut j = i;
        while j < n && info.pieces[j] == info.pieces[i] {
            info.norm[i] += 1;
            j += 1;
        }
        i += info.norm[i];
    }

    let mut free_squares = 64 - k;
    let mut size = 1usize;
    let mut step = 0;
    while k < n || step == order || step == order2 {
        if step == order {
            info.factor[0] = size;
            size *= if layout.has_pawns {
                let leading = info.norm[0];
                if !(1..=6).contains(&leading) {
                    return Err(corrupt);
                }
                PAWN_FACTOR_FILE[leading - 1][file_class]
            } else if layout.kk_encoding {
                462
            } else {
                31332
            };
        } else if step == order2 {
            let leading = info.norm[0];
            info.factor[leading] = size;
            size *= subfactor(info.norm[leading], 48 - leading);
        } else {
            if info.norm[k] == 0 {
                return Err(corrupt);
            }
            info.factor[k] = size;
            size *= subfactor(info.norm[k], free_squares);
            free_squares -= info.norm[k];
            k += info.norm[k];
        }
        step += 1;
    }
    Ok((info, size))
}

/// The number of ways to place `k` identical pieces on `n` squares.
fn subfactor(k: usize, n: usize) -> usize {
    let mut numerator = n;
    let mut denominator = 1;
    for i in 1..k {
        numerator *= n - i;
        denominator *= i + 1;
    }
    numerator / denominator
}

/// Which family of indexing a table uses.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Encoding {
    /// No pawns on the board.
    Piece,
    /// Pawns on the board; sub-tables are split by the leading pawn's file.
    PawnFile,
}

/// Reorders the leading group of pawns so the pawn with the lowest `FLAP`
/// class comes first, and returns the file class (0-3) of that pawn.
pub(crate) fn leading_pawn(squares: &mut [usize; MAX_PIECES], layout: &Layout) -> usize {
    for i in 1..layout.pawns[0] {
        if FLAP[squares[0]] > FLAP[squares[i]] {
            squares.swap(0, i);
        }
    }
    const FILE_TO_FILE: [usize; 8] = [0, 1, 2, 3, 3, 2, 1, 0];
    FILE_TO_FILE[squares[0] & 7]
}

/// Computes the table index of a placement. `squares[i]` is the square of the
/// piece `info.pieces[i]`; the array is rearranged in the process.
pub(crate) fn encode(
    squares: &mut [usize; MAX_PIECES],
    info: &EncInfo,
    layout: &Layout,
    encoding: Encoding,
) -> usize {
    let n = layout.num_pieces;

    // Mirror left-right so the leading piece is on files a-d.
    if squares[0] & 0x04 != 0 {
        for square in squares[..n].iter_mut() {
            *square ^= 0x07;
        }
    }

    let mut k;
    let mut index;
    if encoding == Encoding::Piece {
        // Mirror top-bottom so the leading piece is on ranks 1-4.
        if squares[0] & 0x20 != 0 {
            for square in squares[..n].iter_mut() {
                *square ^= 0x38;
            }
        }

        // Mirror along the diagonal so that the first piece not on the
        // diagonal ends up below it.
        for i in 0..n {
            if OFF_DIAG[squares[i]] != 0 {
                let leading_limit = if layout.kk_encoding { 2 } else { 3 };
                if OFF_DIAG[squares[i]] > 0 && i < leading_limit {
                    for square in squares[..n].iter_mut() {
                        *square = flip_diagonal(*square);
                    }
                }
                break;
            }
        }

        if layout.kk_encoding {
            index = KK_IDX[TRIANGLE[squares[0]] as usize * 64 + squares[1]] as usize;
            k = 2;
        } else {
            index = encode_three_unique(squares);
            k = 3;
        }
        index *= info.factor[0];
    } else {
        // Leading pawns: order them and combine their squares.
        let leading = layout.pawns[0];
        for i in 1..leading {
            for j in (i + 1)..leading {
                if PAWN_TWIST[squares[i]] < PAWN_TWIST[squares[j]] {
                    squares.swap(i, j);
                }
            }
        }
        k = leading;
        index = PAWN_IDX[k - 1][FLAP[squares[0]] as usize];
        for i in 1..k {
            index += BINOMIAL[k - i][PAWN_TWIST[squares[i]] as usize];
        }
        index *= info.factor[0];

        // Pawns of the other color follow, placed on ranks 2-7 only.
        if layout.pawns[1] > 0 {
            let end = k + layout.pawns[1];
            squares[k..end].sort_unstable();
            let mut sum = 0;
            for i in k..end {
                let square = squares[i];
                let skipped = squares[..k].iter().filter(|&&s| square > s).count();
                sum += BINOMIAL[i - k + 1][square - skipped - 8];
            }
            index += sum * info.factor[k];
            k = end;
        }
    }

    // Remaining groups of identical pieces.
    while k < n {
        let end = k + info.norm[k];
        squares[k..end].sort_unstable();
        let mut sum = 0;
        for i in k..end {
            let square = squares[i];
            let skipped = squares[..k].iter().filter(|&&s| square > s).count();
            sum += BINOMIAL[i - k + 1][square - skipped];
        }
        index += sum * info.factor[k];
        k = end;
    }
    index
}

/// Numbers the placement of the three leading unique pieces, whose squares
/// are in the lower-left triangle of the board after symmetry reduction.
fn encode_three_unique(squares: &[usize; MAX_PIECES]) -> usize {
    let (a, b, c) = (squares[0], squares[1], squares[2]);
    let second_shift = usize::from(b > a);
    let third_shift = usize::from(c > a) + usize::from(c > b);

    if OFF_DIAG[a] != 0 {
        TRIANGLE[a] as usize * 63 * 62 + (b - second_shift) * 62 + (c - third_shift)
    } else if OFF_DIAG[b] != 0 {
        6 * 63 * 62 + DIAG[a] as usize * 28 * 62 + LOWER[b] as usize * 62 + c - third_shift
    } else if OFF_DIAG[c] != 0 {
        6 * 63 * 62
            + 4 * 28 * 62
            + DIAG[a] as usize * 7 * 28
            + (DIAG[b] as usize - second_shift) * 28
            + LOWER[c] as usize
    } else {
        6 * 63 * 62
            + 4 * 28 * 62
            + 4 * 7 * 28
            + DIAG[a] as usize * 7 * 6
            + (DIAG[b] as usize - second_shift) * 6
            + (DIAG[c] as usize - third_shift)
    }
}
