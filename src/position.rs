//! A chess position, backed by the bitboard move generator in [`crate::engine`].
//!
//! Positions are created from FEN with [`Position::from_fen`] and written back
//! with [`Position::to_fen`]. Moves are played with [`Position::make_move`] and
//! taken back with [`Position::unmake_move`], so one `Position` can follow a
//! search without being rebuilt.

use std::fmt;
use std::str::FromStr;

use crate::engine::board::{EMPTY, Position as Board, WHITE};
use crate::engine::mve::{
    CAPTURE, DOUBLE_PAWN_PUSH, EN_PASSANT_CAPTURE, KING_CASTLE, MOVE_FLAG, MOVE_FROM, MOVE_TO,
    Move as EngineMove, PROMOTION, QUEEN_CASTLE,
};
use crate::engine::piece::{KING, NONE, PAWN};
use crate::engine::{self, ENGINE_PIECE_INDEX, ENGINE_PIECE_TYPE};
use crate::error::{Error, Result as CrateResult};
use crate::types::{Color, Piece, PieceType, Square};

/// A chess move: a source square, a destination square and an optional promotion.
/// Castling is written as a king move of two squares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Move {
    pub from: Square,
    pub to: Square,
    pub promotion: Option<PieceType>,
}

impl fmt::Display for Move {
    /// Formats the move in UCI notation, for example `e2e4` or `a7a8q`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.from, self.to)?;
        if let Some(piece_type) = self.promotion {
            write!(f, "{}", piece_type.to_char().to_ascii_lowercase())?;
        }
        Ok(())
    }
}

/// Converts a move from the engine's encoding.
pub(crate) fn move_from_engine(mv: EngineMove) -> Move {
    let promotion = if mv & PROMOTION == PROMOTION {
        // The two low flag bits select knight, bishop, rook or queen.
        Some(ENGINE_PIECE_TYPE[((mv & MOVE_FLAG) >> 12 & 3) as usize])
    } else {
        None
    };
    Move {
        from: engine::from_engine_square((mv & MOVE_FROM) as u8),
        to: engine::from_engine_square(((mv & MOVE_TO) >> 6) as u8),
        promotion,
    }
}

/// A chess position together with the moves played since it was created.
///
/// Cloning a `Position` copies its history too.
#[derive(Clone)]
pub struct Position {
    board: Board,
    /// For each move made: the position before it and the move. Used by
    /// [`Position::unmake_move`].
    history: Vec<(Board, Move)>,
}

impl fmt::Debug for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Position({})", self.to_fen())
    }
}

impl Position {
    pub(crate) fn board(&self) -> &Board {
        &self.board
    }

    pub fn side_to_move(&self) -> Color {
        if self.board.color_to_move == WHITE {
            Color::White
        } else {
            Color::Black
        }
    }

    /// The square a pawn skipped over with a double push on the previous
    /// move, if any.
    pub fn en_passant(&self) -> Option<Square> {
        let target = self.board.en_passant_target_square;
        (target != EMPTY).then(|| engine::from_engine_square(target.trailing_zeros() as u8))
    }

    /// Whether either side can still castle. Tablebases only cover positions
    /// without castling rights, so probing such a position is an error.
    pub fn castling_rights(&self) -> bool {
        self.board.castling_rights.iter().any(|&right| right)
    }

    /// Plies since the last capture or pawn move.
    pub fn halfmove_clock(&self) -> u32 {
        self.board.half_move_clock
    }

    /// The move number, starting at 1 and increasing after each Black move.
    pub fn fullmove_number(&self) -> u32 {
        self.board.full_moves
    }

    pub fn piece_at(&self, square: Square) -> Option<Piece> {
        let index = engine::flip_square_index(square.index());
        let kind = self.board.pieces[index];
        if kind == NONE {
            return None;
        }
        let color = if self.board.w_board >> index & 1 == 1 {
            Color::White
        } else {
            Color::Black
        };
        Some(Piece::new(color, ENGINE_PIECE_TYPE[kind as usize]))
    }

    /// Whether the side to move is in check.
    pub fn is_check(&self) -> bool {
        self.board.clone().update_check_and_pinned() > 0
    }

    /// Whether the side to move is checkmated.
    pub fn is_checkmate(&self) -> bool {
        self.is_check() && self.legal_moves().is_empty()
    }

    /// All legal moves for the side to move.
    pub fn legal_moves(&self) -> Vec<Move> {
        let mut board = self.board.clone();
        let (moves, count) = board.legal_moves();
        moves[..count]
            .iter()
            .map(|&mv| move_from_engine(mv))
            .collect()
    }

