"""How the owner of a VPS could lose data, be locked out, or believe in a backup
that is none: haste, a second VPS, a wrong clock, a damaged place, an update that
is cut off, and a loss of power at any moment."""

import asyncio
import hashlib
import os
import pathlib
import secrets
import signal
import threading
import time
from urllib.error import HTTPError
from urllib.request import urlopen

from deploy_stage import Hand, Vps, docker, expect, make_place, until
from deploy_trouble import dumping, held, let_go
from load import content, make_company

KILLS = pathlib.Path(__file__).with_name("deploy_kills.sh")
# Every sign that has a meaning in an address, in a shell, or in `.env`.
PASSWORD = 'a@b:c/d?e#f%41&g $h `i` "j" + {k} [l] \\ m;n=o*'
MIGRATION = "CREATE TABLE only_for_the_test (id bigint PRIMARY KEY);\n"
REFUSED = "was made by another installation"


class Harm:
    def __init__(self, folder, name):
        self.folder, self.name, self.place = folder, name, f"{name}-place"
        make_place(self.place)
        self.vps = Vps(folder / "vps", f"{name}-1", self.place)
        self.all = [self.vps]

    def close(self):
        docker("rm", "-f", f"{self.name}-holder", is_good=False)
        for vps in self.all:
            vps.destroy()
        docker("volume", "rm", self.place, is_good=False)

    def shell(self, words):
        """As whoever makes the backups."""
        return self.vps.compose("exec", "-T", "backup", "bash", "-c", words)

    def good(self):
        return [one["short_id"] for one in self.vps.snapshots("good")]

    def newest_migration(self):
        return self.vps.sql("SELECT max(version) FROM _sqlx_migrations")

    def is_whole(self, *words):
        expect(self.vps.health() == "healthy", "the server runs")
        self.hand.snapshot()
        # That has only the newest messages of a channel.
        said = self.vps.sql("SELECT body FROM messages")
        for one in ("Sebelum masalah", *words):
            expect(one in said, f"{one!r} is there")
        expect(self.hand.file(self.file) == self.data, "the file is whole")


def people(vps):
    command = f"docker exec -i {vps.name('database')} psql -U inupm -d inupm"
    workspace, places, _ = asyncio.run(make_company(vps.address, command, 0, 5))
    hand, *others = [Hand(vps.address, workspace, token) for token in places]
    # Everyone is in the first channel.
    hand.room, hand.others = next(iter(places.values()))[0], others
    return hand


def installed(it):
    """An `.env` that was written on Windows, with a password of every sign, and
    values that look right and are not."""
    vps = it.vps
    vps.run("init")
    path = vps.deploy / ".env"
    vps.fill_in(INUPM_DB_PASSWORD=PASSWORD)
    right = path.read_bytes().replace(b"\n", b"\r\n")
    path.write_bytes(b"\xef\xbb\xbf" + right)
    vps.run("start", most=3600)
    until(it.good, "the first backup", 120)
    for name, line, says in (
        ("INUPM_DOMAIN", "https://inupm.test", "INUPM_DOMAIN is no domain"),
        ("INUPM_DOMAIN", "inupm.test/", "INUPM_DOMAIN is no domain"),
        ("RESTIC_PASSWORD", "pa$word", "RESTIC_PASSWORD in .env holds a $"),
        ("INUPM_SMTP_URL", '"smtp://a:$b@127.0.0.1"', "INUPM_SMTP_URL in .env holds a $"),
    ):
        path.write_bytes(right + f"{name}={line}\r\n".encode())
        said = vps.fails("start", says=says)
        expect("$b@" not in said and "pa$" not in said, "the value is not repeated")
    path.write_bytes(right)
    # Left in the shell from working with restic by hand.
    code, said = vps.end(vps.begin("start", more={
        "RESTIC_PASSWORD": "another", "RESTIC_REPOSITORY": "/place/another"}))
    expect(code == 0 and "WILL FAIL" not in said, said[-900:])
    expect(it.shell("echo $RESTIC_REPOSITORY") == "/place/repo", "what is in .env counts")
    it.hand = people(vps)
    it.data = secrets.token_bytes(20_000_000)
    it.file = it.hand.send(it.hand.room, "Sebelum masalah", it.data)
    vps.run("backup")
    it.is_whole()


