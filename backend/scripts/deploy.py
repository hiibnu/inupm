#!/usr/bin/env python3
"""The server as it runs on a VPS, end to end: installed, used, updated, lost,
and brought back.

Runs six stages side by side, each with a copy of the repository, an `.env`,
containers, and volumes of its own, and uses nothing but the commands of
`docs/INSTALL.md`. Nothing of a real installation or of the containers for
development is touched.

    (cd ../client-desktop && cargo build --features inupm/driver)
    scripts/deploy.py /some/empty/folder [stage]

- `life`: two real applications through Caddy, an update, the way back, and a
  VPS that is lost and restored on another one. A picture of every step.
- `trouble`: wrong settings, wrong passwords, full disks, and everything killed
  in the middle.
- `harm`: what an owner in a hurry could do to the data, a second VPS, a wrong
  clock, a damaged place, and a loss of power before every command.
- `updates`: updates and ways back that fail or are cut off at each step.
- `outside`: what can be reached, forged and slow callers, HTTPS, and where
  secrets could be seen.
- `calls`: the media server, for new and for older installations, and without it.

It needs Docker, the images of `Dockerfile` and `axllent/mailpit`, and about 4 GB
of memory for Docker. The first time it builds the server. DEPLOY_NAME is what
the names of all containers and volumes begin with. DEPLOY_STAY is for how many
seconds the applications stay connected before the update, 100 without it.
"""

import json
import os
import pathlib
import signal
import sys
import time

from chat import run_all
from deploy_calls import calls
from deploy_stage import Vps, docker, make_place, until
from deploy_harm import UPDATES, harm
from deploy_outside import outside
from deploy_trouble import trouble

os.environ["TEST_MAILBOX_URL"] = "set by the stage"
import accounts  # noqa: E402  (reads the variable above)
from accounts import AccountServer, Desk, address, codes  # noqa: E402
from chat_files import bytes_of, file_id  # noqa: E402
from chat_stage import WORDS, Person, noise  # noqa: E402
from two_apps import App, Line, bodies, expect, find, settle, titles  # noqa: E402

NAME = os.environ.get("DEPLOY_NAME", "inupm-test")
STAY = int(os.environ.get("DEPLOY_STAY", "100"))
MARK = "Dibaca oleh tidak seorang pun di log"
# What a new version may bring. It is no real one, so it has a high number.
MIGRATION = "CREATE TABLE only_for_the_test (id bigint PRIMARY KEY);\n"


class Remote(AccountServer):
    """The server behind Caddy, with what the other scripts ask of one."""

    def __init__(self, vps):
        self.people = {}
        self.move(vps)

    def move(self, vps):
        self.vps, self.port, self.address = vps, vps.doors["http"], vps.address


class Watched(Line):
    """Also knows which connections carry the news."""

    def __init__(self, port):
        self.news = set()
        super().__init__(port)

    def pass_on(self, one, other):
        try:
            if b"/live " in one.recv(200, 2):  # MSG_PEEK
                self.news.add(one)
        except OSError:
            pass
        super().pass_on(one, other)

    def open_news(self):
        return self.news & self.ends


class Colleague(Desk, Person):
    """Signs in like a new person, and does what people of the chat do."""

    def __init__(self, stage, name, locale, appearance):
        App.__init__(self, stage.server, name, stage.folder)
        self.stage, self.locale, self.count = stage, locale, 0
        self.words = {**WORDS[locale], **accounts.WORDS[locale]}
        self.line = Watched(stage.server.port)
        self.shots = stage.shots
        (self.data / "preferences").write_text(f"appearance={appearance}\nlocale={locale}\n")

    def picture(self, name):
        self.stage.count += 1
        return self.shot(f"{self.stage.count:02}-{name}-{self.locale}")


class Life:
    def __init__(self, folder, shots):
        self.folder, self.shots, self.count, self.people = folder, shots, 0, []
        self.place = f"{NAME}-life-place"
        make_place(self.place)
        self.vps = Vps(folder / "vps-1", f"{NAME}-life-1", self.place)
        self.all = [self.vps]
        self.server = Remote(self.vps)

    def sql(self, words):
        return self.vps.sql(words)

    def close(self):
        for person in self.people:
            person.kill()
        for vps in self.all:
            vps.destroy()
        docker("volume", "rm", self.place)

    def mail(self):
        self.vps.mailboxes()
        accounts.MAILBOX = f"http://127.0.0.1:{self.vps.doors['mail']}"


