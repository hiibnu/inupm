"""What the stages of `calls.py` share: a LiveKit of their own, applications whose
media are made, and what arrives in them."""

import json
import os
import pathlib
import re
import secrets
import socket
import struct
import subprocess
import time

from chat_stage import until
from inbox_stage import Desk, Owner
from two_apps import Server, expect

DEPLOY = pathlib.Path(__file__).parent.parent / "deploy"

IMAGE = (
    "livekit/livekit-server:v1.14.1"
    "@sha256:d5156d09b1053fd51a11d4cb568031185813044ea6a93a19363705fa270b1b3c"
)
NAME = os.environ.get("INUPM_LIVEKIT_NAME", "inupm-calls")
# The made tone has 8000 at its loudest.
LOUD, SILENT = 5000, 500


def now():
    return int(time.time() * 1000)


def docker(*words):
    done = subprocess.run(["docker", *words], capture_output=True, text=True, timeout=60)
    if done.returncode != 0:
        raise RuntimeError(f"docker {words[0]}: {done.stderr.strip()[-300:]}")


def free_port(kind):
    with socket.socket(socket.AF_INET, kind) as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


class LiveKit:
    """In a container. Every server needs its own, because each deletes the rooms
    that it does not know."""

    def __init__(self, folder, server_port):
        self.name = f"{NAME}-{os.getpid()}"
        self.secret = secrets.token_hex(32)
        self.port, tcp = (free_port(socket.SOCK_STREAM) for _ in range(2))
        udp = free_port(socket.SOCK_DGRAM)
        self.address = f"http://127.0.0.1:{self.port}"
        config = json.dumps({
            "port": self.port,
            "rtc": {"tcp_port": tcp, "udp_port": udp, "node_ip": "127.0.0.1",
                    "use_external_ip": False},
            "room": {"auto_create": False},
            "keys": {"inupm": self.secret},
            "webhook": {"api_key": "inupm", "urls": [
                f"http://host.docker.internal:{server_port}/v1/media/events"]},
        })
        # A file, so that the secret is not in the list of processes.
        settings = folder / "livekit.env"
        settings.write_text(f"LIVEKIT_CONFIG={config}\n")
        self.entrance = f"http://127.0.0.1:{self.open_door(folder, server_port)}"
        try:
            docker("run", "--detach", "--name", self.name, "--env-file", str(settings),
                   "--publish", f"127.0.0.1:{self.port}:{self.port}",
                   "--publish", f"127.0.0.1:{tcp}:{tcp}",
                   "--publish", f"127.0.0.1:{udp}:{udp}/udp", IMAGE)
        finally:
            settings.unlink()
        self.wait()

    def open_door(self, folder, server_port):
        """The Caddy of a VPS, which asks the server before anyone connects."""
        port = free_port(socket.SOCK_STREAM)
        rules = (DEPLOY / "Caddyfile").read_text()
        for name, there in (("server:8787", server_port), ("livekit:7880", self.port)):
            expect(name in rules, f"the Caddyfile does not know {name}")
            rules = rules.replace(name, f"host.docker.internal:{there}")
        (folder / "Caddyfile").write_text(rules)
        image, = re.findall(r"image: (caddy:\S+)", (DEPLOY / "compose.yml").read_text())
        docker("run", "--detach", "--name", f"{self.name}-door",
               "--env", f"INUPM_DOMAIN=http://127.0.0.1:{port}",
               "--volume", f"{folder / 'Caddyfile'}:/etc/caddy/Caddyfile:ro",
               "--publish", f"127.0.0.1:{port}:{port}", image)
        return port

    def wait(self):
        def answers():
            with socket.create_connection(("127.0.0.1", self.port), timeout=2) as line:
                line.sendall(b"GET / HTTP/1.0\r\n\r\n")
                return line.recv(12).endswith(b"200")

        def look():
            try:
                return answers()
            except OSError:
                return False
        until(look, "LiveKit")

    def kill(self):
        docker("kill", self.name)

    def start(self):
        docker("start", self.name)
        self.wait()

    def drop(self):
        docker("rm", "--force", "--volumes", self.name, f"{self.name}-door")


