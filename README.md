# syzygy-tablebase

A Rust library that reads [Syzygy](https://syzygy-tables.info/) endgame tablebases (`.rtbw` and `.rtbz` files). It has no dependencies.

Given a chess position, it tells you:

- **WDL**: whether the side to move wins, draws or loses, including the cursed wins and blessed losses created by the 50-move rule.
- **DTZ**: the number of plies until the next capture or pawn move in the best line.
- **Ranked moves**: every legal move at the root, ordered by tablebase result.

A `Position` is created from a FEN string. The crate includes its own bitboard move generator, so it does not depend on a chess engine crate.

## Getting the tables

Download the files from <http://tablebase.sesse.net/syzygy/3-4-5/> into a directory, for example `tablebase/`. The 3-4-5 piece set is about 1 GB. Each table has a `.rtbw` file (WDL) and a `.rtbz` file (DTZ). `.rtbw` files are enough for `probe_wdl`. `probe_dtz` and `rank_moves` also need the `.rtbz` files.

## Usage

Add the crate to your `Cargo.toml`:

```toml
[dependencies]
syzygy-tablebase = { path = "../syzygy-tablebase" }
```

```rust
use syzygy_tablebase::{Position, Tablebase};

fn main() -> syzygy_tablebase::Result<()> {
    let mut tablebase = Tablebase::new();
    tablebase.add_directory("tablebase")?;

    // White: Ka1, Qd1. Black: Kc3. White to move.
    let mut position = Position::from_fen("8/8/8/8/8/2k5/8/K2Q4 w - - 0 1")?;

    println!("{:?}", tablebase.probe_wdl(&position)?); // Win
    println!("{:?}", tablebase.probe_dtz(&position)?); // Dtz(11)

    // The legal moves, best first.
    let best = tablebase.rank_moves(&position)?[0].mv;
    println!("best move: {best}");

    // Play it, probe the new position, and take the move back.
    position.make_move(best)?;
    println!("{:?}", tablebase.probe_wdl(&position)?); // Loss, for Black
    position.unmake_move();
    Ok(())
}
```

Notes:

- A `Position` is always created from a FEN string. The `Tablebase` only holds the table files.
- Table files are read the first time a position needs them. Call `tablebase.preload()?` to load them all at startup instead.
- `make_move` checks that the move is legal. `make_move_unchecked` skips the check and is about 7 times faster, so use it for moves from your own move generator. If such a move is not legal, later calls may panic or give wrong results.
- A `Position` remembers the moves made since `from_fen` so that `unmake_move` can take them back.
- Probing takes `&self`. To search with several threads, share one `Tablebase` (for example in an `Arc`) and give each thread its own `Position`.

## Result values

`Wdl` is from the point of view of the side to move:

| Value | Meaning |
| --- | --- |
| `Win` | Wins with best play. |
| `CursedWin` | Wins in theory, but the 50-move rule makes it a draw. |
| `Draw` | Draw. |
| `BlessedLoss` | Loses in theory, but the 50-move rule saves the game. |
| `Loss` | Loses with best play. |

`Dtz` follows the Syzygy convention:

- `0` is a draw.
- `1..=100` is a win in that many plies to the next capture or pawn move, assuming the halfmove clock is 0.
- `101` and above is a cursed win.
- Negative values mean the same for a loss.
- A value can be off by one ply. A win is safe if `dtz + halfmove_clock <= 99`.

## Errors

Probing and `make_move` return an `Error` when:

- the position has more pieces than the tables cover, or the table file is missing (`MissingTable`)
- the position has castling rights (`CastlingRights`)
- a move is not legal (`IllegalMove`, from `make_move` only)
- a table file is damaged or incomplete (`CorruptTable`)
- a FEN string cannot be parsed or describes a position that cannot occur, such as adjacent kings, the side not to move in check, or a pawn on the first or last rank (`InvalidFen`, or `FenError` from `Position::from_fen`)
- a file or directory cannot be read (`Io`)

## Limits

- The 3, 4 and 5 piece tables are tested. 6 and 7 piece files use the same format and should load, but are untested.
- DTM tables (`.rtbm`) are not supported.

## Tests

```sh
cargo test --release
cargo test --release -- --ignored   # deep perft runs, about 2 seconds
```

Expected values come from two independent sources:

- Published perft node counts for the standard test positions (`src/engine/mod.rs`).
- [python-chess](https://github.com/niklasf/python-chess), stored in `tests/fixtures/`:
  - `probes.txt`: WDL and DTZ of 2,076 positions.
  - `perft.txt`: node counts of 700 positions, including castling cases.
  - `perft_endgames.txt`: node counts of 1,300 sparse positions, 401 with an en passant capture.
  - `perft_divide.txt`: per-move node counts of 34 positions.

## License and credits

This crate is licensed under the MIT license, see `LICENSE`.

The indexing and decompression code is a port of Ronald de Man's Syzygy probing code, as distributed in [Fathom](https://github.com/jdart1/Fathom). Its MIT notice is in `THIRD_PARTY_LICENSES.md` and must be kept if you redistribute this crate.