def new_secret(it):
    """Another INUPM_SECRET signs nobody out."""
    path = it.vps.deploy / ".env"
    right = path.read_text()
    it.vps.set(INUPM_SECRET=secrets.token_hex(32))
    it.vps.run("start")
    it.is_whole()
    path.write_text(right)
    it.vps.run("start")


def second_vps(it):
    """A new VPS with the old `.env` that is started instead of restored, and the old
    one that comes back later: neither hides the backups of the other."""
    old, before = it.vps, it.good()
    for kind in ("server", "backup"):
        docker("tag", f"{old.project}-{kind}", f"{it.name}-2-{kind}")
    new = Vps(it.folder / "vps-2", f"{it.name}-2", it.place)
    it.all.append(new)
    (new.deploy / ".env").write_bytes((old.deploy / ".env").read_bytes())
    new.run("start")
    until(lambda: REFUSED in new.run("status"), "it to refuse", 60)
    expect(it.good() == before, "nothing was stored by the empty one")
    new.run("restore", answer="restore")
    hand = Hand(new.address, it.hand.workspace, it.hand.token)
    expect(hand.file(it.file) == it.data, "the data is on the new one")
    new.run("backup")
    old.fails("backup", says=REFUSED)
    expect(REFUSED in old.run("status"), "and the status says it")
    new.destroy()
    # The old one goes on at a place of its own, and begins there by itself.
    old.set(RESTIC_REPOSITORY="/place/second")
    expect("NONE YET" in old.run("start"), "what is at another place does not count")
    until(it.good, "a backup at the new place", 90)
    it.is_whole()


def wrong_clock(it):
    """Backups and notes from a time when the clock was years ahead or behind."""
    vps = it.vps
    note = "/backup/state/good"
    # Not beside a backup that is about to write it.
    it.shell(f"flock /backup/lock sed -i 's/^[0-9]*/4000000000/' {note}")
    expect("NONE YET" in vps.run("status"), "a note from the future says nothing")
    before = it.good()
    vps.compose("restart", "backup")
    until(lambda: len(it.good()) > len(before), "a new one in spite of the note", 90)
    it.shell('flock /backup/lock restic -q backup --host "inupm-$(cat /backup/state/me)" --tag good'
             " --time '2040-01-01 00:00:00' /etc/hostname")
    vps.run("backup")
    # That of 2040 is the last of the list.
    newest = it.good()[-2]
    said = vps.fails("restore", answer="no", says="nothing was changed")
    expect(f"the backup {newest} " in said, f"the newest one is {newest}: {said[-500:]}")
    said = vps.compose("exec", "-T", "backup", "bash", "-c", """
        cat > /tmp/clock.sh << 'END'
        timeout() {
            case " $* " in
                *" backup --host "*) command timeout "$@" --time '2001-01-01 00:00:00' ;;
                *) command timeout "$@" ;;
            esac
        }
END
        BASH_ENV=/tmp/clock.sh INUPM_BACKUP_MONTHS=1 INUPM_BACKUP_WEEKS=1 INUPM_BACKUP_DAYS=1 backup now
        """, is_good=False)
    expect("the clock of this VPS is wrong" in said, said)
    expect("NONE YET" in vps.run("status"), "one that was removed again does not count")
    expect(newest in it.good(), "and the true ones stay")
    vps.run("backup")


