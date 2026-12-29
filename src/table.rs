//! Parsing and reading a single Syzygy table file (`.rtbw` or `.rtbz`).
//!
//! A table file holds a header, then for each sub-table a Huffman-style
//! "pairs" compressed array of values. The sub-tables are indexed by
//! [`crate::encoding`]. This module follows the layout used by the
//! MIT-licensed reference implementation by Ronald de Man (as found in
//! Fathom): `init_table`, `setup_pairs` and `decompress_pairs`.
//!
//! The whole file is read into memory. All offsets are checked, so a damaged
//! file produces [`Error::CorruptTable`] instead of a panic.

use crate::encoding::{EncInfo, Encoding, Layout, encode, init_enc_info, leading_pawn};
use crate::engine::board::Position as Board;
use crate::engine::{ENGINE_PIECE_INDEX, flip_square_index};
use crate::error::{Error, Result};
use crate::material::{MAX_PIECES, Material};
use crate::types::PieceType;

const WDL_MAGIC: [u8; 4] = [0x71, 0xE8, 0x23, 0x5D];
const DTZ_MAGIC: [u8; 4] = [0xD7, 0x66, 0x0C, 0xA5];

/// Maps a WDL value (-2..=2, shifted by 2) to the index of its DTZ value map.
const WDL_TO_MAP: [usize; 5] = [1, 3, 0, 2, 0];

/// Maps a WDL value (-2..=2, shifted by 2) to the DTZ flag bit meaning that
/// the stored value is already in plies instead of in units of two plies.
const PLY_FLAGS: [u8; 5] = [8, 0, 0, 0, 4];

/// DTZ flag: the table only holds data for one side to move (bit 0 says which).
const FLAG_SIDE: u8 = 1;
/// DTZ flag: stored values are indexes into a value map.
const FLAG_MAPPED: u8 = 2;
/// DTZ flag: the value map holds 16-bit entries instead of 8-bit entries.
const FLAG_WIDE_MAP: u8 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TableKind {
    Wdl,
    Dtz,
}

/// The result of reading a table.
pub(crate) enum Lookup {
    /// The stored value. For WDL tables: -2..=2. For DTZ tables: the
    /// distance in plies, before the caller adds its WDL-dependent offset.
    Value(i32),
    /// A DTZ table only stores one side to move; the position has the other.
    WrongSide,
}

fn corrupt<T>(reason: &'static str) -> Result<T> {
    Err(Error::CorruptTable(reason))
}

fn read_u8(data: &[u8], at: usize) -> Result<u8> {
    match data.get(at) {
        Some(&byte) => Ok(byte),
        None => corrupt("unexpected end of file"),
    }
}

fn read_le16(data: &[u8], at: usize) -> Result<u16> {
    match data.get(at..at + 2) {
        Some(bytes) => Ok(u16::from_le_bytes([bytes[0], bytes[1]])),
        None => corrupt("unexpected end of file"),
    }
}

fn read_le32(data: &[u8], at: usize) -> Result<u32> {
    match data.get(at..at + 4) {
        Some(bytes) => Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
        None => corrupt("unexpected end of file"),
    }
}

/// Reads `N` bytes, treating bytes past the end of the file as zero. The
/// bit stream decoder may read a few bytes beyond the last block.
fn read_padded<const N: usize>(data: &[u8], at: usize) -> [u8; N] {
    let mut bytes = [0u8; N];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = data.get(at + i).copied().unwrap_or(0);
    }
    bytes
}

/// Compression parameters of one sub-table.
#[derive(Clone, Debug, Default)]
struct PairsData {
    /// Byte offsets into the file.
    index_table: usize,
    size_table: usize,
    blocks: usize,
    /// Start of the little-endian `u16` array giving, per code length, the
    /// index of the first symbol of that length.
    offsets: usize,
    symbol_patterns: usize,
    /// Expanded length (minus one) of each symbol.
    symbol_lengths: Vec<u8>,
    block_size: u8,
    index_bits: u8,
    min_length: usize,
    /// Value of every position when the sub-table is constant (`index_bits == 0`).
    constant_value: [u8; 2],
    /// Left-aligned smallest code of each length.
    base: Vec<u64>,
}

/// Indexing and compression parameters of one sub-table.
#[derive(Clone, Debug, Default)]
struct SubTable {
    encoding: EncInfo,
    pairs: Option<PairsData>,
}

