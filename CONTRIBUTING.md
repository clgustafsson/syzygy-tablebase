# Contributing

## Checks before a pull request

```sh
cargo fmt --check
cargo clippy --all-targets
cargo test --release
```

The crate supports Rust 1.85 and later, and has no dependencies. Please keep it that way.

## Running the tests

```sh
cargo test --release
cargo test --release -- --ignored   # deep perft runs, about 2 seconds
```

Debug builds work too and take a few seconds longer.

Some tests probe the real table files. They look for them in a `tablebase/` directory next to `Cargo.toml` (it is in `.gitignore`) and are skipped if it does not exist, so the other tests still run. To run them all, download the 3-4-5 piece files from <http://tablebase.sesse.net/syzygy/3-4-5/> into `tablebase/`.

| File | What it checks |
| --- | --- |
| `tests/tablebase.rs` | Probing, DTZ values, root move ranking, errors, damaged files, several threads. Needs the tables. |
| `tests/fixtures_oracle.rs` | WDL and DTZ of 2,076 positions against python-chess. Needs the tables. |
| `tests/movegen.rs` | Move generation, `make_move`, `unmake_move`, FEN parsing and perft counts. |
| `src/engine/mod.rs` (unit tests) | Rook and bishop attacks against ray walking, and the standard perft suite. |

## Where the expected values come from

Two sources that are independent of this code:

- Published perft node counts for the standard test positions, in `src/engine/mod.rs`.
- [python-chess](https://github.com/niklasf/python-chess), stored in `tests/fixtures/`:
  - `probes.txt`: WDL and DTZ of 2,076 positions.
  - `perft.txt`: node counts of 700 positions, including castling cases.
  - `perft_endgames.txt`: node counts of 1,300 sparse positions, 401 with an en passant capture.
  - `perft_divide.txt`: per-move node counts of 34 positions. When a total differs, this shows which move is wrong.

## Regenerating the fixtures

The scripts are in `tests/fixtures/generate/`. They need Python and python-chess:

```sh
python3 -m venv /tmp/venv && /tmp/venv/bin/pip install chess
/tmp/venv/bin/python tests/fixtures/generate/generate_perft.py
/tmp/venv/bin/python tests/fixtures/generate/generate_probes.py tablebase
```

The random seeds are fixed, so running them again gives the same files.

## The move generator

`src/engine/` is a bitboard move generator that is kept close to the author's chess engine so that it is easy to update. The changes are listed at the top of `src/engine/mod.rs`. Squares there are numbered with h1 as 0, unlike the rest of the crate where a1 is 0. Convert with `from_engine_square` and `flip_square_index`.

When you change anything in it, run the whole test suite including the ignored tests.
