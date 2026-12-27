#!/usr/bin/env python3
"""The inbox and what waits for its time, end to end: news, notices, messages
that go out later, teams, and what a member has on every device.

Runs three stages side by side, each with a server, a database, and three
applications of its own, two of them of the same person, and leaves a picture of
every step in `screens`.

    cargo build
    (cd ../client-desktop && cargo build --features inupm/driver)
    DATABASE_URL=postgres://... scripts/inbox.py /some/empty/folder [stage]

The stages are `news`, `later`, and `own`. Everything else is as in `chat.py`,
whose classes this uses.
"""

from chat import begin
from inbox_later import later
from inbox_news import news
from inbox_own import own
from inbox_stage import Desk

if __name__ == "__main__":
    begin(__file__, __doc__, Desk, {"news": news, "later": later, "own": own})