    /// Plays `mv`, after checking that it is legal.
    ///
    /// Returns [`Error::IllegalMove`] and leaves the position unchanged if it
    /// is not. Generating the legal moves for that check makes this several
    /// times slower than [`Position::make_move_unchecked`], which is meant
    /// for moves from a trusted source such as your own move generator.
    pub fn make_move(&mut self, mv: Move) -> CrateResult<()> {
        let (moves, count) = self.board.legal_moves();
        let engine_move = moves[..count]
            .iter()
            .copied()
            .find(|&candidate| move_from_engine(candidate) == mv)
            .ok_or(Error::IllegalMove(mv))?;
        self.play(engine_move, mv);
        Ok(())
    }

    /// Plays `mv` without checking that it is legal. This is much faster than
    /// [`Position::make_move`].
    ///
    /// The caller must guarantee that the move is legal. If it is not, the
    /// position becomes meaningless and later calls may panic or return wrong
    /// results. It cannot cause memory unsafety.
    ///
    /// # Panics
    /// Panics if there is no piece of the side to move on `mv.from`.
    pub fn make_move_unchecked(&mut self, mv: Move) {
        let engine_move = self.engine_move(mv);
        self.play(engine_move, mv);
    }

    /// Takes back the last move played with [`Position::make_move`] or
    /// [`Position::make_move_unchecked`] and returns it. Returns `None` if no
    /// move has been played since the position was created with
    /// [`Position::from_fen`].
    pub fn unmake_move(&mut self) -> Option<Move> {
        let (board, mv) = self.history.pop()?;
        self.board = board;
        Some(mv)
    }

    fn play(&mut self, engine_move: EngineMove, mv: Move) {
        let before = self.board.clone();
        self.board.make_move(engine_move);
        self.history.push((before, mv));
    }

    /// Adds the flags that the engine's move encoding needs (capture, double
    /// push, en passant, castling, promotion) by looking at the board.
    fn engine_move(&self, mv: Move) -> EngineMove {
        let from = engine::flip_square_index(mv.from.index());
        let to = engine::flip_square_index(mv.to.index());
        let piece = self.board.pieces[from];
        let own_pieces = if self.board.color_to_move == WHITE {
            self.board.w_board
        } else {
            self.board.b_board
        };
        assert!(
            piece != NONE && own_pieces >> from & 1 == 1,
            "no piece of the side to move on {}",
            mv.from
        );

        let is_capture = self.board.pieces[to] != NONE;
        let is_pawn = piece == PAWN as u8;
        let mut flags: EngineMove = 0;
        if is_capture {
            flags |= CAPTURE;
        } else if is_pawn && from % 8 != to % 8 {
            // A pawn moving diagonally onto an empty square is an en passant capture.
            flags |= EN_PASSANT_CAPTURE;
        }
        if is_pawn && from.abs_diff(to) == 16 {
            flags |= DOUBLE_PAWN_PUSH;
        }
        if piece == KING as u8 && from.abs_diff(to) == 2 {
            // The engine numbers files from h (0) to a (7): g is 1 and c is 5.
            flags |= if to % 8 == 1 {
                KING_CASTLE
            } else {
                QUEEN_CASTLE
            };
        }
        if let Some(promoted) = mv.promotion {
            let piece_index = ENGINE_PIECE_INDEX[promoted.index()] as EngineMove;
            flags |= PROMOTION | (piece_index << 12);
        }
        from as EngineMove | (to as EngineMove) << 6 | flags
    }

