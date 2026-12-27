#!/usr/bin/env python3
"""A thousand open connections, and how long a message takes to all of them.

Makes some workspaces full of people, opens real WebSockets for them, writes
messages, and measures the time from sending one until each connection has it.
Then all connections break and come back in the same moment. It needs nothing
but Python.

    scripts/load.py http://127.0.0.1:8787 --sql "psql postgres://..."
    scripts/load.py http://127.0.0.1:41080 --containers it-server-1,it-database-1 \\
        --sql "docker exec -i it-database-1 psql -U inupm inupm"

ONLY FOR A DATABASE TO THROW AWAY: accounts and sessions are written into it by
the command in --sql, which takes statements from its input. The server is
measured with --pid or --containers, on the computer that this runs on. On macOS
the way into Docker resets some of a thousand connections that come at once, and
asyncio needs several tries after that: those never reached the server.
"""

import argparse
import asyncio
import base64
import collections
import json
import multiprocessing
import random
import re
import secrets
import ssl
import subprocess
import sys
import threading
import time
import urllib.parse
import uuid

PROTOCOL = 2
FIRST_MILLISECOND = 1_767_225_600_000
SMALL = 15  # people in every channel but the first
MARK = re.compile(rb"beban (\d+) ")
# A server that takes longer has failed, however well it does otherwise.
PATIENCE = 30


def sql(command, words):
    done = subprocess.run([*command.split(), "-v", "ON_ERROR_STOP=1", "-qAt"], input=words,
                          capture_output=True, text=True, timeout=120)
    if done.returncode != 0:
        raise RuntimeError(f"the database said: {done.stderr.strip()}")
    return done.stdout.strip().splitlines()


def content():
    """An ID for something new, as `IdMint` makes them."""
    passed = time.time_ns() // 1_000_000 - FIRST_MILLISECOND
    return passed << 14 | secrets.randbits(14)


class Line:
    """One connection, which takes requests or becomes a WebSocket."""

    def __init__(self, server, token):
        self.server, self.token = urllib.parse.urlsplit(server), token
        self.read = self.write = None

    async def open(self):
        secret = None
        if self.server.scheme == "https":
            # Only to measure, and a test has a certificate of its own.
            secret = ssl._create_unverified_context()
        port = self.server.port or (443 if secret else 80)
        self.read, self.write = await asyncio.open_connection(
            self.server.hostname, port, ssl=secret, limit=1 << 20)

    def close(self):
        if self.write:
            self.write.transport.abort()
            self.write = None

    async def send(self, method, path, body=None, more=""):
        if self.write is None or self.write.is_closing():
            await self.open()
        data = b"" if body is None else json.dumps(body).encode()
        self.write.write((
            f"{method} {path} HTTP/1.1\r\nhost: {self.server.netloc}\r\n"
            f"authorization: Bearer {self.token}\r\ninupm-protocol: {PROTOCOL}\r\n"
            f"content-type: application/json\r\ncontent-length: {len(data)}\r\n{more}\r\n"
        ).encode() + data)
        head = (await self.read.readuntil(b"\r\n\r\n")).decode().lower()
        size = re.search(r"\r\ncontent-length: (\d+)", head)
        status = int(head.split()[1])
        return status, await self.read.readexactly(int(size[1])) if size else b""

    async def ask(self, method, path, body=None):
        """Waits and asks again like the application."""
        while True:
            status, answer = await asyncio.wait_for(self.send(method, path, body), PATIENCE)
            if status == 200:
                return json.loads(answer)
            if status != 429:
                raise RuntimeError(f"{method} {path} was answered with {status}")
            await asyncio.sleep(json.loads(answer).get("wait", 1))

    async def join(self, workspace, epoch, cursor):
        key = base64.b64encode(secrets.token_bytes(16)).decode()
        more = ("connection: Upgrade\r\nupgrade: websocket\r\nsec-websocket-version: 13\r\n"
                f"sec-websocket-key: {key}\r\n")
        status, _ = await self.send("GET", f"/v1/workspaces/{workspace}/live", more=more)
        if status != 101:
            raise ConnectionError(f"a new connection was answered with {status}")
        self.say(0x1, json.dumps({"frame": "start", "protocol": PROTOCOL, "epoch": epoch,
                                  "cursor": cursor}).encode())
        hello = json.loads(await self.hear())
        if hello["frame"] != "hello" or hello["resume"] != "continue":
            raise ConnectionError(f"no hello, but {hello['frame']}")
        return hello["seq"]

    def say(self, kind, data):
        size = bytes([0x80 | len(data)]) if len(data) < 126 else \
            bytes([0xFE]) + len(data).to_bytes(2, "big")
        # A mask of zeros is a mask.
        self.write.write(bytes([0x80 | kind]) + size + bytes(4) + data)

    async def hear(self):
        """The next text."""
        while True:
            kind, size = await self.read.readexactly(2)
            if size >= 126:
                size = int.from_bytes(await self.read.readexactly(2 if size == 126 else 8), "big")
            data = await self.read.readexactly(size)
            if kind == 0x81:
                return data
            if kind == 0x89:
                self.say(0xA, data)
            elif kind == 0x88:
                raise ConnectionError("the server closed a connection")