def installing(it):
    """From an empty folder to a server that runs, in the order of the guide."""
    vps = it.vps
    vps.fails("start", says="there is no .env yet. Begin with ./inupm init")
    vps.run("init")
    vps.fails("init", says="nothing was done")
    vps.fails("start", says="write your domain into .env")
    vps.fill_in()
    begun = time.monotonic()
    expect("It runs." in vps.run("start", most=3600), "it says so")
    print(f"  built and started in {time.monotonic() - begun:.0f} s", flush=True)
    said = vps.run("status")
    expect("healthy" in said and "Disk:" in said, f"the status: {said}")
    until(lambda: vps.snapshots("good"), "the first backup by itself", 120)
    expect("Backup: NONE" not in vps.run("status"), "and the status knows it")


def signing_in(it):
    """Rani signs in through Caddy with a code from the mailbox, makes a workspace,
    and invites Dewi, who comes in the same way."""
    it.mail()
    rani = it.rani = Colleague(it, "Rani", "id", "light")
    dewi = it.dewi = Colleague(it, "Dewi", "en", "dark")
    it.people = [rani, dewi]
    rani.start()
    rani.sign_in(address("Rani"))
    rani.until("id:sign-in-choices")
    rani.do("click id:create-workspace-0")
    rani.until("id:your-profile")
    rani.do("click role:textinput")
    rani.do("type Rani Wijaya")
    rani.do("key enter")
    rani.until("id:new-workspace")
    rani.do("click role:textinput")
    rani.do("type Toko Sentosa")
    for _ in range(2):
        rani.do("click id:step-on")
        rani.do("wait 300")
    rani.do("click role:textinput nth=1")
    rani.do("type Pembukaan")
    rani.do("click id:step-on")
    rani.at("Toko Sentosa")
    it.server.meet(rani, "Toko Sentosa")
    rani.members()
    rani.do("click id:members-invites")
    rani.until("id:invites")
    rani.do("click id:invite-people")
    rani.do("wait 400")
    rani.do(f"type {address('Dewi')}")
    rani.do("click id:confirm-form")
    until(lambda: accounts.mails(address("Dewi")), "the invitation")
    dewi.start()
    dewi.sign_in(address("Dewi"))
    dewi.until("id:your-profile")
    dewi.do("click role:textinput")
    dewi.do("type Dewi Lestari")
    dewi.do("key enter")
    dewi.at("Toko Sentosa")
    it.server.meet(dewi, "Toko Sentosa")
    expect(len(codes(address("Dewi"))) == 1, "one code was enough")


def working(it):
    """Messages, a task for Dewi, and a file of 20 MB in both directions."""
    rani, dewi, server = it.rani, it.dewi, it.server
    rani.say("umum", MARK)
    dewi.say("umum", "Halo Rani")
    rani.create("Pembukaan", "Cek stok")
    rani.until_row("Cek stok")
    # Until the form is gone.
    rani.rest(600)
    rani.open_task("Cek stok")
    rani.choose("task-owner", "Dewi Lestari")
    rani.press("id:close-panel")
    until(lambda: server.inbox("Dewi"), "the task in her inbox")
    it.film = noise(it.folder / "Rekaman.mp4", 20_000_000)
    rani.go("umum")
    rani.attach(it.film)
    rani.write("Rekaman rapat")
    film = it.film_id = file_id(it, it.film.name)
    dewi.go("umum")
    dewi.until(f"id:file-{film}")
    to = it.folder / "turun.mp4"
    (dewi.system / "chosen").write_text(str(to))
    dewi.do(f"move id:file-{film}")
    dewi.press(f"id:file-menu-{film}")
    dewi.item("files.download")
    until(lambda: to.exists() and to.stat().st_size == 20_000_000, "the film")
    expect(to.read_bytes() == it.film.read_bytes(), "the same bytes")
    settle(server, [rani, dewi])
    dewi.picture("film-downloaded")
    expect({MARK, "Halo Rani", "Rekaman rapat"} <= set(bodies(server, "Dewi")), "all of it")


def staying(it):
    """Both stay connected for longer than every timeout, on one connection."""
    before = [person.line.open_news() for person in it.people]
    expect(all(before), "each has a connection for news")
    end = time.monotonic() + STAY
    while time.monotonic() < end:
        time.sleep(min(5, max(0, end - time.monotonic())))
        expect(not any(it.has("id:connection-line") for it in it.people), "nobody is offline")
    for person, lines in zip(it.people, before):
        expect(lines <= person.line.open_news(), f"{person.name} has the same connection")
    it.rani.say("umum", "Masih tersambung")
    until(lambda: "Masih tersambung" in json.dumps(it.dewi.copy()["base"]), "it to arrive")
    print(f"  {STAY} s on one connection", flush=True)


