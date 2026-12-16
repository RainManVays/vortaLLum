"""Start and close each installed version with the same temporary profile."""
from pathlib import Path
import sqlite3
import sys
import measure

measure.APP = sys.argv[1]
home = Path.home() / "qa"
db = home / "data/vortallum/history.sqlite"
first = not db.exists()
if first:
    # First launch on a blank home reaches the wizard. Use a completed test
    # state for the follow-up keyboard and database checks, with no inference.
    print("first launch", measure.launch(home, 3))
    assert db.is_file()
    run = measure.launch(home, 3, 2)
    with sqlite3.connect(db) as seed:
        seed.execute("UPDATE chats SET draft = 'QA — сохранённый черновик' WHERE rowid = 1")
else:
    run = measure.launch(home, 2)
with sqlite3.connect(f"file:{db}?mode=ro", uri=True) as conn:
    assert conn.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
    assert conn.execute("SELECT draft FROM chats WHERE rowid=1").fetchone()[0] == "QA — сохранённый черновик"
    ids = conn.execute("SELECT id FROM chats ORDER BY id").fetchall()
    assert len(ids) == 3, ids
    marker = home / 'ids'
    if first:
        marker.write_text(repr(ids))
    assert marker.read_text() == repr(ids)
print("chat ids preserved", len(ids), "exit", run["exit"], "remaining", run["remaining"])