def damaged_place(it):
    """Parts of the stored backups are gone. No backup counts there, and a restore
    changes nothing."""
    vps = it.vps
    it.shell("cp -r /place/second /place/saved")
    for name, damage, words in (
        ("a pack", "rm -f $(find data -type f -size +1M | head -n 1)", "gone or damaged"),
        ("the index", "rm -f index/*", "does not count"),
        ("the configuration", "rm -f config", "though backups were there before"),
        ("the keys", "rm -f keys/*", "is not the password of the backups"),
    ):
        it.shell(f"cd /place/second && chmod -R u+w . && {damage}")
        vps.fails("backup", says=words)
        expect("FAILED" in vps.run("status"), f"the status knows about {name}")
        if name == "a pack":
            vps.fails("check-backup", says="is damaged")
            # Refused before or after the question, by what was in the pack.
            vps.fails("restore", answer="restore", says=[])
        it.is_whole()
        it.shell("chmod -R u+w /place/second; rm -rf /place/second;"
                 " cp -r /place/saved /place/second")
    # What the guide says: begin anew in another folder.
    it.shell("rm -rf /place/second/data/*")
    vps.set(RESTIC_REPOSITORY="/place/third")
    vps.run("start")
    until(it.good, "a new and whole one", 90)
    vps.run("check-backup")


def new_caddyfile(it):
    """What an update brings for Caddy comes into effect."""
    path = it.vps.deploy / "Caddyfile"
    right = path.read_text()
    # A new file in place of the old one, as git does it.
    changed = path.with_name("Caddyfile.new")
    changed.write_text(right.replace("max-age=31536000", "max-age=1"))
    changed.replace(path)
    it.vps.run("start")

    def policy():
        try:
            return urlopen(it.vps.address, timeout=10).headers["strict-transport-security"]
        except HTTPError as error:
            return error.headers["strict-transport-security"]
    expect(policy() == "max-age=1", "the new one counts")
    path.write_text(right)
    it.vps.run("start")


def two_at_once(it):
    """A restore while a backup is made stops nothing."""
    lock = held(it, "keywords")
    backup = it.vps.begin("backup")
    until(lambda: dumping(it), "the dump")
    it.vps.fails("restore", answer="restore", says="a backup is at work")
    expect(it.vps.health() == "healthy", "the server was not stopped for it")
    let_go(lock)
    expect(it.vps.end(backup)[0] == 0, "and the backup is good")
    it.is_whole()


def cancelled_meanwhile(it):
    """An upload that is cancelled right after the dump is no loss, and nobody is
    alarmed. A file of a message that is gone from the disk is one."""
    vps, hand = it.vps, it.hand
    file = upload(hand)
    lock = held(it, "keywords")
    backup = vps.begin("backup")
    until(lambda: dumping(it), "the dump")
    hand.ask("DELETE", f"files/{file}/upload")
    let_go(lock)
    expect(vps.end(backup)[0] == 0, "the backup is good")
    said = vps.run("restore", answer="restore")
    expect("WARNING" not in said, f"nothing is missing: {said[-800:]}")
    it.is_whole()
    vps.run("restore", "undo", answer="undo")

    part = vps.sql(f"SELECT blob FROM file_parts WHERE file_id = {it.file} AND number = 0")
    move = ("run", "--rm", "--network", "none", "-v", f"{vps.project}_files:/files",
            "--entrypoint", "mv", f"{vps.project}-backup")
    docker(*move, f"/files/now/{part}", "/files/away")
    expect("WARNING: 1 parts" in vps.run("backup"), "the backup tells")
    expect("1 parts are GONE" in vps.run("status"), "and the status")
    docker(*move, "/files/away", f"/files/now/{part}")
    vps.run("backup")
    expect("GONE" not in vps.run("status"), "all is there again")


def upload(who):
    """A small file that no message has yet."""
    file, part = content(), secrets.token_bytes(200_000)
    who.ask("POST", "files", {"id": file, "name": "batal.bin", "size": len(part),
                              "purpose": "message"})
    who.ask("PUT", f"files/{file}/parts/0", part,
            {"inupm-part-sha256": hashlib.sha256(part).hexdigest()})
    return file