class CallServer(Server):
    livekit = None

    def env(self):
        env = super().env()
        if self.livekit:
            env |= {
                "INUPM_LIVEKIT_URL": self.livekit.address,
                "INUPM_LIVEKIT_PUBLIC_URL": self.livekit.entrance,
                "INUPM_LIVEKIT_KEY": "inupm",
                "INUPM_LIVEKIT_SECRET": self.livekit.secret,
            }
        return env


class Caller(Owner):
    """Someone who calls. The application writes to its log what arrives. It asks by
    itself what to share if `picks`, as on Windows and X11."""

    def __init__(self, *about, picks=False):
        super().__init__(*about)
        self.picks = picks

    def env(self):
        more = {"INUPM_MEDIA_PICKS": "1"} if self.picks else {}
        return {**super().env(), "INUPM_MEDIA": "made", "INUPM_FRAMES": "1", **more}

    @property
    def member(self):
        return self.server.people[self.name]["member"]

    # On the screen

    def call(self, key="call.start", **values):
        """Calls where they are, by the menu of the header."""
        self.press("id:chat-call")
        clicked = now()
        self.item(key, **values)
        return clicked

    def tile(self, other):
        """What the tile of someone says, or nothing."""
        found = self.tell(f"find id:caller-{other.member}")["elements"]
        return (found[0]["label"] or "") if found else ""

    def tile_says(self, other, key, is_so=True, most=10):
        until(lambda: self.tile(other) and (self.words[key] in self.tile(other)) == is_so,
              f"{key} of {other.name} to be {is_so} at {self.name}", most)

    def sees(self, *others, most=15):
        """Exactly these are in the call, and nobody is still connecting."""
        def look():
            tiles = [it["label"] or "" for it in self.tell("find role:group")["elements"]
                     if it["path"][-1].startswith("caller-")]
            return len(tiles) == len(others) and all(map(self.tile, others)) and \
                not any(self.words["call.is_connecting"] in it for it in tiles)
        until(look, f"{[it.name for it in others]} in the call of {self.name}", most)

    def says_word(self, key, most=10):
        """In a notice."""
        def look():
            return any(it["label"] == self.words[key]
                       for it in self.tell("find id:notice")["elements"])
        until(look, f"{self.words[key]!r} at {self.name}", most)

    def reads(self, id, key):
        """The line of a call in the conversation, by how its sentence begins and
        goes on between its values."""
        def look():
            found = self.tell(f"find id:event-{id}")["elements"]
            said = (found[0]["label"] or "") if found else ""
            return all(part in said for part in re.split(r"%{\w+}", self.words[key]))
        until(look, f"{self.words[key]!r} in the chat of {self.name}")

    # What arrives

    def arrived(self, kind, other, since):
        """What the media counted of someone: the time and the values."""
        said = re.compile(rf"^made (\d+) {kind} {other.member} (.*)$", re.M)
        text = (self.data.parent.parent / f"{self.name}.log").read_text(errors="replace")
        return [(int(at), rest.split()) for at, rest in said.findall(text) if int(at) >= since]

    def hears_from(self, other, since, most=15):
        """Waits for the first sound of someone, and says when it came."""
        def look():
            loud = [at for at, (loud,) in self.arrived("sound", other, since) if int(loud) > LOUD]
            return loud and loud[0]
        return until(look, f"{self.name} to hear {other.name}", most)

    def hears_nothing_from(self, other, most=8):
        """Two whole seconds without a sound."""
        def look():
            loud = [at for at, (loud,) in self.arrived("sound", other, now() - 2500)
                    if int(loud) > SILENT]
            return not loud
        until(look, f"{self.name} to hear nothing of {other.name}", most)

    def pictures_of(self, other, kind="Camera", least=10, size=None, most=20):
        """Waits for a second in which enough of them came."""
        def look():
            for _, (count, its) in reversed(self.arrived(kind, other, now() - 3000)):
                if int(count) >= least and size in (None, its):
                    return int(count), its
            return None
        return until(look, f"pictures of {other.name} at {self.name}", most)

    def no_pictures_of(self, other, kind="Camera", most=8):
        until(lambda: not self.arrived(kind, other, now() - 2500),
              f"no {kind} of {other.name} at {self.name}", most)

    def moves(self, element):
        """The bar of the made pattern is really on the screen, and wanders."""
        def places():
            path = self.stage.folder / f"look-{self.name}.png"
            self.do(f"screenshot {path}")
            return bar(path, self.one(element)["bounds"])
        seen = set()

        def look():
            self.rest(300)
            seen.add(places())
            return len(seen - {None}) >= 3
        until(look, f"{element} to move at {self.name}: {seen}")

    # What it costs

    def frames(self, seconds, forced=0):
        """The frames that were painted in the next seconds, and their cost in
        microseconds: the mean and the longest. A window that lies behind others
        paints none, so for the cost some are `forced`."""
        log = self.data.parent.parent / f"{self.name}.log"
        before = log.stat().st_size
        for _ in range(forced):
            self.do("frame 1")
        time.sleep(seconds)
        with log.open("rb") as file:
            file.seek(before)
            text = file.read().decode(errors="replace")
        lines = [tuple(map(int, it)) for it in
                 re.findall(r"^frames (\d+) mean (\d+) us longest (\d+) us$", text, re.M)]
        count = sum(it[0] for it in lines)
        mean = sum(it[0] * it[1] for it in lines) // max(count, 1)
        return count, mean, max((it[2] for it in lines), default=0)

    def cost(self, seconds):
        """Processor in percent over some seconds, and memory in MB."""
        def spent():
            words = subprocess.run(["ps", "-o", "time=,rss=", "-p", str(self.child.pid)],
                                   capture_output=True, text=True, check=True).stdout.split()
            took = 0.
            for part in words[0].split(":"):
                took = took * 60 + float(part)
            return took, int(words[1]) // 1024
        before, _ = spent()
        time.sleep(seconds)
        after, memory = spent()
        return round((after - before) * 100 / seconds, 1), memory