    /// The position as a FEN string.
    pub fn to_fen(&self) -> String {
        let mut fen = String::new();
        for rank in (0..8).rev() {
            let mut empty = 0;
            for file in 0..8 {
                match self.piece_at(Square::new(file, rank)) {
                    Some(piece) => {
                        if empty > 0 {
                            fen.push_str(&empty.to_string());
                            empty = 0;
                        }
                        fen.push_str(&piece.to_string());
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
        let side = match self.side_to_move() {
            Color::White => 'w',
            Color::Black => 'b',
        };
        let en_passant = self
            .en_passant()
            .map_or("-".to_string(), |square| square.to_string());
        format!(
            "{fen} {side} {} {en_passant} {} {}",
            castling_text(&self.board.castling_rights),
            self.halfmove_clock(),
            self.fullmove_number()
        )
    }

    /// Parses a position from FEN. The halfmove and fullmove counters are optional.
    ///
    /// Castling rights that the placement of the king and rooks makes impossible are dropped.
    /// Each side must have exactly one king, at most 16 pieces and at most 8
    /// pawns, and no pawn may stand on the first or last rank. The kings must
    /// not be adjacent and the side not to move must not be in check. An en
    /// passant square must be one that a double pawn push could just have created.
    pub fn from_fen(fen: &str) -> Result<Position, FenError> {
        let parsed = ParsedFen::parse(fen)?;
        let board = Board::from_fen(&parsed.engine_fen());
        check_playable(&board)?;
        Ok(Position {
            board,
            history: Vec::new(),
        })
    }
}

impl FromStr for Position {
    type Err = FenError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Position::from_fen(s)
    }
}

/// Castling rights in FEN notation: `KQkq` letters or `-`.
fn castling_text(rights: &[bool; 4]) -> String {
    let text: String = ['K', 'Q', 'k', 'q']
        .into_iter()
        .zip(rights)
        .filter_map(|(letter, &allowed)| allowed.then_some(letter))
        .collect();
    if text.is_empty() {
        "-".to_string()
    } else {
        text
    }
}

/// A FEN string that has been checked field by field.
///
/// The engine's own FEN parser panics on malformed input, so this crate
/// checks the text first and hands the engine a rebuilt, well-formed string.
struct ParsedFen {
    grid: [Option<Piece>; 64],
    side: Color,
    castling: [bool; 4],
    en_passant: Option<Square>,
    halfmove: u32,
    fullmove: u32,
}

impl ParsedFen {
    fn parse(fen: &str) -> Result<ParsedFen, FenError> {
        let mut fields = fen.split_whitespace();
        let placement = fields.next().ok_or(FenError("missing piece placement"))?;
        let side = fields.next().ok_or(FenError("missing side to move"))?;
        let castling = fields.next().unwrap_or("-");
        let en_passant = fields.next().unwrap_or("-");
        let halfmove = fields.next().unwrap_or("0");
        let fullmove = fields.next().unwrap_or("1");
        if fields.next().is_some() {
            return Err(FenError("too many fields"));
        }

        let grid = parse_placement(placement)?;
        let side = match side {
            "w" => Color::White,
            "b" => Color::Black,
            _ => return Err(FenError("side to move must be w or b")),
        };
        let castling = remove_impossible_castling(parse_castling(castling)?, &grid);
        let en_passant = match en_passant {
            "-" => None,
            text => {
                let square =
                    Square::from_algebraic(text).ok_or(FenError("invalid en passant square"))?;
                check_en_passant(&grid, side, square)?;
                Some(square)
            }
        };
        // The counters are capped so that adding to them can never overflow.
        let halfmove = match halfmove.parse() {
            Ok(number) if number <= MAX_COUNTER => number,
            _ => return Err(FenError("invalid halfmove clock")),
        };
        let fullmove = match fullmove.parse() {
            Ok(number) if (1..=MAX_COUNTER).contains(&number) => number,
            _ => return Err(FenError("invalid fullmove number")),
        };
        Ok(ParsedFen {
            grid,
            side,
            castling,
            en_passant,
            halfmove,
            fullmove,
        })
    }

    /// The position as a FEN string in the exact shape the engine's parser expects.
    fn engine_fen(&self) -> String {
        let mut fen = String::new();
        for rank in (0..8).rev() {
            let mut empty = 0;
            for file in 0..8 {
                match self.grid[Square::new(file, rank).index()] {
                    Some(piece) => {
                        if empty > 0 {
                            fen.push_str(&empty.to_string());
                            empty = 0;
                        }
                        fen.push_str(&piece.to_string());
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
        let side = if self.side == Color::White { 'w' } else { 'b' };
        let en_passant = self
            .en_passant
            .map_or("-".to_string(), |square| square.to_string());
        format!(
            "{fen} {side} {} {en_passant} {} {}",
            castling_text(&self.castling),
            self.halfmove,
            self.fullmove
        )
    }
}

fn parse_placement(placement: &str) -> Result<[Option<Piece>; 64], FenError> {
    let ranks: Vec<&str> = placement.split('/').collect();
    if ranks.len() != 8 {
        return Err(FenError("piece placement must have 8 ranks"));
    }
    let mut grid = [None; 64];
    for (row, rank_text) in ranks.iter().enumerate() {
        let rank = 7 - row as u8;
        let mut file = 0u8;
        for c in rank_text.chars() {
            if let Some(empty) = c.to_digit(10) {
                if !(1..=8).contains(&empty) {
                    return Err(FenError("invalid number of empty squares"));
                }
                file = file.saturating_add(empty as u8);
            } else {
                let piece = Piece::from_char(c).ok_or(FenError("invalid piece letter"))?;
                if file >= 8 {
                    return Err(FenError("rank has more than 8 files"));
                }
                grid[Square::new(file, rank).index()] = Some(piece);
                file += 1;
            }
        }
        if file != 8 {
            return Err(FenError("rank does not have 8 files"));
        }
    }
    for color in [Color::White, Color::Black] {
        let count = |piece_type| {
            grid.iter()
                .filter(|&&piece| piece == Some(Piece::new(color, piece_type)))
                .count()
        };
        if count(PieceType::King) != 1 {
            return Err(FenError("each side needs exactly one king"));
        }
        if count(PieceType::Pawn) > 8 {
            return Err(FenError("a side has more than 8 pawns"));
        }
        let pieces = grid
            .iter()
            .filter(|piece| matches!(piece, Some(p) if p.color == color))
            .count();
        if pieces > 16 {
            return Err(FenError("a side has more than 16 pieces"));
        }
    }
    let last_ranks = (0..8).flat_map(|file| [Square::new(file, 0), Square::new(file, 7)]);
    for square in last_ranks {
        if matches!(grid[square.index()], Some(p) if p.piece_type == PieceType::Pawn) {
            return Err(FenError("pawn on the first or last rank"));
        }
    }
    Ok(grid)
}

fn parse_castling(text: &str) -> Result<[bool; 4], FenError> {
    let mut rights = [false; 4];
    if text == "-" {
        return Ok(rights);
    }
    for c in text.chars() {
        let slot = match c {
            'K' => 0,
            'Q' => 1,
            'k' => 2,
            'q' => 3,
            _ => return Err(FenError("invalid castling rights")),
        };
        rights[slot] = true;
    }
    Ok(rights)
}

/// Rejects positions that cannot occur in a game, because the move generator
/// is only meant for legal positions.
fn check_playable(board: &Board) -> Result<(), FenError> {
    let white_king = board.w_piece_board[KING].trailing_zeros();
    let black_king = board.b_piece_board[KING].trailing_zeros();
    if (white_king % 8).abs_diff(black_king % 8) <= 1
        && (white_king / 8).abs_diff(black_king / 8) <= 1
    {
        return Err(FenError("the kings are adjacent"));
    }

    // Hand the move to the other side to see whether its king is attacked.
    let mut other_side = board.clone();
    other_side.color_to_move = !other_side.color_to_move;
    if other_side.update_check_and_pinned() > 0 {
        return Err(FenError("the side not to move is in check"));
    }
    Ok(())
}

/// Largest halfmove or fullmove counter accepted in a FEN string.
const MAX_COUNTER: u32 = u32::MAX / 2;

/// Clears castling rights that the piece placement makes impossible: the
/// king must stand on e1 or e8 and the rook on its corner. The engine trusts
/// the rights and would otherwise castle with a piece that is not there.
fn remove_impossible_castling(mut rights: [bool; 4], grid: &[Option<Piece>; 64]) -> [bool; 4] {
    let at = |name: &str| grid[Square::from_algebraic(name).unwrap().index()];
    // Order of `rights`: white kingside, white queenside, black kingside, black queenside.
    let setups = [
        (Color::White, "e1", "h1"),
        (Color::White, "e1", "a1"),
        (Color::Black, "e8", "h8"),
        (Color::Black, "e8", "a8"),
    ];
    for (right, (color, king_square, rook_square)) in rights.iter_mut().zip(setups) {
        let king_in_place = at(king_square) == Some(Piece::new(color, PieceType::King));
        let rook_in_place = at(rook_square) == Some(Piece::new(color, PieceType::Rook));
        *right &= king_in_place && rook_in_place;
    }
    rights
}

/// An en passant square must lie behind a pawn that has just advanced two
/// squares: the square and the pawn's starting square are empty, and the
/// pawn belongs to the side that is not to move.
fn check_en_passant(
    grid: &[Option<Piece>; 64],
    side_to_move: Color,
    square: Square,
) -> Result<(), FenError> {
    let (target_rank, pawn_rank, start_rank, pawn_color) = match side_to_move {
        Color::White => (5, 4, 6, Color::Black),
        Color::Black => (2, 3, 1, Color::White),
    };
    let file = square.file();
    let valid = square.rank() == target_rank
        && grid[square.index()].is_none()
        && grid[Square::new(file, start_rank).index()].is_none()
        && grid[Square::new(file, pawn_rank).index()]
            == Some(Piece::new(pawn_color, PieceType::Pawn));
    if valid {
        Ok(())
    } else {
        Err(FenError("invalid en passant square"))
    }
}

/// The error returned when a FEN string cannot be parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FenError(&'static str);

impl fmt::Display for FenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid FEN: {}", self.0)
    }
}

impl std::error::Error for FenError {}