/// One parsed table file.
#[derive(Debug)]
pub(crate) struct Table {
    data: Vec<u8>,
    kind: TableKind,
    /// The material in the orientation the file name uses (white side first).
    pub material: Material,
    /// True if both sides have identical material, so only one side to move is stored.
    pub symmetric: bool,
    layout: Layout,
    /// WDL tables with pawns: `[side * 4 + file class]`. Otherwise `[side]`.
    sub_tables: Vec<SubTable>,
    /// DTZ only: flags of each file class.
    dtz_flags: [u8; 4],
    /// DTZ only: byte offset of the first entry of each of the 4 value maps, per file class.
    dtz_maps: [[usize; 4]; 4],
}

impl Table {
    pub fn parse(data: Vec<u8>, kind: TableKind, material: Material) -> Result<Table> {
        let magic = match kind {
            TableKind::Wdl => WDL_MAGIC,
            TableKind::Dtz => DTZ_MAGIC,
        };
        if data.len() < 5 || data[..4] != magic {
            return corrupt("wrong magic number");
        }
        // Valid files are a multiple of 64 bytes plus a 16 byte footer.
        if data.len() % 64 != 16 {
            return corrupt("file size is wrong, the file may be incomplete");
        }

        let layout = Layout::new(&material);
        let symmetric = material == material.flipped();
        let has_pawns = layout.has_pawns;
        // A WDL table stores both sides to move, unless the material is symmetric.
        let split = kind == TableKind::Wdl && data[4] & 1 != 0;
        // Number of sub-tables per side: one per leading pawn file class.
        let count = if has_pawns { 4 } else { 1 };

        // Header: per sub-table, a few bytes describing the piece order.
        let mut cursor = 5;
        let mut sub_tables = vec![SubTable::default(); if split { 2 * count } else { count }];
        let mut positions = vec![[0usize; 2]; count];
        let header_len = layout.num_pieces + 1 + usize::from(has_pawns && layout.pawns[1] > 0);
        for t in 0..count {
            let header = data
                .get(cursor..)
                .ok_or(Error::CorruptTable("unexpected end of file"))?;
            let (info, size) = init_enc_info(header, &layout, 0, t)?;
            sub_tables[t].encoding = info;
            positions[t][0] = size;
            if split {
                let (info, size) = init_enc_info(header, &layout, 4, t)?;
                sub_tables[count + t].encoding = info;
                positions[t][1] = size;
            }
            cursor += header_len;
        }
        cursor += cursor & 1;

        // Compression parameters of every sub-table.
        let mut dtz_flags = [0u8; 4];
        let mut sizes = vec![[[0usize; 3]; 2]; count];
        for t in 0..count {
            let (pairs, flags, section_sizes) =
                setup_pairs(&data, &mut cursor, positions[t][0], kind)?;
            sub_tables[t].pairs = Some(pairs);
            sizes[t][0] = section_sizes;
            if kind == TableKind::Dtz {
                dtz_flags[t] = flags;
            }
            if split {
                let (pairs, _, section_sizes) =
                    setup_pairs(&data, &mut cursor, positions[t][1], kind)?;
                sub_tables[count + t].pairs = Some(pairs);
                sizes[t][1] = section_sizes;
            }
        }

        // DTZ value maps.
        let mut dtz_maps = [[0usize; 4]; 4];
        if kind == TableKind::Dtz {
            for t in 0..count {
                let flags = dtz_flags[t];
                if flags & FLAG_MAPPED == 0 {
                    continue;
                }
                if flags & FLAG_WIDE_MAP == 0 {
                    for map in dtz_maps[t].iter_mut() {
                        *map = cursor + 1;
                        cursor += 1 + read_u8(&data, cursor)? as usize;
                    }
                } else {
                    cursor += cursor & 1;
                    for map in dtz_maps[t].iter_mut() {
                        *map = cursor + 2;
                        cursor += 2 + 2 * read_le16(&data, cursor)? as usize;
                    }
                }
            }
            cursor += cursor & 1;
        }

        // The three per-sub-table sections follow in turn: index tables,
        // size tables, then the compressed blocks (64-byte aligned).
        let sides = if split { 2 } else { 1 };
        for t in 0..count {
            for side in 0..sides {
                let pairs = pairs_mut(&mut sub_tables[side * count + t])?;
                pairs.index_table = cursor;
                cursor += sizes[t][side][0];
            }
        }
        for t in 0..count {
            for side in 0..sides {
                let pairs = pairs_mut(&mut sub_tables[side * count + t])?;
                pairs.size_table = cursor;
                cursor += sizes[t][side][1];
            }
        }
        for t in 0..count {
            for side in 0..sides {
                cursor = (cursor + 0x3f) & !0x3f;
                let pairs = pairs_mut(&mut sub_tables[side * count + t])?;
                pairs.blocks = cursor;
                cursor += sizes[t][side][2];
            }
        }

        // The layout must fit in the file. Valid files have a 16 byte footer after it.
        if cursor > data.len() {
            return corrupt("file is shorter than its header says, the file may be incomplete");
        }

        Ok(Table {
            data,
            kind,
            material,
            symmetric,
            layout,
            sub_tables,
            dtz_flags,
            dtz_maps,
        })
    }