def busy(it):
    """A backup while files come, are cancelled, and are cleaned away, and tasks
    change. After the restore every row has its bytes."""
    vps, hand = it.vps, it.hand
    over, sent, wrong = threading.Event(), {}, []

    def send(who):
        data = secrets.token_bytes(300_000)
        sent[who.send(hand.room, f"Berkas {len(sent)}", data)] = data

    def cancel(who):
        who.ask("DELETE", f"files/{upload(who)}/upload")

    def go_on(work, *words):
        while not over.is_set():
            try:
                work(*words)
            except Exception as error:  # noqa: BLE001
                # Too many files at once. The application waits as well.
                if " 429" not in str(error):
                    wrong.append(error)
                    return
                time.sleep(1)

    def clean():
        # As the hourly cleaning does with what nobody has needed for a day.
        vps.sql("DELETE FROM files f WHERE made_at < now() - interval '3 s' AND NOT EXISTS"
                " (SELECT 1 FROM message_files m WHERE m.file_id = f.id)")
        gone = vps.sql("DELETE FROM blobs b WHERE made_at < now() - interval '3 s' AND NOT EXISTS"
                       " (SELECT 1 FROM file_parts p WHERE p.blob = b.name) RETURNING name")
        if gone:
            docker("exec", holder, "bash", "-c", f"cd /files/now && rm -f {' '.join(gone.split())}")

    holder = f"{it.name}-holder"
    docker("run", "-d", "--name", holder, "--network", "none", "-v", f"{vps.project}_files:/files",
           "--entrypoint", "sleep", f"{vps.project}-backup", "infinity")
    first, second, third, *_ = hand.others
    works = ((send, first), (send, second), (cancel, third), (clean,))
    threads = [threading.Thread(target=go_on, args=one) for one in works]
    for one in threads:
        one.start()
    try:
        until(lambda: len(sent) > 5 or wrong, "some files")
        vps.run("backup")
        during = len(sent)
    finally:
        over.set()
    for one in threads:
        one.join()
    docker("rm", "-f", holder)
    expect(not wrong, f"everything was taken: {wrong}")
    said = vps.run("restore", answer="restore")
    expect("WARNING" not in said, f"no part is missing: {said[-800:]}")
    it.is_whole()
    rows = vps.sql("SELECT f.id, count(*), min(p.hash::text) FROM files f JOIN file_parts p"
                   " ON p.file_id = f.id JOIN message_files m ON m.file_id = f.id"
                   " GROUP BY f.id").split("\n")
    came = 0
    for row in rows:
        file = int(row.split("|")[0])
        if file in sent:
            came += 1
            expect(hand.file(file) == sent[file], "the same bytes")
    print(f"  {during} files were sent until its end, {came} of them are in it", flush=True)
    expect(came > 5, "those from before it are there")
    vps.run("restore", "done", answer="remove")


def cut_off_update(it):
    """An update that fails or is killed before the new version starts leaves the old
    one, also for the next start. Only a backup from before it leads across."""
    vps = it.vps
    old = it.newest_migration()
    path = vps.folder / "backend/migrations/9000_only_for_the_test.sql"
    path.write_text(MIGRATION)
    vps.compose("build", most=3600)
    it.file_of_new = vps.folder / "new.tar"
    docker("save", f"{vps.project}-server", f"{vps.project}-backup", "-o", str(it.file_of_new),
           most=300)
    path.unlink()
    said = vps.run("start")
    expect("never started" in said and it.newest_migration() == old, "a build alone is no update")

    it.shell("mv /place/repo /place/away")
    # The new version also has something new for the database.
    compose = vps.deploy / "compose.yml"
    right = compose.read_text()
    compose.write_text(right.replace("max_connections=40", "max_connections=41"))
    runs = docker("inspect", "-f", "{{.Id}}", vps.name("database"))
    vps.fails("update", str(it.file_of_new), says="without a backup there is no update")
    expect(docker("inspect", "-f", "{{.Id}}", vps.name("database")) == runs,
           "nothing was replaced before the backup")
    compose.write_text(right)
    vps.run("start")
    expect(it.newest_migration() == old, "the next start is no update")
    it.shell("mv /place/away /place/repo")

    for moment in ("Storing the dump", "is good"):
        update = vps.begin("update", str(it.file_of_new))
        until(lambda: moment in "".join(update.said), moment, 120)
        os.killpg(update.pid, signal.SIGKILL)
        vps.end(update)
        vps.run("start")
        # Close to the end it may have been through already.
        if it.newest_migration() != old:
            vps.run("back", answer="back")
            vps.run("restore", "done", answer="remove")
        expect(it.newest_migration() == old, "the old one runs")
        it.is_whole()


