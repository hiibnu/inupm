#!/usr/bin/env python3
"""Projects and tasks, end to end: settings, boards, the panel, links, privacy.

Runs three stages side by side, each with a server, a database, and up to three
applications of its own, and leaves a picture of every step in `screens`.

    cargo build
    (cd ../client-desktop && cargo build --features inupm/driver)
    DATABASE_URL=postgres://... scripts/tasks.py /some/empty/folder [stage]

The stages are `project`, `panel`, and `links`. Everything else is as in
`chat.py`, whose classes this uses.
"""

from chat import begin
from tasks_links import links
from tasks_panel import panel
from tasks_project import project
from tasks_stage import Work

if __name__ == "__main__":
    begin(__file__, __doc__, Work, {"project": project, "panel": panel, "links": links})