    /// Looks up a position.
    ///
    /// `flip` says the position has the colors reversed relative to the
    /// file's material. `black_side` selects the stored side to move (it is
    /// the side to move in the file's orientation). `wdl` is the already
    /// known WDL value of the position and is only used by DTZ tables.
    pub fn probe(&self, board: &Board, flip: bool, black_side: bool, wdl: i32) -> Result<Lookup> {
        let n = self.layout.num_pieces;
        let mut squares = [0usize; MAX_PIECES];
        let mut file_class = 0;
        let mut flags = 0;

        let sub_table;

        let index = if !self.layout.has_pawns {
            if self.kind == TableKind::Dtz {
                flags = self.dtz_flags[0];
                if (flags & FLAG_SIDE != 0) != black_side && !self.symmetric {
                    return Ok(Lookup::WrongSide);
                }
            }
            let which = if self.kind == TableKind::Wdl {
                usize::from(black_side)
            } else {
                0
            };
            sub_table = self
                .sub_tables
                .get(which)
                .ok_or(Error::CorruptTable("missing sub-table"))?;
            let mut filled = 0;
            while filled < n {
                filled = fill_squares(
                    board,
                    &sub_table.encoding.pieces,
                    flip,
                    0,
                    &mut squares,
                    filled,
                    n,
                )?;
            }
            encode(
                &mut squares,
                &sub_table.encoding,
                &self.layout,
                Encoding::Piece,
            )
        } else {
            // Black pawns are seen from the other side of the board when the
            // colors are flipped, so their ranks are mirrored too.
            let mirror = if flip { 0x38 } else { 0 };
            let first = &self.sub_tables[0].encoding;
            let mut filled = fill_squares(board, &first.pieces, flip, mirror, &mut squares, 0, n)?;
            file_class = leading_pawn(&mut squares, &self.layout);
            if self.kind == TableKind::Dtz {
                flags = self.dtz_flags[file_class];
                if (flags & FLAG_SIDE != 0) != black_side && !self.symmetric {
                    return Ok(Lookup::WrongSide);
                }
            }
            let which = match self.kind {
                TableKind::Wdl => file_class + 4 * usize::from(black_side),
                TableKind::Dtz => file_class,
            };
            sub_table = self
                .sub_tables
                .get(which)
                .ok_or(Error::CorruptTable("missing sub-table"))?;
            while filled < n {
                filled = fill_squares(
                    board,
                    &sub_table.encoding.pieces,
                    flip,
                    mirror,
                    &mut squares,
                    filled,
                    n,
                )?;
            }
            encode(
                &mut squares,
                &sub_table.encoding,
                &self.layout,
                Encoding::PawnFile,
            )
        };

        let pairs = sub_table
            .pairs
            .as_ref()
            .ok_or(Error::CorruptTable("missing sub-table"))?;
        let entry = self.decompress(pairs, index)?;

        if self.kind == TableKind::Wdl {
            return Ok(Lookup::Value(entry[0] as i32 - 2));
        }

        let mut value = entry[0] as usize + ((entry[1] as usize & 0x0f) << 8);
        let wdl_slot = (wdl + 2) as usize;
        if flags & FLAG_MAPPED != 0 {
            let map = self.dtz_maps[file_class][WDL_TO_MAP[wdl_slot]];
            value = if flags & FLAG_WIDE_MAP == 0 {
                read_u8(&self.data, map + value)? as usize
            } else {
                read_le16(&self.data, map + 2 * value)? as usize
            };
        }
        let mut distance = value as i32;
        // Values are stored in units of two plies unless the flag says plies.
        if flags & PLY_FLAGS[wdl_slot] == 0 || wdl & 1 != 0 {
            distance *= 2;
        }
        Ok(Lookup::Value(distance))
    }

