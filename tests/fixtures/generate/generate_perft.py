"""Generate perft fixtures with python-chess as an independent oracle.

Usage: python generate_perft.py   (needs `pip install chess`)
Writes perft.txt, perft_endgames.txt and perft_divide.txt next to the parent
directory of this script, that is into tests/fixtures/.
"""
import os
import random
import chess

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")

random.seed(2024)

def perft(board, depth):
    if depth == 0:
        return 1
    if depth == 1:
        return board.legal_moves.count()
    n = 0
    for move in list(board.legal_moves):
        board.push(move)
        n += perft(board, depth - 1)
        board.pop()
    return n

fens = [
    # Well known perft positions.
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
    "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
    "r2q1rk1/pP1p2pp/Q4n2/bbp1p3/Np6/1B3NBn/pPPP1PPP/R3K2R b KQ - 0 1",
    "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
    "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
    "3k4/3p4/8/K1P4r/8/8/8/8 b - - 0 1",
    "8/8/4k3/8/2p5/8/B2P2K1/8 w - - 0 1",
    "8/8/1k6/2b5/2pP4/8/5K2/8 b - d3 0 1",
    "5k2/8/8/8/8/8/8/4K2R w K - 0 1",
    "3k4/8/8/8/8/8/8/R3K3 w Q - 0 1",
    "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1",
    "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1",
    # Castling rights that the placement makes impossible.
    "4k3/8/8/8/8/8/8/4K3 w KQkq - 0 1",
    "r3k3/8/8/8/8/8/8/4K2R w KQkq - 0 1",
    "4k3/8/8/8/8/8/8/R3K1NR w KQ - 0 1",
    "r3k2r/8/8/8/8/8/8/1R2K2R w KQkq - 0 1",
]

# Positions reached by random play from several starting positions.
starts = [chess.STARTING_FEN, fens[1], fens[3], fens[5], fens[6]]
while len(fens) < 700:
    board = chess.Board(random.choice(starts))
    for _ in range(random.randint(1, 90)):
        moves = list(board.legal_moves)
        if not moves:
            break
        board.push(random.choice(moves))
    if board.is_game_over(claim_draw=False) and not list(board.legal_moves):
        continue
    fens.append(board.fen(en_passant="fen"))

lines = []
heavy = 0
for fen in fens:
    board = chess.Board(fen)
    n2 = perft(board, 2)
    lines.append(f"{fen}|2|{n2}")
    if n2 < 700 and heavy < 120:
        lines.append(f"{fen}|3|{perft(board, 3)}")
        heavy += 1
open(os.path.join(OUT, "perft.txt"), "w").write("\n".join(lines) + "\n")
print(len(fens), "positions,", len(lines), "checks")


# ---------------------------------------------------------------------------
# Sparse endgame positions: promotions, en passant and pins on near-empty boards.

SYMBOLS = {"Q": chess.QUEEN, "R": chess.ROOK, "B": chess.BISHOP, "N": chess.KNIGHT, "P": chess.PAWN}


def random_endgame(rng):
    board = chess.Board(None)
    pieces = [chess.Piece(chess.KING, chess.WHITE), chess.Piece(chess.KING, chess.BLACK)]
    for _ in range(rng.randint(1, 5)):
        pieces.append(chess.Piece(rng.choice([chess.PAWN, chess.PAWN, chess.KNIGHT, chess.BISHOP,
                                              chess.ROOK, chess.QUEEN]), rng.choice([chess.WHITE, chess.BLACK])))
    squares = rng.sample(range(64), len(pieces))
    for square, piece in zip(squares, pieces):
        board.set_piece_at(square, piece)
    board.turn = rng.choice([chess.WHITE, chess.BLACK])
    return board


