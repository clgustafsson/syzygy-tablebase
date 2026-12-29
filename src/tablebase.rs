//! The public probing interface.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::engine::board::{Position as Board, WHITE};
use crate::engine::mve::{CAPTURE, EN_PASSANT_CAPTURE, MOVE_FLAG, MOVE_FROM, Move as EngineMove};
use crate::engine::piece::PAWN;
use crate::error::{Error, Result};
use crate::material::Material;
use crate::position::{Move, Position, move_from_engine};
use crate::table::{Lookup, Table, TableKind};

/// The theoretical result of a position for the side to move, taking the
/// 50-move rule into account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Wdl {
    /// The side to move loses.
    Loss,
    /// The side to move loses, but the opponent cannot force the win before
    /// the 50-move rule makes it a draw.
    BlessedLoss,
    Draw,
    /// The side to move wins, but cannot force it before the 50-move rule
    /// makes it a draw.
    CursedWin,
    /// The side to move wins.
    Win,
}

impl Wdl {
    fn from_value(value: i32) -> Wdl {
        match value {
            -2 => Wdl::Loss,
            -1 => Wdl::BlessedLoss,
            0 => Wdl::Draw,
            1 => Wdl::CursedWin,
            _ => Wdl::Win,
        }
    }

    /// The result for the opponent.
    pub fn opposite(self) -> Wdl {
        Wdl::from_value(-(self as i32 - 2))
    }
}

/// Distance to zeroing for the side to move: the number of plies until the
/// next capture or pawn move in the best line.
///
/// The value follows the Syzygy convention:
///
/// * `0`: draw.
/// * `1..=100`: win in that many plies to the next zeroing move, assuming the
///   halfmove clock is 0.
/// * `101..`: cursed win (a win that the 50-move rule turns into a draw).
/// * `-1..=-100`: loss, mirrored the same way.
/// * `..=-101`: blessed loss.
///
/// The value can be off by one ply. A win is safe if
/// `dtz + halfmove_clock <= 99`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dtz(pub i32);

/// The values of `Wdl` as stored, indexed by `wdl + 2`, expressed as a DTZ
/// for a position whose best move is a zeroing move.
const WDL_TO_DTZ: [i32; 5] = [-1, -101, 0, 101, 1];

/// One table (a material configuration) and its lazily loaded files.
struct Entry {
    /// Material in the orientation of the file name.
    material: Material,
    wdl_path: PathBuf,
    dtz_path: Option<PathBuf>,
    wdl: OnceLock<Result<Table>>,
    dtz: OnceLock<Result<Table>>,
}

impl Entry {
    fn table(&self, kind: TableKind) -> Result<&Table> {
        let (cell, path) = match kind {
            TableKind::Wdl => (&self.wdl, Some(&self.wdl_path)),
            TableKind::Dtz => (&self.dtz, self.dtz_path.as_ref()),
        };
        let path = path.ok_or_else(|| Error::MissingTable(format!("{} (DTZ)", self.material)))?;
        cell.get_or_init(|| {
            let bytes =
                fs::read(path).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
            Table::parse(bytes, kind, self.material)
        })
        .as_ref()
        .map_err(Clone::clone)
    }
}

/// A set of Syzygy tablebase files.
///
/// Create it, add the directories that contain the files, then probe
/// [`Position`]s. Files are read the first time a position needs them. Probing
/// takes `&self`, so a `Tablebase` can be shared between threads.
///
/// ```no_run
/// use syzygy_tablebase::{Position, Tablebase, Wdl};
///
/// let mut tablebase = Tablebase::new();
/// tablebase.add_directory("tablebase").unwrap();
/// let position = Position::from_fen("8/8/8/8/8/2k5/8/K2Q4 w - - 0 1").unwrap();
/// assert_eq!(tablebase.probe_wdl(&position).unwrap(), Wdl::Win);
/// ```
#[derive(Default)]
pub struct Tablebase {
    entries: Vec<Entry>,
    /// Maps the material of either orientation to an index into `entries`.
    index: HashMap<Material, usize>,
    max_pieces: usize,
}

impl Tablebase {
    pub fn new() -> Tablebase {
        Tablebase::default()
    }

    /// Registers every `.rtbw` file in `directory`, and the matching `.rtbz`
    /// file when present. Returns the number of tables found. Nothing is
    /// read into memory yet.
    pub fn add_directory<P: AsRef<Path>>(&mut self, directory: P) -> Result<usize> {
        let directory = directory.as_ref();
        let listing = fs::read_dir(directory)
            .map_err(|e| Error::Io(format!("{}: {e}", directory.display())))?;

        let mut found = 0;
        for item in listing {
            let path = item
                .map_err(|e| Error::Io(format!("{}: {e}", directory.display())))?
                .path();
            if path.extension().and_then(|e| e.to_str()) != Some("rtbw") {
                continue;
            }
            let Some(material) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(Material::from_name)
            else {
                continue;
            };
            if self.index.contains_key(&material) {
                continue;
            }

            let dtz_path = path.with_extension("rtbz");
            let entry = Entry {
                material,
                wdl_path: path,
                dtz_path: dtz_path.is_file().then_some(dtz_path),
                wdl: OnceLock::new(),
                dtz: OnceLock::new(),
            };
            self.index.insert(material, self.entries.len());
            self.index.insert(material.flipped(), self.entries.len());
            self.max_pieces = self.max_pieces.max(material.total_pieces());
            self.entries.push(entry);
            found += 1;
        }
        Ok(found)
    }