def with_a_pause(it, running, words):
    """Rani writes while the server is replaced, and all of it comes back. Returns
    what ./inupm said."""
    rani, dewi, server = it.rani, it.dewi, it.server
    rani.go("umum")
    dewi.go("umum")
    begun = {}
    for person in it.people:
        begun[person.name] = person.until("id:connection-line", most=1200)
    rani.write(words)
    rani.rest()
    rani.picture("terputus")
    dewi.picture("offline")
    code, said = it.vps.end(running)
    expect(code == 0, f"it works: {said[-1500:]}")
    is_up = time.monotonic()
    for person in it.people:
        back = person.until("id:connection-line", False, most=60)
        print(f"  {person.name}: {back - begun[person.name]:.1f} s offline,"
              f" back {max(0, back - is_up):.1f} s after the command ended", flush=True)
    settle(server, it.people, most=60)
    expect(bodies(server, "Dewi").count(words) == 1, "what was written meanwhile came once")
    rani.picture("tersambung-lagi")
    dewi.picture("back-again")
    return said


def updating(it):
    """A new version with a new migration. The applications come back by themselves."""
    vps, server = it.vps, it.server
    (vps.folder / "backend/migrations/9000_only_for_the_test.sql").write_text(MIGRATION)
    epoch = it.rani.copy()["epoch"]
    with_a_pause(it, vps.begin("update"), "Ditulis selama pembaruan")
    expect(vps.sql("SELECT max(version) FROM _sqlx_migrations") == "9000", "the new one runs")
    expect(len(vps.snapshots("before-update")) == 1, "with a backup before it")
    settle(server, it.people)
    expect(it.rani.copy()["epoch"] == epoch, "an update is no new history")


def going_back(it):
    """The new version is taken back. It changed the database, so this is a restore,
    and the applications load a new history."""
    vps, server = it.vps, it.server
    (vps.folder / "backend/migrations/9000_only_for_the_test.sql").unlink()
    epoch = it.rani.copy()["epoch"]
    said = with_a_pause(it, vps.begin("back", answer="back"), "Ditulis selama kembali")
    expect("needs the backup" in said, "it says what is lost")
    expect(vps.sql("SELECT max(version) FROM _sqlx_migrations") != "9000", "the old one runs")
    expect(it.rani.copy()["epoch"] != epoch, "another history")
    said = bodies(server, "Dewi")
    expect(said.count("Masih tersambung") == 1, "what was there before the update is there")
    vps.run("restore", "done", answer="remove")
    expect(vps.sql("SELECT count(*) FROM pg_database WHERE datname LIKE 'inupm_%'") == "0",
           "and nothing is left of it")


def losing_everything(it):
    """A backup, more work, and then the VPS is gone with every container and volume.
    A new one comes up from the backup and the old `.env`."""
    rani, dewi, server, old = it.rani, it.dewi, it.server, it.vps
    settle(server, it.people)
    before = {name: (server.records(name), server.inbox(name)) for name in ("Rani", "Dewi")}
    tables = ("accounts", "sessions", "workspaces", "members", "messages", "tasks",
              "inbox_items", "files", "file_parts")
    count = lambda: [it.sql(f"SELECT count(*) FROM {name}") for name in tables]
    counts, epoch = count(), rani.copy()["epoch"]
    # Beside running applications, like the one at night.
    old.run("backup")
    rani.say("umum", "Setelah cadangan")
    until(lambda: "Setelah cadangan" in bodies(server, "Dewi"), "it on the server")
    settle(server, it.people)
    for person in it.people:
        person.line.cut()
        person.until("id:connection-line")
    rani.say("umum", "Ditulis saat server hilang")
    dewi.create("Pembukaan", "Pesan kardus")
    rani.go("umum")
    rani.rest(500)
    rani.picture("server-hilang")
    env = (old.deploy / ".env").read_text()
    old.destroy()
    left = docker("ps", "-aq", "--filter", f"label=com.docker.compose.project={old.project}")
    left += docker("volume", "ls", "-q", "--filter",
                   f"label=com.docker.compose.project={old.project}")
    expect(not left, "nothing is left")

    new = it.vps = Vps(it.folder / "vps-2", f"{NAME}-life-2", it.place, old.doors)
    it.all.append(new)
    (new.deploy / ".env").write_text(env)
    server.move(new)
    begun = time.monotonic()
    said = new.run("restore", answer="restore", most=3600)
    print(f"  restored in {time.monotonic() - begun:.0f} s", flush=True)
    expect("WARNING" not in said, f"no file is missing: {said}")
    # Before any application is back.
    expect(count() == counts, f"as many of everything: {count()} and {counts}")
    for name, (records, inbox) in before.items():
        expect(server.records(name) == records, f"{name} sees the same")
        expect(server.inbox(name) == inbox, f"{name} has the same inbox")
    expect(bytes_of(it, "Dewi", it.film_id) == it.film.read_bytes(), "the film, byte for byte")

    for person in it.people:
        person.line.mend()
    for person in it.people:
        person.until("id:connection-line", False, most=60)
    settle(server, it.people, most=60)
    expect(rani.copy()["epoch"] != epoch, "the applications know that it is another history")
    said = bodies(server, "Dewi")
    expect(said.count("Ditulis saat server hilang") == 1, "what was not sent came once")
    expect(titles(server, "Rani").count("Pesan kardus") == 1, "the task too")
    expect("Setelah cadangan" not in said, "what came after the backup is lost, as the guide says")
    expect(rani.has("id:workspace-menu") and dewi.has("id:workspace-menu"), "still signed in")
    rani.go("umum")
    rani.picture("setelah-pemulihan")
    dewi.go("Pembukaan")
    dewi.picture("after-the-restore")


