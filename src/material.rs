//! The material on the board, which identifies a tablebase file.

use std::fmt;

use crate::engine::ENGINE_PIECE_INDEX;
use crate::engine::board::Position as Board;
use crate::position::Position;
use crate::types::{Color, PieceType};

/// The most pieces (kings included) that a Syzygy table can cover.
pub(crate) const MAX_PIECES: usize = 7;

/// Piece letters in the order used by table names: strongest first.
const NAME_ORDER: [PieceType; 6] = [
    PieceType::King,
    PieceType::Queen,
    PieceType::Rook,
    PieceType::Bishop,
    PieceType::Knight,
    PieceType::Pawn,
];

/// How many pieces of each type each side has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Material {
    counts: [[u8; 6]; 2],
}

impl Material {
    /// Counts the pieces in a position.
    pub fn from_position(position: &Position) -> Material {
        Material::from_board(position.board())
    }

    pub(crate) fn from_board(board: &Board) -> Material {
        let mut counts = [[0u8; 6]; 2];
        for piece_type in PieceType::ALL {
            let slot = ENGINE_PIECE_INDEX[piece_type.index()];
            counts[Color::White.index()][piece_type.index()] =
                board.w_piece_board[slot].count_ones() as u8;
            counts[Color::Black.index()][piece_type.index()] =
                board.b_piece_board[slot].count_ones() as u8;
        }
        Material { counts }
    }

    /// Parses a table name such as `"KQvKR"` or `"KRPvKP"`.
    ///
    /// Returns `None` unless each side has exactly one king and the total
    /// number of pieces is between 2 and 7.
    pub fn from_name(name: &str) -> Option<Material> {
        let (white, black) = name.split_once('v')?;
        let mut counts = [[0u8; 6]; 2];
        for (side, text) in [white, black].into_iter().enumerate() {
            for c in text.chars() {
                // Only uppercase letters are valid in file names.
                if !c.is_ascii_uppercase() {
                    return None;
                }
                let piece_type = PieceType::from_char(c)?;
                counts[side][piece_type.index()] =
                    counts[side][piece_type.index()].saturating_add(1);
            }
        }
        let material = Material { counts };
        let has_one_king_each = material.count(Color::White, PieceType::King) == 1
            && material.count(Color::Black, PieceType::King) == 1;
        let total = material.total_pieces();
        (has_one_king_each && total <= MAX_PIECES).then_some(material)
    }

    pub fn count(&self, color: Color, piece_type: PieceType) -> u8 {
        self.counts[color.index()][piece_type.index()]
    }

    pub fn total_pieces(&self) -> usize {
        self.counts.iter().flatten().map(|&n| n as usize).sum()
    }

    pub fn has_pawns(&self) -> bool {
        self.count(Color::White, PieceType::Pawn) > 0
            || self.count(Color::Black, PieceType::Pawn) > 0
    }

    /// The same material with the colors swapped.
    pub fn flipped(&self) -> Material {
        Material {
            counts: [self.counts[1], self.counts[0]],
        }
    }

    /// The number of piece types of which each side has exactly one piece.
    /// Tables where only the two kings are unique use a different encoding.
    pub(crate) fn unique_piece_kinds(&self) -> usize {
        self.counts.iter().flatten().filter(|&&n| n == 1).count()
    }
}

impl fmt::Display for Material {
    /// Formats as a table name, white pieces first: `KQvKR`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (side, color) in [Color::White, Color::Black].into_iter().enumerate() {
            if side == 1 {
                write!(f, "v")?;
            }
            for piece_type in NAME_ORDER {
                for _ in 0..self.count(color, piece_type) {
                    write!(f, "{}", piece_type.to_char())?;
                }
            }
        }
        Ok(())
    }
}