def there_and_back(it):
    """Back across a new migration: not while the place is away, and then as often as
    one likes. A restore of an older backup into the new version works, one of a newer
    backup into the old version is refused."""
    vps, old = it.vps, it.newest_migration()
    vps.run("update", str(it.file_of_new))
    expect(it.newest_migration() == "9000", "the new version runs")
    it.hand.send(it.hand.room, "Dengan versi baru")
    # So much later that only the rule for updates keeps that backup.
    vps.run("backup")
    newer = it.good()[-1]

    # The place goes away between the question and the fetching.
    back = vps.begin("back", answer="back")
    until(lambda: "Stopping" in "".join(back.said), "the server to stop", 120)
    docker("run", "--rm", "--network", "none", "-v", f"{it.place}:/place", "--entrypoint", "mv",
           f"{vps.project}-backup:installed", "/place/repo", "/place/away")
    code, said = vps.end(back)
    expect(code != 0 and "the data is as it was" in said, said[-900:])
    expect(it.newest_migration() == "9000", "the new version goes on")
    it.is_whole("Dengan versi baru")
    it.shell("mv /place/away /place/repo")

    vps.run("back", answer="back")
    expect(it.newest_migration() == old, "the old version runs")
    it.is_whole()
    vps.fails("back", says="no update that can be taken back")
    vps.run("restore", "undo", answer="undo")
    expect(it.newest_migration() == "9000", "the data and its version are back")
    it.is_whole("Dengan versi baru")
    vps.run("back", answer="back")
    vps.run("restore", "done", answer="remove")
    vps.fails("restore", newer, says="made by a newer version of inupm")
    older = it.good()[-1]
    vps.run("update", str(it.file_of_new))
    vps.run("restore", older, answer="restore")
    expect(it.newest_migration() == "9000", "the older data was brought up to date")
    it.is_whole()
    vps.run("restore", "done", answer="remove")


def cut_off_anywhere(it):
    """The terminal is lost at each step of an update, of the way back, and of its
    undoing. The next start brings up a version and data that fit, and nothing that
    was written is lost."""
    vps = it.vps
    old = vps.sql("SELECT max(version) FROM _sqlx_migrations WHERE version < 9000")
    # Ends ./inupm before a command that begins like this.
    (vps.folder / "cut.sh").write_text(
        "set -T\ntrap 'case $BASH_COMMAND in \"$CUT_AT\"*) echo CUT; kill -9 $$ ;; esac' DEBUG\n")

    def cut(moment, *words, answer=""):
        running = vps.begin(*words, answer=answer, more={
            "BASH_ENV": str(vps.folder / "cut.sh"), "CUT_AT": moment})
        _, said = vps.end(running)
        expect("CUT" in said, f"{words[0]} was ended before {moment!r}: {said[-600:]}")
        vps.run("start")
        it.is_whole()

    def is_aside():
        return "aside" in vps.run("status")

    up = "dc up -d --wait --wait-timeout 1900"
    for moment in ("docker tag \"$server:$1", "echo \"$before", "version latest installed",
                   "tool turn", up):
        if it.newest_migration() == "9000":
            vps.run("back", answer="back")
            vps.run("restore", "done", answer="remove")
        cut(moment, "update", str(it.file_of_new))
    if it.newest_migration() == old:
        vps.run("update", str(it.file_of_new))
    it.hand.send(it.hand.room, "Tidak boleh hilang")

    def as_it_was():
        """All the ways lead back to what was written with the new version."""
        if is_aside():
            vps.run("restore", "undo", answer="undo")
        expect(it.newest_migration() == "9000", "the present data")
        it.is_whole("Tidak boleh hilang")

    for moment in ("tool fetch", "version installed undone", "version \"$2\"",
                   "version installed latest", "tool turn", up):
        cut(moment, "back", answer="back")
        as_it_was()
    for moment in ("version \"$version\"", "tool undo", "tool turn", up):
        vps.run("back", answer="back")
        cut(moment, "restore", "undo", answer="undo")
        as_it_was()