def give_en_passant(board):
    """Try to create a legal en passant right by looking at pawns that could just have moved."""
    mover = chess.WHITE if board.turn == chess.BLACK else chess.BLACK
    rank, behind, start = (3, 2, 1) if mover == chess.WHITE else (4, 5, 6)
    for square in list(board.pieces(chess.PAWN, mover)):
        if chess.square_rank(square) == rank:
            file = chess.square_file(square)
            skipped, origin = chess.square(file, behind), chess.square(file, start)
            if board.piece_at(skipped) is None and board.piece_at(origin) is None:
                board.ep_square = skipped
                if board.is_valid() and board.has_legal_en_passant():
                    return True
                board.ep_square = None
    return False


rng = random.Random(99)
endgames = []
with_ep = 0
while len(endgames) < 900:
    board = random_endgame(rng)
    if not board.is_valid():
        continue
    # Keep some positions with an en passant right when one is possible.
    if rng.random() < 0.5 and give_en_passant(board):
        with_ep += 1
    endgames.append(board)

def en_passant_scenario(rng):
    """A board where a double pawn push has just happened and can be captured."""
    mover = rng.choice([chess.WHITE, chess.BLACK])
    rank, behind, start = (3, 2, 1) if mover == chess.WHITE else (4, 5, 6)
    file = rng.randrange(8)
    neighbours = [f for f in (file - 1, file + 1) if 0 <= f < 8]
    board = chess.Board(None)
    board.set_piece_at(chess.square(file, rank), chess.Piece(chess.PAWN, mover))
    capturer = chess.Piece(chess.PAWN, not mover)
    board.set_piece_at(chess.square(rng.choice(neighbours), rank), capturer)
    free = [sq for sq in range(64) if board.piece_at(sq) is None
            and sq not in (chess.square(file, behind), chess.square(file, start))]
    extras = [chess.Piece(chess.KING, chess.WHITE), chess.Piece(chess.KING, chess.BLACK)]
    for _ in range(rng.randint(0, 3)):
        extras.append(chess.Piece(rng.choice([chess.PAWN, chess.KNIGHT, chess.BISHOP, chess.ROOK, chess.QUEEN]),
                                  rng.choice([chess.WHITE, chess.BLACK])))
    for square, piece in zip(rng.sample(free, len(extras)), extras):
        board.set_piece_at(square, piece)
    board.turn = not mover
    board.ep_square = chess.square(file, behind)
    return board


ep_boards = []
while len(ep_boards) < 400:
    board = en_passant_scenario(rng)
    if board.is_valid() and board.has_legal_en_passant():
        ep_boards.append(board)
with_ep += len(ep_boards)
endgames += ep_boards

lines = []
for board in endgames:
    fen = board.fen(en_passant="fen")
    n2 = perft(board, 2)
    lines.append(f"{fen}|2|{n2}")
    if n2 < 1500:
        lines.append(f"{fen}|3|{perft(board, 3)}")
    if n2 < 150:
        lines.append(f"{fen}|4|{perft(board, 4)}")
open(os.path.join(OUT, "perft_endgames.txt"), "w").write("\n".join(lines) + "\n")
print(len(endgames), "endgame positions,", with_ep, "with en passant,", len(lines), "checks")

# ---------------------------------------------------------------------------
# Per-move counts ("divide") narrow down which move is wrong when a count differs.

divide_positions = fens[:14] + endgames[:20]
lines = []
for board_or_fen in divide_positions:
    board = chess.Board(board_or_fen) if isinstance(board_or_fen, str) else board_or_fen
    fen = board.fen(en_passant="fen")
    depth = 3 if perft(board, 2) < 3000 else 2
    counts = []
    for move in sorted(board.legal_moves, key=lambda m: m.uci()):
        board.push(move)
        counts.append(f"{move.uci()}:{perft(board, depth - 1)}")
        board.pop()
    lines.append(f"{fen}|{depth}|{','.join(counts)}")
open(os.path.join(OUT, "perft_divide.txt"), "w").write("\n".join(lines) + "\n")
print(len(lines), "divide positions")
