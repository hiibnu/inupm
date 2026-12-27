"""What goes wrong on a VPS: each time clear words, and nothing is lost."""

import asyncio
import json
import os
import secrets
import signal
import socket
import subprocess
import time
import urllib.request

from deploy_stage import HELPER, Hand, Vps, docker, expect, make_place, until
from load import make_company

# Disks that are full soon. Whatever is in them is gone when nobody holds them.
SMALL = """\
  files: { driver: local, driver_opts: { type: tmpfs, device: tmpfs, o: "size=1500m,uid=10001,gid=10001,mode=700" } }
  backup: { driver: local, driver_opts: { type: tmpfs, device: tmpfs, o: "size=1500m,uid=10001,gid=10001,mode=700" } }
"""


class Trouble:
    def __init__(self, folder, name):
        self.place, self.holder = f"{name}-place", f"{name}-holder"
        make_place(self.place)
        self.vps = Vps(folder / "vps", name, self.place, more=SMALL)

    def close(self):
        docker("rm", "-f", self.holder, is_good=False)
        self.vps.destroy()
        docker("volume", "rm", self.place, is_good=False)

    def shell(self, words):
        """As root, in the disks."""
        return docker("exec", self.holder, "bash", "-c", words)

    def fill(self, disk):
        self.shell(f"cat /dev/zero > /{disk}/full 2> /dev/null; true")

    def is_whole(self):
        """The server runs, and has what was written, to the last byte."""
        expect(self.vps.health() == "healthy", "the server runs")
        said = json.dumps(self.hand.snapshot())
        expect("Sebelum masalah" in said, "the message is there")
        expect(self.hand.file(self.file) == self.data, "the file is whole")

    def good(self):
        return [it["short_id"] for it in self.vps.snapshots("good")]


def running(vps, service):
    """The containers that `./inupm` runs beside the others."""
    return docker("ps", "-q", "--filter", f"label=com.docker.compose.project={vps.project}",
                  "--filter", f"label=com.docker.compose.service={service}",
                  "--filter", "label=com.docker.compose.oneoff=True").split()


def listener(port):
    try:
        return socket.create_server(("127.0.0.1", port))
    except OSError:
        return None


def said(process, words, most=120):
    until(lambda: words in "".join(process.said) or process.poll() is not None, repr(words), most)
    expect(words in "".join(process.said), f"it says {words!r}: {''.join(process.said)[-800:]}")


def installed(it):
    """An installation with a message and a file. Its disks are small."""
    vps = it.vps
    vps.run("init")
    # The small disks have less than the 2 GiB that usually stay free.
    vps.fill_in(INUPM_BACKUP_AT="03:00", INUPM_FILES_KEEP_FREE_GB="0")
    vps.run("start", most=3600)
    docker("run", "-d", "--name", it.holder, "--network", "none", "-v", f"{vps.project}_files:/files",
           "-v", f"{vps.project}_backup:/backup", "--entrypoint", "sleep", HELPER, "infinity")
    until(it.good, "the first backup", 120)
    command = f"docker exec -i {vps.name('database')} psql -U inupm -d inupm"
    workspace, places, _ = asyncio.run(make_company(vps.address, command, 0, 5))
    token, rooms = next(iter(places.items()))
    it.hand = Hand(vps.address, workspace, token)
    # Enough that storing and getting it takes a moment.
    it.data = secrets.token_bytes(120_000_000)
    it.room = rooms[0]
    it.file = it.hand.send(it.room, "Sebelum masalah", it.data)
    vps.run("backup")
    it.is_whole()