def reboot(it):
    """The VPS restarts beside running people, and in the middle of a restore."""
    vps = it.vps
    names = [vps.name(one) for one in ("server", "caddy", "database", "backup")]
    docker("kill", *names)
    # Docker starts everything at once, in any order.
    docker("start", *names)
    until(lambda: vps.health() == "healthy", "the server to come back", 120)
    it.is_whole()
    # The restart may have cut off a backup, which then begins again.
    until(lambda: "NONE" not in vps.run("status"), "a backup", 90)
    it.shell("flock /backup/lock true")
    restore = vps.begin("restore", answer="restore")
    until(lambda: "Getting the files" in "".join(restore.said), "the middle", 120)
    os.killpg(restore.pid, signal.SIGKILL)
    left = docker("ps", "-q", "--filter", f"label=com.docker.compose.project={vps.project}")
    docker("kill", *left.split(), is_good=False)
    vps.end(restore)
    vps.run("start")
    it.is_whole()
    expect("aside" not in vps.run("status"), "nothing was changed")
    # Somebody repairs what kept the server from starting, while Docker waits
    # longer and longer before each new try.
    folder = ("run", "--rm", "--network", "none", "-v", f"{vps.project}_files:/files",
              "--entrypoint", "chmod", f"{vps.project}-backup")
    docker(*folder, "755", "/files/now")
    docker("restart", vps.name("server"))
    until(lambda: int(docker("inspect", "-f", "{{.RestartCount}}", vps.name("server"))) > 3,
          "some tries", 60)
    docker(*folder, "700", "/files/now")
    vps.run("start")
    it.is_whole()


def killed_anywhere(it):
    """Killed before each command of a backup, a restore, its undo, and its end."""
    vps = it.vps
    vps.compose("stop", "server", "backup")
    said = vps.compose("run", "--rm", "--no-deps", "-T", "-e", "RESTIC_REPOSITORY=/place/kills",
                       "--entrypoint", "bash", "restore", "-c", KILLS.read_text(),
                       is_good=False, most=1500)
    print("\n".join(line for line in said.split("\n") if ", killed before command" in line),
          flush=True)
    expect("WRONG" not in said and "fetch" in said, said[-3000:])
    vps.run("start")
    it.is_whole()


HARM = (installed, new_secret, second_vps, wrong_clock, damaged_place, new_caddyfile,
        two_at_once, cancelled_meanwhile, busy, reboot, killed_anywhere)
UPDATES = (installed, cut_off_update, there_and_back, cut_off_anywhere)


def harm(folder, name, scenes=HARM):
    it = Harm(folder, name)
    try:
        for scene in scenes:
            begun = time.monotonic()
            print(f"{folder.name}: {' '.join(scene.__doc__.split())}", flush=True)
            scene(it)
            print(f"  ({time.monotonic() - begun:.0f} s)", flush=True)
    finally:
        it.close()