def bar(path, bounds):
    """Where the bright bar of the pattern stands in a part of a picture."""
    raw = path.with_suffix(".bmp")
    subprocess.run(["sips", "-s", "format", "bmp", str(path), "--out", str(raw)],
                   check=True, capture_output=True)
    data = raw.read_bytes()
    offset, = struct.unpack_from("<I", data, 10)
    width, height, _, bits = struct.unpack_from("<iiHH", data, 18)
    scale, step = width / 1440, bits // 8
    row = int((bounds["y"] + bounds["height"] / 2) * scale)
    # Without a minus the rows stand from the bottom to the top.
    row = row if height < 0 else height - 1 - row
    begin = offset + row * ((width * step + 3) // 4 * 4)
    # Not the edges, where the ground of a shared screen is as bright.
    left, right = (int((bounds["x"] + bounds["width"] * part) * scale) for part in (0.2, 0.8))
    light = [sum(data[at:at + 3]) for at in
             range(begin + left * step, begin + right * step, step)]
    bright = [at for at, it in enumerate(light) if it > min(light) + 150]
    return bright[0] // 8 if 10 < len(bright) < len(light) / 3 else None


class Phone(Desk):
    person_kind = Caller
    server_kind = CallServer

    def __init__(self, *about):
        super().__init__(*about)
        self.server.livekit = LiveKit(self.folder, self.server.port)

    def close(self):
        try:
            super().close()
        finally:
            self.server.livekit.drop()

    def last_call(self):
        """Of the server: its ID and how it is."""
        return self.sql("SELECT id || ' ' || state FROM calls ORDER BY id DESC LIMIT 1").split()

    def ends(self, state, most=10):
        """Waits until the last call is over like that, and says its line."""
        until(lambda: self.last_call()[1] == state, f"the call to be {state}", most)
        return int(self.last_call()[0])

    def seats(self):
        """The members who are in a call."""
        rows = self.sql("SELECT member_id FROM call_people WHERE left_at IS NULL ORDER BY 1")
        return [int(it) for it in rows.splitlines()]

    def until_seated(self, *people, most=15):
        wanted = sorted(it.member for it in people)
        until(lambda: self.seats() == wanted, f"{[it.name for it in people]} in the call", most)

    def nothing_secret(self):
        """No token, no key, and no name of a room is in a log or a folder."""
        secret = re.compile(rb"eyJ[\w-]{10}|inupm-[0-9a-f]{32}|"
                            + self.server.livekit.secret.encode())
        places = [*self.folder.glob("*.log"),
                  *(it for person in self.people for it in person.data.rglob("*"))]
        for place in places:
            if place.is_file():
                expect(not secret.search(place.read_bytes()), f"{place.name} holds a secret")


def measured(stage, words):
    print(f"{stage.name}: measured: {words}", flush=True)