    /// Reads the two bytes stored for position number `index` of a sub-table.
    fn decompress(&self, pairs: &PairsData, index: usize) -> Result<[u8; 2]> {
        if pairs.index_bits == 0 {
            return Ok(pairs.constant_value);
        }
        let data = &self.data[..];
        let index_bits = pairs.index_bits as u32;

        // The index table has an entry for every 2^index_bits positions
        // giving the block that holds it and an offset within that block.
        let main_index = index >> index_bits;
        let mut local = (index & ((1usize << index_bits) - 1)) as i64 - (1i64 << (index_bits - 1));
        let entry = pairs.index_table + 6 * main_index;
        let mut block = read_le32(data, entry)? as usize;
        local += read_le16(data, entry + 4)? as i64;

        let block_len =
            |block: usize| read_le16(data, pairs.size_table + 2 * block).map(|n| n as i64 + 1);
        if local < 0 {
            while local < 0 {
                block = block
                    .checked_sub(1)
                    .ok_or(Error::CorruptTable("block index out of range"))?;
                local += block_len(block)?;
            }
        } else {
            while local >= block_len(block)? {
                local -= block_len(block)?;
                block += 1;
            }
        }

        // Decode symbols from the block's bit stream until the one that
        // contains the wanted position.
        let mut cursor = pairs.blocks + (block << pairs.block_size);
        let mut code = u64::from_be_bytes(read_padded::<8>(data, cursor));
        cursor += 8;
        let mut empty_bits = 0;
        let min_length = pairs.min_length;
        let symbol = loop {
            let mut length = min_length;
            while code
                < *pairs
                    .base
                    .get(length - min_length)
                    .ok_or(Error::CorruptTable("bad code length"))?
            {
                length += 1;
            }
            let slot = length - min_length;
            let first_symbol = read_le16(data, pairs.offsets + 2 * slot)? as usize;
            let symbol = first_symbol + ((code - pairs.base[slot]) >> (64 - length)) as usize;
            let expanded = *pairs
                .symbol_lengths
                .get(symbol)
                .ok_or(Error::CorruptTable("symbol out of range"))?
                as i64
                + 1;
            if local < expanded {
                break symbol;
            }
            local -= expanded;
            code <<= length;
            empty_bits += length;
            if empty_bits >= 32 {
                empty_bits -= 32;
                let word = u32::from_be_bytes(read_padded::<4>(data, cursor));
                cursor += 4;
                code |= (word as u64) << empty_bits;
            }
        };

        // A symbol expands into two symbols recursively; descend to the leaf
        // that contains the wanted position.
        let mut symbol = symbol;
        while pairs.symbol_lengths[symbol] != 0 {
            let pattern = pairs.symbol_patterns + 3 * symbol;
            let bytes = read_padded::<3>(data, pattern);
            let left = ((bytes[1] as usize & 0x0f) << 8) | bytes[0] as usize;
            let right = ((bytes[2] as usize) << 4) | (bytes[1] as usize >> 4);
            let left_len = pairs.symbol_lengths[left] as i64 + 1;
            if local < left_len {
                symbol = left;
            } else {
                local -= left_len;
                symbol = right;
            }
        }
        let leaf = read_padded::<3>(data, pairs.symbol_patterns + 3 * symbol);
        Ok([leaf[0], leaf[1]])
    }
}

fn pairs_mut(sub_table: &mut SubTable) -> Result<&mut PairsData> {
    sub_table
        .pairs
        .as_mut()
        .ok_or(Error::CorruptTable("missing sub-table"))
}

/// Reads the compression parameters at `*cursor` and advances the cursor past them.
/// Returns the parameters, the flag byte, and the sizes in bytes of the index
/// table, size table and block data that follow later in the file.
fn setup_pairs(
    data: &[u8],
    cursor: &mut usize,
    num_positions: usize,
    kind: TableKind,
) -> Result<(PairsData, u8, [usize; 3])> {
    let start = *cursor;
    let flags = read_u8(data, start)?;

    // A flag bit marks a sub-table in which every position has the same value.
    if flags & 0x80 != 0 {
        let value = if kind == TableKind::Wdl {
            read_u8(data, start + 1)?
        } else {
            0
        };
        *cursor = start + 2;
        let pairs = PairsData {
            constant_value: [value, 0],
            ..PairsData::default()
        };
        return Ok((pairs, flags, [0; 3]));
    }

    let block_size = read_u8(data, start + 1)?;
    let index_bits = read_u8(data, start + 2)?;
    let real_blocks = read_le32(data, start + 4)? as usize;
    let num_blocks = real_blocks + read_u8(data, start + 3)? as usize;
    let max_length = read_u8(data, start + 8)? as usize;
    let min_length = read_u8(data, start + 9)? as usize;
    if min_length == 0 || max_length < min_length || max_length > 63 {
        return corrupt("bad code lengths");
    }
    if index_bits > 32 || block_size > 32 {
        return corrupt("bad block parameters");
    }
    let lengths = max_length - min_length + 1;
    let offsets = start + 10;
    let num_symbols = read_le16(data, offsets + 2 * lengths)? as usize;
    let symbol_patterns = offsets + 2 * lengths + 2;
    if symbol_patterns + 3 * num_symbols > data.len() {
        return corrupt("unexpected end of file");
    }
    *cursor = symbol_patterns + 3 * num_symbols + (num_symbols & 1);

    let symbol_lengths = expanded_symbol_lengths(&data[symbol_patterns..], num_symbols)?;

    // `base[i]` is the smallest code of length `min_length + i`, aligned to
    // the top bits of a 64-bit word.
    let mut base = vec![0u64; lengths];
    for i in (0..lengths - 1).rev() {
        let this = read_le16(data, offsets + 2 * i)? as u64;
        let next = read_le16(data, offsets + 2 * (i + 1))? as u64;
        base[i] = base[i + 1].wrapping_add(this).wrapping_sub(next) / 2;
    }
    for (i, value) in base.iter_mut().enumerate() {
        *value <<= 64 - (min_length + i);
    }

    let num_indices = (num_positions + (1usize << index_bits) - 1) >> index_bits;
    let sizes = [6 * num_indices, 2 * num_blocks, real_blocks << block_size];

    let pairs = PairsData {
        index_table: 0,
        size_table: 0,
        blocks: 0,
        offsets,
        symbol_patterns,
        symbol_lengths,
        block_size,
        index_bits,
        min_length,
        constant_value: [0, 0],
        base,
    };
    Ok((pairs, flags, sizes))
}

