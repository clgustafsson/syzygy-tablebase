//! Reader for Syzygy endgame tablebases, with no dependencies.
//!
//! Syzygy tablebases (`.rtbw` and `.rtbz` files) give the exact result of
//! chess endgames with few pieces. This crate loads those files and answers
//! two questions about a [`Position`]:
//!
//! * [`Tablebase::probe_wdl`]: is it a win, draw or loss for the side to move?
//! * [`Tablebase::probe_dtz`]: how many plies until the next capture or pawn move
//!   in the best line? Engines use this to make progress and respect the 50-move rule.
//!
//! [`Tablebase::rank_moves`] combines both to order the legal moves at the root.
//!
//! A [`Position`] is always created from a FEN string with
//! [`Position::from_fen`]. Follow a search with [`Position::make_move`] and
//! [`Position::unmake_move`] instead of creating a new position for every
//! node. The [`Tablebase`] holds the table files only, so one can be shared by
//! all search threads, each with its own `Position`. The crate has its own
//! bitboard move generator, so it does not depend on any engine.
//!
//! ```no_run
//! use syzygy_tablebase::{Position, Tablebase, Wdl};
//!
//! let mut tablebase = Tablebase::new();
//! tablebase.add_directory("tablebase").unwrap();
//!
//! let position = Position::from_fen("8/8/8/8/8/2k5/8/K2Q4 w - - 0 1").unwrap();
//! assert_eq!(tablebase.probe_wdl(&position).unwrap(), Wdl::Win);
//! ```
//!
//! The indexing and decompression code is a port of Ronald de Man's reference
//! implementation (MIT license), as found in the Fathom project.

mod encoding;
mod engine;
mod error;
mod material;
mod position;
mod table;
mod tablebase;
mod tables;
mod types;

pub use error::{Error, Result};
pub use material::Material;
pub use position::{FenError, Move, Position};
pub use tablebase::{Dtz, RankedMove, Tablebase, Wdl};
pub use types::{Color, Piece, PieceType, Square};
