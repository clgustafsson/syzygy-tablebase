//! Error type for tablebase operations.

use std::fmt;

use crate::position::{FenError, Move};

/// Everything that can go wrong while loading tables or probing a position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A file or directory could not be read.
    Io(String),
    /// No table is available for the position's material, for example
    /// `"KQvKR"`. Either the file is missing or the position has too many pieces.
    MissingTable(String),
    /// A table file is damaged or not a Syzygy table. The text says what check failed.
    CorruptTable(&'static str),
    /// The move is not legal in the position.
    IllegalMove(Move),
    /// The FEN string could not be parsed.
    InvalidFen(FenError),
    /// The position still has castling rights. Tablebases do not cover those positions.
    CastlingRights,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(message) => write!(f, "I/O error: {message}"),
            Error::MissingTable(name) => write!(f, "no tablebase available for {name}"),
            Error::CorruptTable(reason) => write!(f, "corrupt tablebase file: {reason}"),
            Error::IllegalMove(mv) => write!(f, "illegal move {mv}"),
            Error::InvalidFen(error) => write!(f, "{error}"),
            Error::CastlingRights => write!(f, "positions with castling rights cannot be probed"),
        }
    }
}

impl std::error::Error for Error {}

impl From<FenError> for Error {
    fn from(error: FenError) -> Error {
        Error::InvalidFen(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
