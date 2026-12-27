#!/usr/bin/env python3
"""Two applications and one server, end to end.

Starts the server on 127.0.0.1 with a database of its own, seeds it, runs two
`driver` builds of the application against it, and compares what both of them
and the server have in the end. It needs nothing but Python.

    cargo build
    (cd ../client-desktop && cargo build --features inupm/driver)
    DATABASE_URL=postgres://... scripts/two_apps.py /some/empty/folder

The user in DATABASE_URL must be allowed to create databases. The folder gets
the data of both applications, the screenshots, and the logs. macOS or Linux,
with a screen to open windows on, because the applications really paint.
"""

import base64
import json
import os
import pathlib
import secrets
import signal
import socket
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

BACKEND = pathlib.Path(__file__).resolve().parent.parent
SERVER = BACKEND / "target/debug/inupm-server"
APP = BACKEND.parent / "client-desktop/target/debug/inupm"
DATABASE = f"inupm_two_apps_{os.getpid()}"
SELECTOR_WAIT = 15
# Records that a snapshot never has, because an application asks for them.
LATER = ("inbox_item", "comment")


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def sql(url, words):
    """One statement through psql, which every PostgreSQL brings along."""
    done = subprocess.run(
        ["psql", url, "-v", "ON_ERROR_STOP=1", "-qAtc", words],
        capture_output=True, text=True, timeout=30,
    )
    if done.returncode != 0:
        raise RuntimeError(f"psql: {done.stderr.strip()}")
    return done.stdout.strip()


class Server:
    def __init__(self, folder, admin):
        self.admin = admin
        parts = urllib.parse.urlsplit(admin)
        self.url = urllib.parse.urlunsplit(parts._replace(path=f"/{DATABASE}"))
        sql(admin, f"CREATE DATABASE {DATABASE}")
        self.port = free_port()
        self.address = f"http://127.0.0.1:{self.port}"
        self.log = open(folder / "server.log", "ab")
        self.files = folder / "files"
        self.child = None
        self.secret = secrets.token_hex(32)
        seeded = subprocess.run(
            [SERVER, "dev-seed"], env=self.env(), capture_output=True, text=True, timeout=60,
        )
        if seeded.returncode != 0:
            raise RuntimeError(f"dev-seed: {seeded.stderr[-500:]}")
        rows = (line.split() for line in seeded.stdout.splitlines())
        self.people = {
            name: {"workspace": workspace, "member": int(member), "token": token}
            for name, workspace, member, token in rows
        }

    def env(self):
        return {
            "PATH": os.environ["PATH"],
            "DATABASE_URL": self.url,
            "INUPM_LISTEN": f"127.0.0.1:{self.port}",
            "INUPM_FILES": str(self.files),
            # Needed to start. This script mails nothing.
            "INUPM_SECRET": self.secret,
            "INUPM_PUBLIC_URL": self.address,
            "INUPM_SMTP_URL": "smtp://127.0.0.1:9",
            "INUPM_MAIL_FROM": "inupm <hello@inupm.example>",
        }

    def start(self):
        self.child = subprocess.Popen(
            [SERVER], env=self.env(), stdout=self.log, stderr=self.log,
        )
        for _ in range(200):
            with socket.socket() as probe:
                if probe.connect_ex(("127.0.0.1", self.port)) == 0:
                    return
            time.sleep(0.05)
        raise RuntimeError("the server did not start")

    def stop(self):
        if self.child:
            self.child.send_signal(signal.SIGTERM)
            self.child.wait(timeout=20)
            self.child = None

    def drop(self):
        self.stop()
        sql(self.admin, f"DROP DATABASE IF EXISTS {DATABASE} WITH (FORCE)")

    def ask(self, name, what, body=None):
        """A request in the name of someone: the status and the answer."""
        person = self.people[name]
        path = "/v1/session" if what == "session" else \
            f"/v1/workspaces/{person['workspace']}/{what}"
        request = urllib.request.Request(
            self.address + path,
            data=None if body is None else json.dumps(body).encode(),
            headers={
                "authorization": f"Bearer {person['token']}",
                "inupm-protocol": "2",
                "content-type": "application/json",
            },
        )
        try:
            with urllib.request.urlopen(request, timeout=20) as answer:
                return answer.status, json.load(answer)
        except urllib.error.HTTPError as error:
            return error.code, json.loads(error.read() or b"null")

    def records(self, name):
        """What a person sees, by record."""
        scopes = ask_ok(self.ask(name, "snapshot"))["scopes"]
        return by_key(it for scope in scopes for it in scope["records"])

    def inbox(self, name):
        """The inbox of a person with what they put off, as a new copy gets it
        page by page over an open connection."""
        whole = ask_ok(self.ask(name, "snapshot"))
        person, items = self.people[name], {}
        with socket.create_connection(("127.0.0.1", self.port), timeout=20) as line:
            read = line.makefile("rb")
            line.sendall((
                f"GET /v1/workspaces/{person['workspace']}/live HTTP/1.1\r\n"
                f"host: 127.0.0.1:{self.port}\r\nconnection: Upgrade\r\n"
                "upgrade: websocket\r\nsec-websocket-version: 13\r\n"
                f"sec-websocket-key: {base64.b64encode(secrets.token_bytes(16)).decode()}\r\n"
                f"authorization: Bearer {person['token']}\r\ninupm-protocol: 2\r\n\r\n"
            ).encode())
            status = read.readline()
            if b" 101 " not in status:
                raise RuntimeError(f"no open connection: {status!r}")
            while read.readline().strip():
                pass
            send_frame(line, {"frame": "start", "protocol": 2, "epoch": whole["epoch"],
                              "cursor": whole["seq"]})
            for number, filter in enumerate(("all", "later")):
                load = {"load": "inbox", "filter": filter}
                while load:
                    send_frame(line, {"frame": "load", "request": number, "load": load})
                    while (page := read_frame(read))["frame"] != "page":
                        pass
                    items |= {it["id"]: it for it in page["records"]
                              if it["record"] == "inbox_item"} if "records" in page else {}
                    after = page.get("inbox", {}).get("next")
                    load = {**load, "before": after} if after else None
        return items

    def command(self, name, command):
        """What someone does without an application."""
        batch = {"id": uuid.uuid4().hex, "commands": [command]}
        return ask_ok(self.ask(name, "commands", batch))