def going_on(it):
    """Both write to each other on the new VPS, a new code comes, and backups go on."""
    rani, dewi, server = it.rani, it.dewi, it.server
    rani.say("umum", "Server baru")
    dewi.say("umum", "Terlihat")
    until(lambda: {"Server baru", "Terlihat"} <= set(bodies(server, "Dewi")), "both")
    settle(server, it.people)
    it.mail()
    dewi.quit()
    third = Colleague(it, "Sari", "id", "dark")
    it.people.append(third)
    third.start()
    third.sign_in(address("Sari"))
    third.until("id:sign-in-choices")
    dewi.start()
    dewi.at("Toko Sentosa")
    it.vps.run("backup")
    it.vps.run("check-backup")
    find(server, "Dewi", "message", id=int(
        it.sql("SELECT id FROM messages WHERE body = 'Server baru'")))


def quiet_logs(it):
    """No log holds what people wrote, or who they are."""
    logs = it.vps.run("logs") + "".join(
        path.read_text(errors="replace") for path in it.folder.glob("**/*.log"))
    tokens = [person["token"] for person in it.server.people.values()]
    for words in (MARK, "Rani Wijaya", "Toko Sentosa", accounts.RUN, it.film.name, "/v1/",
                  *tokens, *it.vps.secrets()):
        expect(words not in logs, f"a log holds {words[:12]!r}")


LIFE = (installing, signing_in, working, staying, updating, going_back, losing_everything,
        going_on, quiet_logs)


def life(folder, shots):
    it = Life(folder, shots)
    try:
        for scene in LIFE:
            print(f"life: {' '.join(scene.__doc__.split())}", flush=True)
            scene(it)
    except RuntimeError:
        for person in it.people:
            if person.child and person.child.poll() is None:
                person.shot("failed")
        raise
    finally:
        it.close()


STAGES = {
    "life": life,
    "trouble": lambda folder, _: trouble(folder, f"{NAME}-trouble"),
    "harm": lambda folder, _: harm(folder, f"{NAME}-harm"),
    "updates": lambda folder, _: harm(folder, f"{NAME}-updates", UPDATES),
    "outside": lambda folder, _: outside(folder, f"{NAME}-outside"),
    "calls": lambda folder, _: calls(folder, f"{NAME}-calls"),
}


def main():
    if len(sys.argv) not in (2, 3) or len(sys.argv) == 3 and sys.argv[2] not in STAGES:
        sys.exit(__doc__)
    folder = pathlib.Path(sys.argv[1]).resolve()
    if len(sys.argv) == 2:
        run_all(__file__, folder, STAGES)
        return
    # Whoever ends this gets rid of the containers too.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    shots = folder / "screens"
    shots.mkdir(parents=True, exist_ok=True)
    mine = folder / sys.argv[2]
    mine.mkdir()
    STAGES[sys.argv[2]](mine, shots)
    print(f"{sys.argv[2]}: all of it holds", flush=True)


if __name__ == "__main__":
    main()