    /// Reads and checks every registered file now instead of on first use.
    ///
    /// Call this at startup to avoid the delay of loading a table in the
    /// middle of a search, and to find damaged files early. Files are read
    /// fully into memory, so this needs as much memory as the files take.
    pub fn preload(&self) -> Result<()> {
        for entry in &self.entries {
            entry.table(TableKind::Wdl)?;
            if entry.dtz_path.is_some() {
                entry.table(TableKind::Dtz)?;
            }
        }
        Ok(())
    }

    /// The number of pieces (kings included) of the largest registered table.
    pub fn max_pieces(&self) -> usize {
        self.max_pieces
    }

    /// Whether a table for this material is registered.
    pub fn has_table(&self, material: &Material) -> bool {
        self.index.contains_key(material)
    }

    /// Win/draw/loss of a position for the side to move.
    ///
    /// The position must have no castling rights. The halfmove clock is
    /// ignored: the result assumes it is 0.
    pub fn probe_wdl(&self, position: &Position) -> Result<Wdl> {
        validate(position.board())?;
        let (value, _) = self.search_wdl(&mut position.board().clone())?;
        Ok(Wdl::from_value(value))
    }

    /// Distance to zeroing of a position, see [`Dtz`]. Requires the `.rtbz`
    /// files in addition to the `.rtbw` files.
    pub fn probe_dtz(&self, position: &Position) -> Result<Dtz> {
        validate(position.board())?;
        Ok(Dtz(self.search_dtz(&mut position.board().clone())?))
    }

    /// Ranks every legal move of a position by tablebase result, best first.
    ///
    /// Each entry holds the move, the result after it and the distance to
    /// zeroing, both from the point of view of the side that moves. The
    /// distance is counted from the given position, as the root of a search:
    /// a capture or pawn move that keeps the win has DTZ 1. Winning moves
    /// come first, the quickest win leading, then draws, then losses with the
    /// slowest loss first.
    pub fn rank_moves(&self, position: &Position) -> Result<Vec<RankedMove>> {
        validate(position.board())?;
        let mut board = position.board().clone();
        let (moves, count) = board.legal_moves();
        let mut ranked = Vec::with_capacity(count);
        for &mv in &moves[..count] {
            // A capture or pawn move resets the halfmove clock, so the
            // distance to zeroing after it is not measured from this root.
            let zeroing = is_capture(mv) || is_pawn_move(&board, mv);
            let mut after = board.clone();
            after.make_move(mv);
            let (value, _) = self.search_wdl(&mut after)?;
            let wdl = Wdl::from_value(-value);
            let distance = if zeroing {
                WDL_TO_DTZ[(-value + 2) as usize]
            } else {
                // The position after the move is one ply further from the
                // zeroing move than the root is.
                let after_dtz = -self.search_dtz(&mut after)?;
                let distance = after_dtz + after_dtz.signum();
                if distance == 2 && is_checkmate(&mut after) {
                    1
                } else {
                    distance
                }
            };
            ranked.push(RankedMove {
                mv: move_from_engine(mv),
                wdl,
                dtz: Dtz(distance),
            });
        }
        ranked.sort_by_key(|m| (std::cmp::Reverse(m.wdl), m.dtz));
        Ok(ranked)
    }

    /// Looks up the stored value of the position in a table file.
    fn lookup(&self, board: &Board, kind: TableKind, wdl: i32) -> Result<Lookup> {
        let material = Material::from_board(board);
        let index = *self
            .index
            .get(&material)
            .ok_or_else(|| Error::MissingTable(material.to_string()))?;
        let entry = &self.entries[index];
        let table = entry.table(kind)?;

        let to_move_is_white = board.color_to_move == WHITE;
        let (flip, black_side) = if table.symmetric {
            (!to_move_is_white, false)
        } else {
            let flip = material != table.material;
            (flip, to_move_is_white == flip)
        };
        table.probe(board, flip, black_side, wdl)
    }

    /// The stored WDL value of a position, ignoring captures.
    fn table_wdl(&self, board: &Board) -> Result<i32> {
        if (board.w_board | board.b_board).count_ones() == 2 {
            return Ok(0); // king versus king
        }
        match self.lookup(board, TableKind::Wdl, 0)? {
            Lookup::Value(value) => Ok(value),
            Lookup::WrongSide => Err(Error::CorruptTable("WDL table lacks a side to move")),
        }
    }

    /// Alpha-beta search over captures only. The tables hold the correct value
    /// of a position as long as no capture is better.
    fn search_captures(&self, board: &mut Board, mut alpha: i32, beta: i32) -> Result<i32> {
        let (moves, count) = board.legal_captures();
        for &mv in &moves[..count] {
            if !is_capture(mv) {
                continue;
            }
            let mut after = board.clone();
            after.make_move(mv);
            let value = -self.search_captures(&mut after, -beta, -alpha)?;
            if value > alpha {
                if value >= beta {
                    return Ok(value);
                }
                alpha = value;
            }
        }
        Ok(alpha.max(self.table_wdl(board)?))
    }