def wrong_settings(it):
    """Values of `.env` that are missing or make no sense, and a port in use."""
    vps = it.vps
    right = (vps.deploy / ".env").read_text()
    for name, value, says in (
        ("INUPM_DOMAIN", "", "write your domain into .env"),
        ("INUPM_SECRET", "", 'make one with "openssl rand -hex 32"'),
        ("INUPM_SECRET", "geheim", "INUPM_SECRET is not 32 random bytes"),
        ("INUPM_SMTP_URL", "", "write the mail server into .env"),
        ("INUPM_SMTP_URL", "smtp://mail.example", "INUPM_SMTP_URL makes no sense"),
        ("INUPM_MAIL_FROM", "seseorang", "INUPM_MAIL_FROM makes no sense"),
        ("INUPM_ADMIN_MAIL", "seseorang", "INUPM_ADMIN_MAIL makes no sense"),
        ("INUPM_BACKUP_AT", "25:00", "INUPM_BACKUP_AT is no time such as 03:00"),
        ("INUPM_BACKUP_DAYS", "many", "INUPM_BACKUP_DAYS is no number"),
        ("INUPM_TIMEZONE", "Asia/Bukan", "INUPM_TIMEZONE"),
        ("INUPM_FILES_QUOTA_GB", "10 GB", "INUPM_FILES_QUOTA_GB makes no sense"),
        ("INUPM_DB_PASSWORD", "seseorang", "INUPM_DB_PASSWORD in .env was changed"),
    ):
        vps.set(**{name: value})
        words = vps.fails("start", says=says)
        expect(value not in ("geheim", "seseorang") or value not in words, "it is not repeated")
        # What ran before goes on.
        it.is_whole()
        (vps.deploy / ".env").write_text(right)
    vps.run("start")
    it.is_whole()
    vps.compose("stop", "caddy")
    # Docker lets go of the port a moment later.
    with until(lambda: listener(vps.doors["http"]), "the port"):
        vps.fails("start", says="a port is in use")
    vps.run("start")
    it.is_whole()


def wrong_place(it):
    """A wrong password for the backups, and places that cannot be reached."""
    vps, before = it.vps, it.good()
    right = (vps.deploy / ".env").read_text()
    for values, says in (
        ({"RESTIC_PASSWORD": "wrong"}, "RESTIC_PASSWORD is not the password"),
        ({"RESTIC_REPOSITORY": "s3:http://127.0.0.1:9/a/b", "AWS_ACCESS_KEY_ID": "a",
          "AWS_SECRET_ACCESS_KEY": "b"}, "cannot be reached"),
        ({"RESTIC_REPOSITORY": "sftp:it@127.0.0.1:/a"}, "cannot be reached"),
        ({"RESTIC_REPOSITORY": "/place/nothing/here"}, "there are no backups at the place"),
    ):
        vps.set(**values)
        command = ("restore",) if "/place/nothing/here" in values.values() else ("backup",)
        vps.fails(*command, says=says, most=1200)
        (vps.deploy / ".env").write_text(right)
    expect(it.good() == before, "no new one counts")
    it.is_whole()


