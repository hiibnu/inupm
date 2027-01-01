#!/usr/bin/env python3
"""Runs the tests of this crate that need a LiveKit, against one in a container.

    scripts/livekit.py                 all of them, about ten minutes
    scripts/livekit.py some_test ...   only those with one of these in their name

Nothing real is opened or played: the tests use a made tone and pattern. They call
this script again for tokens, for removing someone, and for stopping the server.
"""

import base64
import hashlib
import hmac
import json
import os
import pathlib
import secrets
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request

IMAGE = (
    "livekit/livekit-server:v1.14.1"
    "@sha256:d5156d09b1053fd51a11d4cb568031185813044ea6a93a19363705fa270b1b3c"
)
NAME = os.environ.get("INUPM_LIVEKIT_NAME", "inupm-w13-media-lk")
KEY = "test"


def token(who, grant):
    def part(data):
        return base64.urlsafe_b64encode(data).rstrip(b"=").decode()

    now = int(time.time())
    claims = {"iss": KEY, "sub": who, "nbf": now - 10, "exp": now + 600, "video": grant}
    head = part(json.dumps({"alg": "HS256", "typ": "JWT"}).encode())
    text = head + "." + part(json.dumps(claims).encode())
    secret = os.environ["INUPM_LIVEKIT_SECRET"].encode()
    return text + "." + part(hmac.new(secret, text.encode(), hashlib.sha256).digest())


def join(room, who, can_publish=True):
    sources = ["microphone", "camera", "screen_share"]
    return token(who, {
        "roomJoin": True, "room": room, "canSubscribe": True, "canPublish": can_publish,
        "canPublishSources": sources, "canPublishData": True, "canUpdateOwnMetadata": True,
    })


def remove(room, who):
    port = os.environ["INUPM_LIVEKIT_PORT"]
    request = urllib.request.Request(
        f"http://127.0.0.1:{port}/twirp/livekit.RoomService/RemoveParticipant",
        json.dumps({"room": room, "identity": who}).encode(),
        {
            "Content-Type": "application/json",
            "Authorization": "Bearer " + token("", {"roomAdmin": True, "room": room}),
        },
    )
    urllib.request.urlopen(request, timeout=5).read()


def docker(*words):
    subprocess.run(["docker", *words], check=True, stdout=subprocess.DEVNULL)


def wait():
    port = os.environ["INUPM_LIVEKIT_PORT"]
    for _ in range(100):
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{port}/", timeout=1).read()
            return
        except OSError:
            time.sleep(0.1)
    sys.exit("LiveKit does not answer")


def free_port(kind):
    with socket.socket(socket.AF_INET, kind) as it:
        it.bind(("127.0.0.1", 0))
        return it.getsockname()[1]


def run(tests):
    http, tcp, udp = (free_port(it) for it in
                      (socket.SOCK_STREAM, socket.SOCK_STREAM, socket.SOCK_DGRAM))
    os.environ["INUPM_LIVEKIT_SECRET"] = secrets.token_hex(32)
    os.environ["INUPM_LIVEKIT_PORT"] = str(http)
    os.environ["INUPM_LIVEKIT_HELPER"] = str(pathlib.Path(__file__).resolve())
    config = json.dumps({
        "port": http,
        "rtc": {"tcp_port": tcp, "udp_port": udp, "node_ip": "127.0.0.1",
                "use_external_ip": False},
        "keys": {KEY: os.environ["INUPM_LIVEKIT_SECRET"]},
        "logging": {"level": "warn"},
    })
    with tempfile.TemporaryDirectory() as folder:
        # A file, so that the secret is not in the list of processes.
        settings = pathlib.Path(folder, "env")
        settings.write_text(f"LIVEKIT_CONFIG={config}\n")
        docker("run", "--detach", "--name", NAME, "--env-file", str(settings),
               "--publish", f"127.0.0.1:{http}:{http}", "--publish", f"127.0.0.1:{tcp}:{tcp}",
               "--publish", f"127.0.0.1:{udp}:{udp}/udp", IMAGE)
    try:
        wait()
        crate = pathlib.Path(__file__).resolve().parent.parent
        return subprocess.run(
            ["cargo", "test", "--locked", "--package", "inupm-media", "--",
             "--ignored", "--test-threads=1", "--nocapture", *tests], cwd=crate).returncode
    finally:
        docker("rm", "--force", "--volumes", NAME)


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["--token", room, who]:
            print(join(room, who), end="")
        case ["--listener", room, who]:
            print(join(room, who, can_publish=False), end="")
        case ["--remove", room, who]:
            remove(room, who)
        case ["--kill"]:
            docker("kill", NAME)
        case ["--start"]:
            docker("start", NAME)
            wait()
        case tests:
            sys.exit(run(tests))