def send_frame(line, frame):
    """One message of a WebSocket, masked as a client has to."""
    data, mask = json.dumps(frame).encode(), secrets.token_bytes(4)
    size = bytes([0x80 | len(data)]) if len(data) < 126 else \
        bytes([0x80 | 126]) + len(data).to_bytes(2, "big")
    masked = bytes(byte ^ mask[ix % 4] for ix, byte in enumerate(data))
    line.sendall(b"\x81" + size + mask + masked)


def read_frame(read):
    """The next message of the server that holds something."""
    while True:
        kind, size = read.read(2)
        if size >= 126:
            size = int.from_bytes(read.read(2 if size == 126 else 8), "big")
        data = read.read(size)
        if kind == 0x81:
            return json.loads(data)
        if kind == 0x88:
            raise RuntimeError("the server closed the connection")


def ask_ok(answer):
    status, body = answer
    if status != 200:
        raise RuntimeError(f"the server answered {status}")
    return body


def by_key(records):
    names = ("id", "thread", "message", "conversation")

    def key(it):
        # A draft is named by its place. Of the settings there is only one.
        place = it["place"] if it["record"] == "draft" else it
        return next((place[name] for name in names if name in place), None)
    return {(it["record"], key(it)): it for it in records}


def wrong_items(server, app):
    """How the inbox in a copy is not what the server says. An application holds
    the pages that it asked for, and everything that came since."""
    copy, there = app.copy(), server.inbox(app.name)
    held = {it["id"]: it for it in copy["base"] if it["record"] == "inbox_item"}
    for id, it in held.items():
        if not it.get("is_cleared") and there.get(id) != it:
            yield f"{app.name}: inbox item {it} is not {there.get(id)}"
    ends = {it["filter"]: it for it in copy.get("inbox", {}).get("ends", [])}
    for id in there.keys() - held.keys():
        end = ends.get("later" if there[id].get("later") else "all")
        if end and not end.get("next"):
            yield f"{app.name}: inbox item {there[id]} is missing"


