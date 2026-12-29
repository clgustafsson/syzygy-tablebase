"""Generate probe fixtures with python-chess as an independent oracle.

Usage: python generate_probes.py <directory with the .rtbw/.rtbz files>
(needs `pip install chess`). Writes probes.txt into tests/fixtures/.
"""
import os, random, sys
import chess, chess.syzygy

random.seed(12345)
TB = sys.argv[1] if len(sys.argv) > 1 else "tablebase"
names = sorted(f[:-5] for f in os.listdir(TB) if f.endswith(".rtbw"))
tb = chess.syzygy.open_tablebase(TB)

SYMBOLS = {"K": chess.KING, "Q": chess.QUEEN, "R": chess.ROOK, "B": chess.BISHOP,
           "N": chess.KNIGHT, "P": chess.PAWN}

def random_board(name):
    white, black = name.split("v")
    board = chess.Board(None)
    squares = random.sample(range(64), len(white) + len(black))
    pieces = [chess.Piece(SYMBOLS[c], chess.WHITE) for c in white] + \
             [chess.Piece(SYMBOLS[c], chess.BLACK) for c in black]
    for sq, pc in zip(squares, pieces):
        board.set_piece_at(sq, pc)
    board.turn = random.choice([chess.WHITE, chess.BLACK])
    board.castling_rights = 0
    return board

def add_en_passant(board):
    """Try to give the position a legal en passant right."""
    if board.turn == chess.BLACK:
        pawn_rank, behind, start = 3, 2, 1   # white pawn just moved e2-e4
        color = chess.WHITE
    else:
        pawn_rank, behind, start = 4, 5, 6
        color = chess.BLACK
    for sq in list(board.pieces(chess.PAWN, color)):
        if chess.square_rank(sq) == pawn_rank:
            file = chess.square_file(sq)
            skipped = chess.square(file, behind)
            origin = chess.square(file, start)
            if board.piece_at(skipped) is None and board.piece_at(origin) is None:
                board.ep_square = skipped
                if board.is_valid() and board.has_legal_en_passant():
                    return True
                board.ep_square = None
    return False

lines = []
per_table = 14
for name in names:
    count = 0
    attempts = 0
    while count < per_table and attempts < 5000:
        attempts += 1
        board = random_board(name)
        if not board.is_valid():
            continue
        lines.append((name, board))
        count += 1

# Extra positions with en passant rights from pawn tables.
pawn_names = [n for n in names if "P" in n]
ep_count = 0
attempts = 0
while ep_count < 150 and attempts < 200000:
    attempts += 1
    board = random_board(random.choice(pawn_names))
    if not board.is_valid():
        continue
    # Put pawns on the right rank to make an en passant capture possible.
    if add_en_passant(board):
        lines.append(("ep", board))
        ep_count += 1

out = []
for name, board in lines:
    wdl = tb.probe_wdl(board)
    dtz = tb.probe_dtz(board)
    out.append(f"{board.fen(en_passant='fen')}|{wdl}|{dtz}")
open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "probes.txt"), "w").write("\n".join(out) + "\n")
print(len(out), "positions;", ep_count, "with en passant")
