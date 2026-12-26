#!/usr/bin/env python3
"""The whole chat, end to end: channels, direct chats, threads, files, search.

Runs three stages side by side, each with a server, a database, and up to three
applications of its own, and leaves a picture of every step in `screens`.

    cargo build
    (cd ../client-desktop && cargo build --features inupm/driver)
    DATABASE_URL=postgres://... scripts/chat.py /some/empty/folder [stage]

The stages are `talk`, `files`, and `past`. Everything else is as in
`two_apps.py`, whose classes this uses.
"""

import os
import pathlib
import subprocess
import sys

from chat_files import files
from chat_past import past
from chat_stage import Stage
from chat_talk import talk
from two_apps import expect

STAGES = {"talk": talk, "files": files, "past": past}


def no_secrets(stage):
    """No log holds what people wrote, looked for, or are called."""
    columns = (("messages", "body"), ("files", "name"), ("members", "name"),
               ("conversations", "name"))
    said = {word for table, column in columns
            for word in stage.sql(f"SELECT DISTINCT {column} FROM {table}").splitlines()}
    said |= {person["token"] for person in stage.server.people.values()}
    said |= {"kapal makassar", "selamat datang", "kapal terbang"}
    logs = [*stage.folder.glob("*.log")]
    expect(len(logs) > len(stage.people), "the server and every application has a log")
    for log in logs:
        text = log.read_text(errors="replace")
        found = [word for word in said if len(word) > 3 and word in text]
        expect(not found, f"{log.name} holds {found[:3]}")


def run_all(folder):
    folder.mkdir(parents=True, exist_ok=True)
    if any(folder.iterdir()):
        sys.exit(f"{folder} is not empty")
    running = [subprocess.Popen([sys.executable, __file__, folder, name]) for name in STAGES]
    # Every one ends by itself, and drops its database then.
    if any([stage.wait() for stage in running]):
        sys.exit("not all of it holds")
    print("all of it holds")


def main():
    if len(sys.argv) not in (2, 3) or "DATABASE_URL" not in os.environ:
        sys.exit(__doc__)
    folder = pathlib.Path(sys.argv[1]).resolve()
    if len(sys.argv) == 2:
        run_all(folder)
        return
    shots = folder / "screens"
    shots.mkdir(parents=True, exist_ok=True)
    stage = Stage(sys.argv[2], folder, os.environ["DATABASE_URL"], shots)
    try:
        stage.server.start()
        STAGES[stage.name](stage)
        no_secrets(stage)
        print(f"{stage.name}: all of it holds")
    finally:
        stage.close()


if __name__ == "__main__":
    main()