class Line:
    """The way of one application to the server, which can be cut or held."""

    def __init__(self, port, host="127.0.0.1"):
        self.to = (host, port)
        self.is_open = True
        self.passes = threading.Event()
        self.passes.set()
        # Seconds that each piece waits, so that a file takes a while.
        self.drag = 0
        self.ends = set()
        self.door = socket.create_server(("127.0.0.1", 0))
        self.address = f"http://127.0.0.1:{self.door.getsockname()[1]}"
        threading.Thread(target=self.serve, daemon=True).start()

    def serve(self):
        while True:
            try:
                near, _ = self.door.accept()
            except OSError:
                return
            if not self.is_open:
                near.close()
                continue
            try:
                far = socket.create_connection(self.to, timeout=5)
            except OSError:
                near.close()
                continue
            far.settimeout(None)
            self.ends |= {near, far}
            for one, other in ((near, far), (far, near)):
                threading.Thread(target=self.pass_on, args=(one, other), daemon=True).start()

    def pass_on(self, one, other):
        try:
            while data := one.recv(65536):
                self.passes.wait()
                time.sleep(self.drag * len(data) / 65536)
                other.sendall(data)
        except OSError:
            pass
        for end in (one, other):
            self.ends.discard(end)
            try:
                end.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def cut(self):
        self.is_open = False
        for end in list(self.ends):
            try:
                end.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def mend(self):
        self.is_open = True

    def hold(self):
        """Everything waits on its way until `release`."""
        self.passes.clear()

    def release(self):
        self.passes.set()