    /// The WDL value of a position as -2..=2, and whether the best move is
    /// known to be a capture or an en passant capture.
    fn search_wdl(&self, board: &mut Board) -> Result<(i32, bool)> {
        // Resolve captures. En passant captures are tracked separately
        // because the tables ignore en passant rights.
        let mut best_capture = -3;
        let mut best_en_passant = -3;
        let (captures, count) = board.legal_captures();
        for &mv in &captures[..count] {
            if !is_capture(mv) {
                continue;
            }
            let mut after = board.clone();
            after.make_move(mv);
            let value = -self.search_captures(&mut after, -2, -best_capture)?;
            if value > best_capture {
                if value == 2 {
                    return Ok((2, true));
                }
                if !is_en_passant(mv) {
                    best_capture = value;
                } else if value > best_en_passant {
                    best_en_passant = value;
                }
            }
        }

        let table_value = self.table_wdl(board)?;

        // max(table_value, best_capture) is the value without en passant
        // rights. With en passant, the position is worth at least as much,
        // except when the table value comes from a stalemate.
        if best_en_passant > best_capture {
            if best_en_passant > table_value {
                return Ok((best_en_passant, true));
            }
            best_capture = best_en_passant;
        }
        if best_capture >= table_value {
            return Ok((best_capture, best_capture > 0));
        }

        // The table says stalemate (0) but an en passant capture exists: the
        // capture is then the only legal move and the position is not stalemate.
        if best_en_passant > -3 && table_value == 0 {
            let (moves, count) = board.legal_moves();
            let has_other_move = moves[..count].iter().any(|&mv| !is_en_passant(mv));
            if !has_other_move && !is_check(board) {
                return Ok((best_en_passant, true));
            }
        }
        Ok((table_value, false))
    }

    fn search_dtz(&self, board: &mut Board) -> Result<i32> {
        let (wdl, zeroing_best) = self.search_wdl(board)?;
        if wdl == 0 {
            return Ok(0);
        }
        let base = WDL_TO_DTZ[(wdl + 2) as usize];
        // A winning capture or an en passant capture zeroes the clock at once.
        if zeroing_best {
            return Ok(base);
        }

        // A winning pawn push also zeroes the clock at once.
        let (moves, count) = board.legal_moves();
        let moves = &moves[..count];
        if wdl > 0 {
            for &mv in moves {
                if !is_pawn_move(board, mv) || is_capture(mv) {
                    continue;
                }
                let mut after = board.clone();
                after.make_move(mv);
                let (value, _) = self.search_wdl(&mut after)?;
                if -value == wdl {
                    return Ok(base);
                }
            }
        }

        // The best move is not a capture or en passant, so the WDL value
        // matches the table and the DTZ table can be read directly.
        if let Lookup::Value(distance) = self.lookup(board, TableKind::Dtz, wdl)? {
            return Ok(base + if wdl > 0 { distance } else { -distance });
        }

        // The DTZ table has data for the other side to move only. Look one
        // move ahead and take the best result from the positions after it.
        let mut best = if wdl > 0 { i32::MAX } else { base };
        for &mv in moves {
            if is_capture(mv) || is_pawn_move(board, mv) {
                continue;
            }
            let mut after = board.clone();
            after.make_move(mv);
            let value = -self.search_dtz(&mut after)?;
            if value == 1 && is_checkmate(&mut after) {
                best = 1;
            } else if wdl > 0 {
                if value > 0 && value + 1 < best {
                    best = value + 1;
                }
            } else if value - 1 < best {
                best = value - 1;
            }
        }
        Ok(best)
    }
}

/// A legal move with its tablebase evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RankedMove {
    pub mv: Move,
    /// Result after the move, for the side that makes it.
    pub wdl: Wdl,
    /// Distance to zeroing counted from the position before the move, for the
    /// side that makes it. Positive means the mover wins. See [`Dtz`] for the values.
    pub dtz: Dtz,
}

fn is_capture(mv: EngineMove) -> bool {
    mv & CAPTURE == CAPTURE
}

fn is_en_passant(mv: EngineMove) -> bool {
    mv & MOVE_FLAG == EN_PASSANT_CAPTURE
}

fn is_pawn_move(board: &Board, mv: EngineMove) -> bool {
    board.pieces[(mv & MOVE_FROM) as usize] == PAWN as u8
}

fn is_check(board: &mut Board) -> bool {
    board.update_check_and_pinned() > 0
}

fn is_checkmate(board: &mut Board) -> bool {
    let (_, count) = board.legal_moves();
    count == 0 && is_check(board)
}

/// Rejects positions that no table covers. `Position` already guarantees
/// that the position is legal.
fn validate(board: &Board) -> Result<()> {
    if board.castling_rights.iter().any(|&right| right) {
        return Err(Error::CastlingRights);
    }
    Ok(())
}
