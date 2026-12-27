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


def no_secrets(stage):
    """No log holds what people wrote, looked for, or are called."""
    columns = (("messages", "body"), ("files", "name"), ("members", "name"),
               ("conversations", "name"), ("projects", "name"), ("tasks", "title"),
               ("comments", "body"), ("task_steps", "text"), ("tags", "name"),
               ("templates", "name"), ("fields", "name"), ("teams", "name"),
               ("sections", "name"), ("keywords", "word"), ("saved_views", "name"),
               ("drafts", "body"), ("scheduled_messages", "body"))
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


def run_all(script, folder, names):
    folder.mkdir(parents=True, exist_ok=True)
    if any(folder.iterdir()):
        sys.exit(f"{folder} is not empty")
    running = [subprocess.Popen([sys.executable, script, folder, name]) for name in names]
    # Every one ends by itself, and drops its database then.
    if any([stage.wait() for stage in running]):
        sys.exit("not all of it holds")
    print("all of it holds")


def begin(script, words, kind, stages):
    """One stage, or all of them, as the arguments say."""
    if len(sys.argv) not in (2, 3) or "DATABASE_URL" not in os.environ:
        sys.exit(words)
    folder = pathlib.Path(sys.argv[1]).resolve()
    if len(sys.argv) == 2:
        run_all(script, folder, stages)
        return
    shots = folder / "screens"
    shots.mkdir(parents=True, exist_ok=True)
    stage = kind(sys.argv[2], folder, os.environ["DATABASE_URL"], shots)
    try:
        stage.server.start()
        stages[stage.name](stage)
        no_secrets(stage)
        print(f"{stage.name}: all of it holds")
    except RuntimeError:
        for person in stage.people:
            if person.child and person.child.poll() is None:
                person.shot(f"{stage.name}-failed")
        raise
    finally:
        stage.close()


if __name__ == "__main__":
    begin(__file__, __doc__, Stage, {"talk": talk, "files": files, "past": past})