def held(it, table):
    """Whatever needs this table waits until `let_go`."""
    lock = subprocess.Popen(
        ["docker", "exec", "-i", it.vps.name("database"), "psql", "-U", "inupm", "-d", "inupm",
         "-qAt"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    # Everyone still has to get in.
    mode = "EXCLUSIVE" if table == "pg_database" else "ACCESS EXCLUSIVE"
    lock.stdin.write(f"BEGIN; LOCK TABLE {table} IN {mode} MODE; SELECT 'held';\n")
    lock.stdin.flush()
    expect(lock.stdout.readline().strip() == "held", "the table is locked")
    return lock


def let_go(lock):
    lock.stdin.close()
    lock.wait(20)


def dumping(it):
    return it.vps.sql("SELECT count(*) FROM pg_stat_activity WHERE application_name = 'pg_dump'"
                      " AND wait_event_type = 'Lock'") == "1"


def full_disk_at_a_dump(it):
    """The disk gets full while the database is dumped, or was full before."""
    vps, before = it.vps, it.good()
    lock = held(it, "keywords")
    backup = vps.begin("backup")
    until(lambda: dumping(it), "the dump")
    it.fill("backup")
    let_go(lock)
    code, words = vps.end(backup)
    expect(code != 0 and "the database could not be dumped, so nothing was stored" in words, words)
    vps.fails("backup", says="the disk is too full for a dump")
    it.shell("rm /backup/full")
    expect(it.good() == before, "nothing counts")
    vps.run("backup")
    expect(len(it.good()) == len(before) + 1, "and the next one is good")
    it.is_whole()


def killed_at_a_backup(it):
    """The backup is killed while it dumps and while it stores."""
    vps, before = it.vps, it.good()
    lock = held(it, "keywords")
    backup = vps.begin("backup")
    until(lambda: dumping(it), "the dump")
    docker("kill", *running(vps, "backup"))
    expect(vps.end(backup)[0] != 0, "it did not work")
    let_go(lock)
    expect(it.good() == before, "nothing counts")
    # New bytes, so that there is something to store.
    it.hand.send(it.room, "Lebih banyak", secrets.token_bytes(60_000_000))
    backup = vps.begin("backup")
    said(backup, "Storing the dump and the files")
    look = "ls /place/repo/locks/* 2> /dev/null"
    vps.compose("exec", "-T", "backup", "bash", "-c", f"until {look}; do sleep 0.02; done", most=30)
    docker("kill", *running(vps, "backup"))
    expect(vps.end(backup)[0] != 0, "it did not work")
    expect(it.good() == before, "nothing counts")
    expect(vps.compose("exec", "-T", "backup", "bash", "-c", look), "its lock is still there")
    # The lock that it left is in the way of nobody.
    vps.run("backups")
    vps.run("backup")
    before = it.good()
    # Two at once: the second waits, and both are good.
    lock = held(it, "keywords")
    one = vps.begin("backup")
    until(lambda: dumping(it), "the dump")
    two = vps.begin("backup")
    said(two, "Waiting for its end")
    let_go(lock)
    for each in (one, two):
        code, words = vps.end(each)
        expect(code == 0, f"both are good: {words[-600:]}")
    expect(len(it.good()) == len(before) + 2, "two more")
    expect(not vps.snapshots("new"), "and nothing half is left")
    vps.restic("check", "--read-data")
    it.is_whole()


def without_a_database(it):
    """The database hangs, and then it is gone. The server says so and comes back."""
    vps = it.vps
    docker("pause", vps.name("database"))
    vps.fails("backup", says="the database does not answer")
    until(lambda: vps.health() == "unhealthy", "the server to notice", 180)
    docker("unpause", vps.name("database"))
    until(lambda: vps.health() == "healthy", "the server to come back", 90)
    it.is_whole()
    vps.compose("stop", "database")
    vps.fails("backup", says="the database does not answer")
    vps.run("start")
    it.is_whole()


def broken_restores(it):
    """A restore that is refused, finds a full disk, or is killed. The data stays."""
    vps = it.vps
    vps.fails("restore", "00000000", says="no good backup with the ID 00000000")
    vps.fails("restore", answer="yes", says="nothing was changed")
    # As a newer program would leave it.
    vps.sql("INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)"
            " VALUES (9999, 'newer', true, '', 0)")
    vps.run("backup")
    newer = it.good()[-1]
    vps.sql("DELETE FROM _sqlx_migrations WHERE version = 9999")
    vps.fails("restore", newer, says="made by a newer version of inupm")
    it.is_whole()
    vps.run("backup")

    restore = vps.begin("restore", answer="restore")
    # The room was looked at before the server is stopped.
    said(restore, "Stopping")
    it.fill("files")
    code, words = vps.end(restore)
    expect(code != 0 and "the data is as it was" in words, words[-1500:])
    # On a disk without any room the server does not start, and says that.
    it.shell("rm /files/full")
    vps.run("start")
    it.is_whole()
    it.shell("cat /dev/zero | head -c 600M > /files/full")
    vps.fails("restore", says="the disk is too full")
    it.shell("rm /files/full")

    for moment in ("Getting the files", "Getting the database"):
        restore = vps.begin("restore", answer="restore")
        said(restore, "Getting the files")
        if moment == "Getting the database":
            # It would be over too soon to be hit.
            lock = held(it, "pg_database")
            said(restore, moment)
            docker("kill", *running(vps, "restore"))
            let_go(lock)
        else:
            docker("kill", *running(vps, "restore"))
        code, words = vps.end(restore)
        expect(code != 0 and "the data is as it was" in words, words[-1500:])
        it.is_whole()

    # The terminal is closed in the middle of it.
    restore = vps.begin("restore", answer="restore")
    said(restore, "Getting the files")
    lock = held(it, "pg_database")
    os.killpg(restore.pid, signal.SIGKILL)
    vps.end(restore)
    expect(running(vps, "restore"), "the container goes on alone")
    let_go(lock)
    vps.run("start")
    expect(not running(vps, "restore"), "and is ended before anything else")
    it.is_whole()
    expect(it.shell("ls /files") == "now", "nothing is left of it")
    vps.run("start")
    it.is_whole()


def restored(it):
    """After all of that a restore works, and can be taken back and done again."""
    vps = it.vps
    it.hand.send(it.room, "Setelah cadangan")
    vps.run("restore", answer="restore")
    it.is_whole()
    expect("Setelah cadangan" not in json.dumps(it.hand.snapshot()), "from before it")
    vps.fails("restore", says="is still here")
    vps.run("restore", "undo", answer="undo")
    it.is_whole()
    expect("Setelah cadangan" in json.dumps(it.hand.snapshot()), "the data from before")
    vps.run("restore", answer="restore")
    vps.run("restore", "done", answer="remove")
    it.is_whole()
    expect(it.shell("ls /files") == "now", "nothing is left of the old files")


def telling(it):
    """A daily backup that fails is told by one mail and by the status, also when a
    full disk swallows every note."""
    vps = it.vps
    right = (vps.deploy / ".env").read_text()

    def mails():
        address = f"http://127.0.0.1:{vps.doors['backup_mail']}/api/v1/messages"
        with urllib.request.urlopen(address, timeout=10) as answer:
            return [one["Subject"] for one in json.load(answer)["messages"]]

    vps.set(RESTIC_PASSWORD="wrong")
    vps.run("start")
    vps.mailboxes()
    # As if the last one were long ago. The next look is within a minute.
    it.shell("sed -i 's/^[0-9]*/1/' /backup/state/good")
    until(mails, "the mail", 100)
    expect(mails() == ["inupm: NO BACKUP of inupm.test"], mails())
    words = vps.run("status")
    expect("TOO OLD" in words and "FAILED: RESTIC_PASSWORD is not the password" in words, words)
    (vps.deploy / ".env").write_text(right)
    vps.run("start")
    until(lambda: "FAILED" not in (words := vps.run("status")) and "TOO OLD" not in words,
          "the next one to be good", 100)
    # Or it would wait for an hour since that one.
    vps.compose("restart", "backup")
    vps.mailboxes()
    it.shell("rm -f /backup/state/told; sed -i 's/^[0-9]*/1/' /backup/state/good")
    it.fill("backup")
    until(mails, "the mail", 100)
    expect("too full" in vps.run("logs", "backup"), "the log says why")
    # The loop goes on, and does not begin anew with another mail.
    time.sleep(65)
    expect(len(mails()) == 1, "one mail")
    expect(docker("inspect", "-f", "{{.RestartCount}}", vps.name("backup")) == "0",
           "and the container goes on")
    it.shell("rm /backup/full")
    vps.run("backup")
    expect("FAILED" not in vps.run("status"), "and all is well")


def old_backups(it):
    """Backups of more than a year: what stays is what the settings say."""
    vps = it.vps
    days = [*range(1, 40), *range(45, 420, 15)]
    script = "".join(
        f"restic --quiet backup --host inupm --tag good --time '{day}' /etc/hostname\n"
        for day in (time.strftime("%Y-%m-%d 03:00:00", time.localtime(time.time() - it * 86400))
                    for it in days))
    vps.compose("exec", "-T", "backup", "bash", "-ec", script, most=600)
    vps.run("backup")
    now = time.time()
    ages = sorted((now - time.mktime(time.strptime(one["time"][:19], "%Y-%m-%dT%H:%M:%S"))) / 86400
                  for one in vps.snapshots("good"))
    older = [round(it) for it in ages if it > 2.5]
    print(f"  of {len(days)} old ones {len(older)} stay, of these days ago: {older}", flush=True)
    expect(10 <= len(older) <= 15 and 120 < older[-1] < 200, "some of each kind")


SCENES = (installed, wrong_settings, wrong_place, full_disk_at_a_dump, killed_at_a_backup,
          without_a_database, broken_restores, restored, telling, old_backups)


def trouble(folder, name):
    it = Trouble(folder, name)
    try:
        for scene in SCENES:
            print(f"trouble: {' '.join(scene.__doc__.split())}", flush=True)
            scene(it)
    finally:
        it.close()