# The people


def add_people(command, count, name):
    """Accounts with sessions, as (account, token)."""
    tokens = [secrets.token_hex(32) for _ in range(count)]
    values = ",".join(f"({nth},'{it}')" for nth, it in enumerate(tokens))
    rows = sql(command, f"""
        CREATE TEMP TABLE new AS
            SELECT nth, token, '{name}' || nth || '@load.test' AS email FROM (VALUES {values}) AS it (nth, token);
        INSERT INTO accounts (email, name) SELECT email, 'Orang ' || nth FROM new;
        INSERT INTO sessions (account_id, token_hash, expires_at)
            SELECT a.id, sha256(decode(token, 'hex')), now() + interval '1 day'
            FROM new JOIN accounts a USING (email);
        SELECT a.id FROM new JOIN accounts a USING (email) ORDER BY nth;
    """)
    return list(zip(map(int, rows), tokens))


async def make_company(server, command, nth, count):
    """A workspace with its people and channels: its number, for each person
    their token and the channels they are in, and which channels are private."""
    run = secrets.token_hex(4)
    people = add_people(command, count, f"{run}-")
    founder = Line(server, people[0][1])
    made = await founder.ask("POST", "/v1/workspaces", {
        "key": uuid.uuid4().hex, "name": f"Beban {nth}", "channel": "umum",
        "project": "Umum", "person": "Orang 0"})
    workspace = made["workspace"]
    whole = await founder.ask("GET", f"/v1/workspaces/{workspace}/snapshot")
    umum = next(it["id"] for scope in whole["scopes"] for it in scope["records"]
                if it["record"] == "conversation")
    accounts = ",".join(str(it[0]) for it in people[1:])
    rows = sql(command, f"""
        WITH added AS (
            INSERT INTO members (workspace_id, account_id, name, access)
            SELECT {workspace}, id, name, 'member' FROM accounts WHERE id IN ({accounts})
            RETURNING id, account_id
        ), placed AS (
            INSERT INTO conversation_members (workspace_id, conversation_id, member_id, place)
            SELECT {workspace}, {umum}, id, 1000 + row_number() OVER () FROM added
        )
        SELECT account_id || ' ' || id FROM added;
    """)
    members = dict(tuple(map(int, row.split())) for row in rows)
    places, private = {token: [umum] for _, token in people}, set()
    others = people[1:]
    # As many as one person may make at once, so that all have some.
    for number in range(min(19, max(1, 2 * count // SMALL))):
        some = [others[(number * SMALL + it) % len(others)] for it in range(SMALL)]
        some = list(dict.fromkeys(some))
        channel = content()
        batch = {"id": uuid.uuid4().hex, "commands": [{
            "command": "create_channel", "id": channel, "name": f"tim-{number}",
            "is_private": number % 2 == 0, "members": [members[it[0]] for it in some]}]}
        answer = await founder.ask("POST", f"/v1/workspaces/{workspace}/commands", batch)
        if answer["outcome"] != "accepted" and "accepted" not in json.dumps(answer):
            raise RuntimeError(f"no channel: {answer}")
        if number % 2 == 0:
            private.add(channel)
        for _, token in [people[0], *some]:
            places[token].append(channel)
    founder.close()
    return workspace, places, private


# One process of them


class Device:
    def __init__(self, server, workspace, token):
        self.line, self.workspace = Line(server, token), workspace
        self.epoch = self.cursor = None

    async def begin(self):
        whole = await self.line.ask("GET", f"/v1/workspaces/{self.workspace}/snapshot")
        self.epoch, self.cursor = whole["epoch"], whole["seq"]
        await self.back()

    async def back(self):
        """Like an application whose connection broke. Returns why
        that failed, each time."""
        failed = []
        while True:
            self.line.close()
            try:
                await asyncio.wait_for(
                    self.line.join(self.workspace, self.epoch, self.cursor), PATIENCE)
                return failed
            except (OSError, asyncio.IncompleteReadError, asyncio.TimeoutError) as error:
                failed.append(type(error).__name__)
            except RuntimeError as error:
                # On macOS asyncio never forgets the number of a socket that was reset
                # while it opened, and refuses the next one that gets it.
                used = re.match(r"File descriptor (\d+) is used by transport", str(error))
                if not used:
                    raise
                asyncio.get_running_loop()._transports.pop(int(used[1]), None)
                failed.append("ConnectionResetError")
            await asyncio.sleep(min(2 ** (len(failed) - 1), 30) * random.uniform(0.5, 1))

    async def listen(self, times, broken):
        try:
            while True:
                text = await self.line.hear()
                now = time.monotonic_ns()
                times.extend(now - int(it) for it in MARK.findall(text))
                if text.startswith(b'{"frame":"delivery"'):
                    self.cursor = json.loads(text)["to"]
        except (OSError, asyncio.IncompleteReadError) as error:
            broken.append(repr(error))


async def write(server, companies, rate, until, answers):
    """Everyone writes now and then, together `rate` times a second."""
    lines, running = {}, set()

    async def one(workspace, token, place):
        line = lines.setdefault((workspace, token), [])
        mine = line.pop() if line else Line(server, token)
        began = time.monotonic_ns()
        message = {"command": "send_message", "id": content(), "conversation": place,
                   "body": f"beban {began} " + "Stok gudang sudah dihitung. " * random.randint(1, 6)}
        await mine.ask("POST", f"/v1/workspaces/{workspace}/commands",
                       {"id": uuid.uuid4().hex, "commands": [message]})
        answers.append(time.monotonic_ns() - began)
        line.append(mine)

    counts = {}
    while time.monotonic() < until:
        await asyncio.sleep(random.expovariate(rate))
        workspace, places = random.choice(companies)
        token = random.choice(list(places))
        # Most of what is said is not for everyone.
        small = places[token][1:]
        place = random.choice(small) if small and random.random() < 0.8 else places[token][0]
        counts[place] = counts.get(place, 0) + 1
        task = asyncio.create_task(one(workspace, token, place))
        running.add(task)
        task.add_done_callback(running.discard)
    await asyncio.gather(*running)
    for line in lines.values():
        for it in line:
            it.close()
    return counts


def worker(server, companies, seats, rate, seconds, steps, results):
    async def run():
        devices = [Device(server, *it) for it in seats]
        gate = asyncio.Semaphore(10)

        async def begin(device):
            async with gate:
                await device.begin()

        await asyncio.gather(*map(begin, devices))
        times, broken, answers = [], [], []
        ears = [asyncio.create_task(it.listen(times, broken)) for it in devices]
        await asyncio.to_thread(steps.wait)
        counts = await write(server, companies, rate, time.monotonic() + seconds, answers)
        # Until nothing more comes.
        seen = -1
        while seen != len(times):
            seen = len(times)
            await asyncio.sleep(2)
        for it in ears:
            it.cancel()
        await asyncio.gather(*ears, return_exceptions=True)
        await asyncio.to_thread(steps.wait)
        for it in devices:
            it.line.close()
        await asyncio.to_thread(steps.wait)
        began = time.monotonic()

        async def back(device):
            failed = await device.back()
            return time.monotonic() - began, failed

        returns = await asyncio.gather(*map(back, devices))
        results.put((times, broken, answers, counts, returns))
        await asyncio.to_thread(steps.wait)

    try:
        asyncio.run(run())
    except BaseException as error:
        steps.abort()
        print(f"one part of it failed: {error!r}", file=sys.stderr)
        raise


# What the computer says


def in_mib(text):
    number, unit = re.fullmatch(r"([\d.]+)\s*(\w+)", text.strip()).groups()
    return float(number) * {"B": 1 / 1048576, "KiB": 1 / 1024, "MiB": 1, "GiB": 1024}[unit]


def look(pid, containers, found, is_over):
    """Processor in percent of one, and memory in MiB, by name."""
    before = None
    while not is_over.is_set():
        if containers:
            told = subprocess.run(
                ["docker", "stats", "--no-stream", "--format",
                 "{{.Name}}|{{.CPUPerc}}|{{.MemUsage}}", *containers],
                capture_output=True, text=True, check=True).stdout
            for row in told.splitlines():
                name, cpu, memory = row.split("|")
                found.setdefault(name, []).append(
                    (float(cpu.rstrip("%")), in_mib(memory.split("/")[0])))
        if pid:
            told = subprocess.run(["ps", "-o", "time=,rss=", "-p", str(pid)],
                                  capture_output=True, text=True, check=True).stdout.split()
            spent = 0.0
            for part in told[0].replace("-", ":").split(":"):
                spent = spent * 60 + float(part)
            now = time.monotonic()
            if before:
                cpu = 100 * (spent - before[1]) / (now - before[0])
                found.setdefault("server", []).append((cpu, int(told[1]) / 1024))
            before = now, spent
        is_over.wait(1)


def told(found):
    for name, all in sorted(found.items()):
        cpus, memories = zip(*all)
        print(f"  {name}: processor {sum(cpus) / len(cpus):.0f} % of one, "
              f"at most {max(cpus):.0f} %; memory at most {max(memories):.0f} MiB")


def spread(times):
    times = sorted(times)
    at = lambda part: times[min(len(times) - 1, int(len(times) * part))]
    return f"half within {at(.5):.1f} ms, 95 of 100 within {at(.95):.1f} ms, " \
           f"99 within {at(.99):.1f} ms, the longest {times[-1]:.1f} ms"


def main():
    ask = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ask.add_argument("server", help="where it answers, such as http://127.0.0.1:8787")
    ask.add_argument("--sql", required=True, help="a command that runs SQL from its input")
    ask.add_argument("--sockets", type=int, default=1000)
    ask.add_argument("--people", type=int, default=400, help="in all workspaces together")
    ask.add_argument("--workspaces", type=int, default=4)
    ask.add_argument("--rate", type=float, default=20, help="messages a second, of all together")
    ask.add_argument("--seconds", type=float, default=30)
    ask.add_argument("--goal", type=float, default=150, help="ms for 95 of 100")
    ask.add_argument("--processes", type=int, default=4, help="that listen and write")
    ask.add_argument("--pid", type=int, help="of the server, if it runs here")
    ask.add_argument("--containers", default="", help="names with commas")
    wanted = ask.parse_args()
    containers = [it for it in wanted.containers.split(",") if it]

    async def make():
        each = wanted.people // wanted.workspaces
        return [await make_company(wanted.server, wanted.sql, nth, each)
                for nth in range(wanted.workspaces)]

    made = asyncio.run(make())
    companies = [(workspace, places) for workspace, places, _ in made]
    seats = [(workspace, token) for workspace, places in companies for token in places]
    # Some have two or three devices.
    seats = [seats[nth % len(seats)] for nth in range(wanted.sockets)]
    # Whoever may open a channel gets what is said there.
    listeners = {}
    for workspace, places, private in made:
        for place in {it for some in places.values() for it in some}:
            listeners[place] = sum(where == workspace and (place not in private or place in places[token])
                                   for where, token in seats)

    parts = wanted.processes
    steps, results = multiprocessing.Barrier(parts + 1), multiprocessing.Queue()
    began = time.monotonic()
    children = [multiprocessing.Process(target=worker, daemon=True, args=(
        wanted.server, companies, seats[nth::parts], wanted.rate / parts, wanted.seconds, steps,
        results)) for nth in range(parts)]
    for it in children:
        it.start()
    steps.wait(300)
    print(f"{len(seats)} connections of {sum(len(it) for _, it in companies)} people in "
          f"{len(companies)} workspaces, open after {time.monotonic() - began:.1f} s", flush=True)
    found, is_over = {}, threading.Event()
    looking = threading.Thread(target=look, args=(wanted.pid, containers, found, is_over))
    looking.start()
    steps.wait(wanted.seconds + 120)
    is_over.set()
    looking.join()
    steps.wait(60)
    done = [results.get(timeout=120) for _ in children]
    steps.wait(60)
    for it in children:
        it.join(30)

    times = [it / 1e6 for part in done for it in part[0]]
    broken = [it for part in done for it in part[1]]
    answers = [it / 1e6 for part in done for it in part[2]]
    expected = sum(count * listeners.get(place, 0)
                   for part in done for place, count in part[3].items())
    returns, failed = zip(*(it for part in done for it in part[4]))
    print(f"{len(answers)} messages, {len(times)} arrivals of {expected}")
    print(f"  arrived: {spread(times)}")
    print(f"  answered: {spread(answers)}")
    told(found)
    print(f"all back at once: half within {sorted(returns)[len(returns) // 2]:.1f} s, "
          f"all within {max(returns):.1f} s, tries that failed: "
          f"{dict(collections.Counter(it for some in failed for it in some)) or 'none'}")
    middle = sorted(times)[int(len(times) * 0.95)]
    is_good = len(times) == expected and not broken and middle <= wanted.goal
    if broken:
        print(f"{len(broken)} connections broke: {broken[0]}")
    print("the goal is reached" if is_good else "THE GOAL IS MISSED")
    sys.exit(0 if is_good else 1)


if __name__ == "__main__":
    main()
