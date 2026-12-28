#!/usr/bin/env python3
"""Calls, end to end: ringing, sound, pictures, and everything that can break.

Runs four stages side by side, each with a server, a database, a LiveKit, and up
to three applications of its own, and leaves a picture of every step in `screens`.

    cargo build
    (cd ../client-desktop && cargo build --features inupm/driver)
    DATABASE_URL=postgres://... scripts/calls.py /some/empty/folder [stage]

The stages are `direct`, `channel`, `breaks`, and `meeting`. It needs macOS and Docker, and
takes about four minutes. Sound and pictures are made (`INUPM_MEDIA=made`): no
microphone, camera, or screen is opened, and nothing is played. Everything else is
as in `chat.py`, whose classes this uses.
"""

from calls_breaks import breaks
from calls_channel import channel
from calls_direct import direct
from calls_meeting import meeting
from calls_stage import Phone
from chat import begin

if __name__ == "__main__":
    begin(__file__, __doc__, Phone,
          {"direct": direct, "channel": channel, "breaks": breaks, "meeting": meeting})