class App:
    """One application with a folder and a home of its own."""

    def __init__(self, server, name, folder):
        self.server, self.name = server, name
        self.line = Line(server.port)
        self.data = folder / name / "data"
        self.home = folder / name / "home"
        # What the system would do: choosing files, and the clipboard.
        self.system = folder / name / "system"
        self.data.mkdir(parents=True)
        self.home.mkdir()
        self.system.mkdir()
        self.shots = folder / "screens"
        self.shots.mkdir(exist_ok=True)
        self.log = open(folder / f"{name}.log", "ab")
        self.child = None

    def token(self):
        return self.server.people[self.name]["token"]

    def env(self):
        env = {
            "PATH": os.environ["PATH"],
            "HOME": str(self.home),
            "INUPM_DATA": str(self.data),
            "INUPM_SERVER": self.line.address,
            "INUPM_SYSTEM": str(self.system),
            "INUPM_TOKEN": self.token(),
            "GPUI_KIT_DRIVER": "stdin",
            "GPUI_KIT_DRIVER_SIZE": "1440x900",
        }
        for kept in ("DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "TMPDIR"):
            if kept in os.environ:
                env[kept] = os.environ[kept]
        return env

    def start(self):
        self.child = subprocess.Popen(
            [APP], env=self.env(), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=self.log, text=True, bufsize=1,
        )

    def kill(self):
        """As a crash or a pulled plug would: without a word."""
        if self.child:
            self.child.kill()
            self.child.wait(timeout=10)
            self.child = None

    def quit(self):
        if self.child:
            self.child.stdin.close()
            try:
                self.child.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.child.kill()
                self.child.wait(timeout=10)
            self.child = None

    def tell(self, line):
        """A command for the driver, and its answer."""
        self.child.stdin.write(line + "\n")
        while True:
            answer = self.child.stdout.readline()
            if not answer:
                raise RuntimeError(f"{self.name}: the application ended")
            if answer.startswith("{"):
                return json.loads(answer)

    def do(self, line):
        if line.startswith("click "):
            self.wait_for_notices(line.removeprefix("click ").removesuffix(" right"))
        answer = self.tell(line)
        if not answer.get("ok"):
            raise RuntimeError(f"{self.name}: {line!r}: {json.dumps(answer)[:600]}")
        return answer

    def wait_for_notices(self, selector, most=20):
        """A notice lies over what is below it for some seconds, and would get
        the click."""
        end = time.monotonic() + most
        while time.monotonic() < end:
            notices = self.tell("find role:alert").get("elements", [])
            target = notices and self.tell(f"find {selector}").get("elements", [])
            if not target or "notification" in target[0]["path"]:
                return
            its = target[0]["bounds"]
            x, y = its["x"] + its["width"] / 2, its["y"] + its["height"] / 2
            if not any(it["x"] <= x <= it["x"] + it["width"]
                       and it["y"] <= y <= it["y"] + it["height"]
                       for it in (notice["bounds"] for notice in notices)):
                return
            time.sleep(0.05)

    def until(self, selector, is_there=True, most=SELECTOR_WAIT):
        """Waits until something is on the screen, or no longer."""
        end = time.monotonic() + most
        while True:
            answer = self.tell(f"find {selector}")
            found = answer.get("count", 0) > 0
            if found == is_there:
                return time.monotonic()
            if time.monotonic() > end:
                self.shot("timeout")
                raise RuntimeError(f"{self.name}: waited for {selector!r} ({is_there}) in vain")
            time.sleep(0.01)

    def shot(self, name):
        path = self.shots / f"{name}-{self.name}.png"
        # A window behind others gets no frames, so nothing in it moves on
        # until the driver asks.
        for _ in range(3):
            self.do("frame 1")
            self.do("wait 150")
        self.do(f"screenshot {path}")
        return path

    def copy(self):
        """What the file of the copy holds."""
        files = list((self.data / "sync").glob("*.json"))
        if len(files) != 1:
            raise RuntimeError(f"{self.name}: {len(files)} copies")
        return json.loads(files[0].read_bytes())

    # What a person does

    def go(self, name):
        """To a channel or a project in the sidebar."""
        rows = self.tell("find role:button")["elements"]
        # Unread messages are part of the label.
        label = next(it["label"] for it in rows
                     if it["label"] and it["bounds"]["x"] < 100
                     and it["label"].split(",")[0] == name)
        self.do(f"click role:button {json.dumps('label:' + label, ensure_ascii=False)}")
        self.do("wait 150")

    def say(self, channel, words):
        self.go(channel)
        self.do(f"type {words}")
        self.do("key enter")

    def rows(self):
        """The tasks in the list on the screen, as they are read aloud."""
        return [it["label"] for it in self.tell("find role:listboxoption")["elements"]]

    def delete_open_task(self):
        """The button stands at the end of the panel."""
        self.do("scroll id:task-details 0 -5000")
        self.do("wait 200")
        self.do("click id:delete-task")

    def until_row(self, words, is_there=True, most=SELECTOR_WAIT):
        end = time.monotonic() + most
        while any(words in row for row in self.rows()) != is_there:
            if time.monotonic() > end:
                self.shot("timeout")
                raise RuntimeError(f"{self.name}: no task {words!r} ({is_there}): {self.rows()}")
        return time.monotonic()

    def create(self, project, title):
        self.go(project)
        self.do("click id:new-task-button")
        self.do("wait 300")
        self.do(f"type {title}")
        self.do("key enter")

    def open_task(self, title):
        row = next(it for it in self.tell("find role:listboxoption")["elements"]
                   if title in it["label"])
        self.do(f"click id:{row['path'][-1]}")
        self.until("id:task-details")
        self.do("wait 300")

    def rename(self, title):
        """The task that is open."""
        self.do("click id:task-title")
        self.do("key secondary-a")
        self.do(f"type {title}")
        self.do("key enter")

    def choose(self, button, value):
        self.do(f"click id:{button}")
        self.do("wait 200")
        self.do(f"click label:{json.dumps(value)[1:-1]} role:menuitem"
                if " " not in value else f'click "label:{value}" role:menuitem')
        self.do("wait 100")


# What has to be true


def settle(server, apps, most=30):
    """Waits until every copy holds what the server says, and nothing waits."""
    end = time.monotonic() + most
    while True:
        wrong = [it for app in apps for it in differences(server, app)]
        if not wrong:
            return
        if time.monotonic() > end:
            for app in apps:
                app.shot("unsettled")
            raise RuntimeError("not the same in the end: " + "; ".join(wrong)[:1500])
        time.sleep(0.2)


def differences(server, app):
    copy, records = app.copy(), server.records(app.name)
    if copy["queue"]:
        yield f"{app.name}: {len(copy['queue'])} batches wait"
    yield from wrong_items(server, app)
    base = {key: it for key, it in by_key(copy["base"]).items() if key[0] not in LATER}
    for key in base.keys() ^ records.keys():
        yield f"{app.name}: {key} is only on one side"
    for key in base.keys() & records.keys():
        if base[key] != records[key]:
            yield f"{app.name}: {key}: {base[key]} is not {records[key]}"


def bodies(server, name):
    messages = (it for key, it in server.records(name).items() if key[0] == "message")
    return [it["content"].get("body") for it in messages]


def titles(server, name):
    tasks = (it for key, it in server.records(name).items() if key[0] == "task")
    return [it["title"] for it in tasks]


def expect(is_true, words):
    if not is_true:
        raise RuntimeError(f"wrong: {words}")


def find(server, name, kind, /, **fields):
    for (record, _), it in server.records(name).items():
        if record == kind and all(it.get(field) == value for field, value in fields.items()):
            return it
    raise RuntimeError(f"no {kind} {fields}")


# The scenarios, in the order in which they run


def together(server, rani, dewi):
    """Both write and change at once."""
    server.stop()
    rani.start()
    rani.until("id:server-waiting")
    rani.do("wait 1500")
    rani.shot("1-no-server-yet")
    server.start()
    dewi.start()
    for app in (rani, dewi):
        app.until("role:button label:umum")
    rani.say("umum", "Halo dari Rani")
    dewi.say("umum", "Halo dari Dewi")
    rani.create("Gudang", "Cek stok")
    dewi.go("Gudang")
    dewi.until_row("Cek stok")
    dewi.open_task("Cek stok")
    rani.open_task("Cek stok")
    # Different fields of one task at the same time.
    dewi.choose("task-priority", "Mendesak")
    rani.choose("task-status", "Dikerjakan")
    settle(server, [rani, dewi])
    task = find(server, "Dewi", "task", title="Cek stok")
    expect(task["priority"] == "urgent", "the priority of Dewi is there")
    rani.shot("2-together")
    dewi.shot("2-together")
    expect(sorted(bodies(server, "Budi")) == ["Halo dari Dewi", "Halo dari Rani"], "two messages")


def measure(server, rani, dewi, count=20):
    """From the key that sends in one application to the row in the other."""
    for app in (rani, dewi):
        app.go("Gudang")
    waits = []
    for number in range(count):
        one, other = (rani, dewi) if number % 2 else (dewi, rani)
        one.do("click id:new-task-button")
        one.do("wait 300")
        one.do(f"type Ukur {number:02}.")
        begun = time.monotonic()
        one.do("key enter")
        waits.append((other.until_row(f"Ukur {number:02}.") - begun) * 1000)
        one.do("wait 200")
    waits.sort()
    # How long a look itself takes, which is a part of each number above.
    begun = time.monotonic()
    for _ in range(10):
        rani.rows()
    look = (time.monotonic() - begun) * 100
    print(f"  from key to row, {count} tasks: middle {waits[len(waits) // 2]:.0f} ms,"
          f" longest {waits[-1]:.0f} ms, one look {look:.0f} ms")
    settle(server, [rani, dewi])


def offline(server, rani, dewi):
    """One loses the line, writes, dies, starts without a line, and comes back."""
    rani.line.cut()
    rani.go("umum")
    rani.until("id:connection-line")
    for number in (1, 2, 3):
        rani.say("umum", f"Tanpa jaringan {number}")
    rani.create("Gudang", "Dibuat tanpa jaringan")
    rani.do("wait 300")
    rani.open_task("Cek stok")
    rani.rename("Cek stok rak B")
    rani.do("wait 700")
    rani.shot("3-offline")
    rani.kill()
    dewi.say("umum", "Dewi menulis selagi Rani pergi")
    dewi.go("Gudang")
    dewi.open_task("Cek stok")
    dewi.choose("task-owner", "Budi")
    rani.start()
    rani.until("role:button label:umum")
    rani.go("umum")
    rani.do("wait 500")
    rani.shot("4-started-offline")
    expect(len(rani.copy()["queue"]) > 0, "the queue came through the kill")
    expect("Tanpa jaringan 1" not in bodies(server, "Dewi"), "nothing went out")
    rani.line.mend()
    settle(server, [rani, dewi], most=60)
    said = bodies(server, "Dewi")
    for number in (1, 2, 3):
        expect(said.count(f"Tanpa jaringan {number}") == 1, "each message once")
    expect(titles(server, "Dewi").count("Dibuat tanpa jaringan") == 1, "the task once")
    task = find(server, "Dewi", "task", title="Cek stok rak B")
    expect(task["owner"] == server.people["Budi"]["member"], "both changes are there")
    rani.shot("5-back-online")


def killed(server, rani, dewi, times=8):
    """Dies at another moment each time, also while a batch is on its way."""
    for number in range(times):
        rani.say("umum", f"Mati {number}")
        time.sleep(number * 0.02)
        rani.kill()
        rani.start()
        rani.until("role:button label:umum")
    settle(server, [rani, dewi])
    said = bodies(server, "Dewi")
    counts = [said.count(f"Mati {number}") for number in range(times)]
    expect(max(counts) == 1, f"nothing twice: {counts}")
    print(f"  killed 0 to {(times - 1) * 20} ms after the key, there afterwards: {counts}")


def undo(server, rani, dewi):
    """Takes a deletion back after someone else changed the task."""
    rani.go("Gudang")
    dewi.go("Gudang")
    rani.create("Gudang", "Hitung palet")
    dewi.until_row("Hitung palet")
    settle(server, [rani, dewi])
    rani.line.cut()
    rani.open_task("Hitung palet")
    rani.delete_open_task()
    rani.until("id:undo-delete-task")
    dewi.open_task("Hitung palet")
    dewi.rename("Hitung palet kayu")
    dewi.until_row("Hitung palet kayu")
    rani.shot("6-deleted")
    rani.do("click id:undo-delete-task")
    rani.do("wait 500")
    rani.line.mend()
    settle(server, [rani, dewi], most=60)
    rani.go("Gudang")
    rani.until_row("Hitung palet kayu")
    rani.shot("7-undone")
    expect("Hitung palet" not in titles(server, "Rani"), "the undo left the new title")


def refused(server, rani, dewi):
    """Changes a task that someone else deleted in the meantime."""
    dewi.go("Gudang")
    dewi.line.cut()
    dewi.open_task("Hitung palet kayu")
    dewi.rename("Hitung palet plastik")
    dewi.do("wait 500")
    rani.open_task("Hitung palet kayu")
    rani.delete_open_task()
    rani.until_row("Hitung palet kayu", False)
    dewi.line.mend()
    dewi.until("id:copy-refused", most=60)
    dewi.shot("8-refused")
    settle(server, [rani, dewi])
    unsent = [it["text"] for it in dewi.copy()["unsent"]]
    expect(unsent == ["Hitung palet plastik"], f"the words are kept: {unsent}")
    dewi.do("click id:copy-refused")
    dewi.do("wait 1000")
    expect(not dewi.copy()["unsent"], "copied words are let go")


def lost_channel(server, rani, dewi):
    """Loses a private channel while away, with a message in it to send."""
    rani.say("keuangan", "Rahasia keuangan")
    settle(server, [rani, dewi])
    dewi.line.cut()
    dewi.go("keuangan")
    dewi.until("id:connection-line")
    dewi.say("keuangan", "Usul anggaran saya")
    dewi.do("wait 500")
    channel = find(server, "Rani", "conversation", name="keuangan")
    server.command("Rani", {
        "command": "remove_from_channel",
        "conversation": channel["id"],
        "member": server.people["Dewi"]["member"],
    })
    dewi.line.mend()
    dewi.until("id:copy-refused", most=60)
    dewi.do("wait 300")
    dewi.shot("9-lost-channel")
    settle(server, [rani, dewi])
    kept = json.dumps(dewi.copy()["base"])
    expect("Rahasia" not in kept, "nothing of the channel stays in the copy")
    expect("Usul anggaran saya" not in bodies(server, "Rani"), "the message was not taken")
    expect(dewi.tell("find role:button label:keuangan")["count"] == 0, "the channel is gone")
    # The words outlast a restart until someone takes them.
    dewi.quit()
    dewi.start()
    dewi.until("id:copy-refused")
    dewi.shot("10-told-again")
    dewi.do("click id:copy-refused")
    server.command("Rani", {
        "command": "add_to_channel",
        "conversation": channel["id"],
        "members": [server.people["Dewi"]["member"]],
    })
    dewi.until("role:button label:keuangan")
    settle(server, [rani, dewi])
    expect("Rahasia" in json.dumps(dewi.copy()["base"]), "the channel came back whole")


def restarted(server, rani, dewi):
    """The server goes and comes back."""
    server.stop()
    rani.go("umum")
    rani.until("id:connection-line")
    rani.say("umum", "Selagi server mati")
    server.start()
    begun = time.monotonic()
    rani.until("id:connection-line", False, most=60)
    print(f"  online again {time.monotonic() - begun:.1f} s after the server")
    settle(server, [rani, dewi], most=60)
    expect(bodies(server, "Dewi").count("Selagi server mati") == 1, "the message once")


def other_epoch(server, rani, dewi):
    """The server comes back from a backup: its history is another one."""
    before = rani.copy()["epoch"]
    server.stop()
    rani.say("umum", "Sebelum epoch baru")
    rani.do("wait 500")
    sql(server.url, "UPDATE server_state SET epoch ="
                    " decode(replace(gen_random_uuid()::text, '-', ''), 'hex')")
    server.start()
    settle(server, [rani, dewi], most=60)
    expect(rani.copy()["epoch"] != before, "the copy has the new epoch")
    expect(bodies(server, "Dewi").count("Sebelum epoch baru") == 1, "the message once")


def idle(server, rani, dewi, seconds=20):
    """Nothing happens, so nothing works."""
    for app in (rani, dewi):
        app.do("wait 1500")
    before = [cpu_time(app.child.pid) for app in (rani, dewi)]
    time.sleep(seconds)
    used = [cpu_time(app.child.pid) - was for app, was in zip((rani, dewi), before)]
    print(f"  processor time in {seconds} s while connected: "
          + ", ".join(f"{it * 1000:.0f} ms" for it in used))


def cpu_time(pid):
    words = subprocess.run(
        ["ps", "-o", "time=", "-p", str(pid)], capture_output=True, text=True, timeout=10,
    ).stdout.strip()
    seconds = 0.0
    for part in words.split(":"):
        seconds = seconds * 60 + float(part)
    return seconds


def starts_the_same(server, rani, dewi):
    """What the next start shows is what the server says."""
    for app in (rani, dewi):
        app.quit()
        app.start()
        app.until("role:button label:Gudang")
        app.go("Gudang")
        for title in titles(server, app.name):
            app.until_row(title)
        expect(len(app.rows()) == len(titles(server, app.name)), "no other tasks")
    settle(server, [rani, dewi])
    for app in (rani, dewi):
        app.go("umum")
        app.shot("11-in-the-end")


SCENARIOS = [
    together, offline, killed, undo, refused, lost_channel,
    restarted, other_epoch, idle, starts_the_same, measure,
]


def main():
    if len(sys.argv) != 2 or "DATABASE_URL" not in os.environ:
        sys.exit(__doc__)
    folder = pathlib.Path(sys.argv[1]).resolve()
    folder.mkdir(parents=True, exist_ok=True)
    if any(folder.iterdir()):
        sys.exit(f"{folder} is not empty")
    server = Server(folder, os.environ["DATABASE_URL"])
    apps = []
    try:
        apps = [App(server, name, folder) for name in ("Rani", "Dewi")]
        for scenario in SCENARIOS:
            print(f"{scenario.__name__}: {scenario.__doc__.strip()}", flush=True)
            scenario(server, *apps)
        print("all of it holds")
    finally:
        for app in apps:
            app.kill()
        server.drop()


if __name__ == "__main__":
    main()