/// Computes how many positions each symbol expands to (minus one).
///
/// Each 3-byte symbol pattern is either a leaf (right half is 0xfff) or a
/// pair of two other symbols.
fn expanded_symbol_lengths(patterns: &[u8], num_symbols: usize) -> Result<Vec<u8>> {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        Unvisited,
        InProgress,
        Done,
    }

    fn visit(
        patterns: &[u8],
        lengths: &mut [u8],
        states: &mut [State],
        symbol: usize,
    ) -> Result<()> {
        states[symbol] = State::InProgress;
        let bytes = &patterns[3 * symbol..3 * symbol + 3];
        let right = ((bytes[2] as usize) << 4) | (bytes[1] as usize >> 4);
        if right == 0x0fff {
            lengths[symbol] = 0;
        } else {
            let left = ((bytes[1] as usize & 0x0f) << 8) | bytes[0] as usize;
            for child in [left, right] {
                if child >= lengths.len() {
                    return corrupt("symbol out of range");
                }
                match states[child] {
                    State::Unvisited => visit(patterns, lengths, states, child)?,
                    State::InProgress => return corrupt("cyclic symbol table"),
                    State::Done => {}
                }
            }
            lengths[symbol] = lengths[left].wrapping_add(lengths[right]).wrapping_add(1);
        }
        states[symbol] = State::Done;
        Ok(())
    }

    let mut lengths = vec![0u8; num_symbols];
    let mut states = vec![State::Unvisited; num_symbols];
    for symbol in 0..num_symbols {
        if states[symbol] == State::Unvisited {
            visit(patterns, &mut lengths, &mut states, symbol)?;
        }
    }
    Ok(lengths)
}

/// Writes the squares of the pieces of type `pieces[start]` into
/// `squares[start..]` and returns the index after the last one written.
///
/// With `flip`, the piece's color is reversed. `mirror` is XORed into every
/// square. Squares are written in the table's numbering (a1 = 0).
fn fill_squares(
    board: &Board,
    pieces: &[u8; MAX_PIECES],
    flip: bool,
    mirror: usize,
    squares: &mut [usize; MAX_PIECES],
    start: usize,
    limit: usize,
) -> Result<usize> {
    let code = pieces[start];
    let is_white = (code >> 3 == 0) != flip;
    let piece_type = match code & 7 {
        1 => PieceType::Pawn,
        2 => PieceType::Knight,
        3 => PieceType::Bishop,
        4 => PieceType::Rook,
        5 => PieceType::Queen,
        6 => PieceType::King,
        _ => return corrupt("bad piece code"),
    };
    let slot = ENGINE_PIECE_INDEX[piece_type.index()];
    let mut bits = if is_white {
        board.w_piece_board[slot]
    } else {
        board.b_piece_board[slot]
    };

    let mut next = start;
    while bits != 0 {
        if next >= limit {
            return corrupt("position does not match the table's material");
        }
        squares[next] = flip_square_index(bits.trailing_zeros() as usize) ^ mirror;
        next += 1;
        bits &= bits - 1;
    }
    if next == start {
        return corrupt("position does not match the table's material");
    }
    Ok(next)
}
