"""What the stages of `deploy.py` share: an installation like the one on a VPS,
and the ways to reach it, to break it, and to look inside."""

import hashlib
import json
import os
import re
import secrets
import shutil
import socket
import subprocess
import threading
import time
import urllib.error
import urllib.request

from load import content
from two_apps import BACKEND, expect

HELPER = "postgres:18.7@sha256:5bf055c7e002b432aea71501b03b09c53097f68e4456a87529efb48637fae579"
PART = 8 << 20
# What the server is built from, as `git clone` would bring it. Never `.env`.
SOURCES = (
    "client-desktop/Cargo.toml", "client-desktop/crates/protocol", "client-desktop/crates/domain",
    "backend/Cargo.toml", "backend/Cargo.lock", "backend/src", "backend/migrations",
    "backend/Dockerfile", "backend/Dockerfile.dockerignore", "backend/deploy",
)
OVERRIDE = """\
# For tests on one computer only.
services:
  server:
    build: {{ args: {{ JOBS: 4 }} }}
    # The page of the mailbox below.
    ports: ["127.0.0.1:{mail}:8025"]
    environment: {{ INUPM_PUBLIC_URL: "{address}" }}
  caddy:
    environment: {{ INUPM_DOMAIN: "{site}" }}
    ports: !override ["127.0.0.1:{http}:80", "127.0.0.1:{https}:443"]
  # What is told to applications has to be the port that is open.
  livekit:
    command: ["--rtc.tcp_port={media_tcp}", "--udp-port={media_udp}"]
    ports: !override
      - "127.0.0.1:{media_tcp}:{media_tcp}"
      - "127.0.0.1:{media_udp}:{media_udp}/udp"
  backup:
    build: {{ args: {{ JOBS: 4 }} }}
    volumes: ["place:/place"]
    ports: ["127.0.0.1:{backup_mail}:8025"]
    # Where ./inupm asks for the address of the domain. Nobody has this one.
    extra_hosts: ["inupm.test:192.0.2.7"]
  restore:
    volumes: ["place:/place"]
  # A mail server without TLS is only spoken to on the same computer, so each of
  # the two has a mailbox in its own network.
  mail-server: {{ image: axllent/mailpit, network_mode: "service:server" }}
  mail-backup: {{ image: axllent/mailpit, network_mode: "service:backup" }}
volumes:
  place: {{ external: true, name: {place} }}
"""


def docker(*words, most=120, is_good=True, give=None):
    done = subprocess.run(["docker", *words], capture_output=True, text=True, timeout=most,
                          input=give)
    if is_good and done.returncode != 0:
        raise RuntimeError(f"docker {words[0]} {words[1]}: {done.stderr.strip()[-600:]}")
    return done.stdout.strip()


def ports(count):
    """Free ones, all different."""
    probes = []
    for port in range(41000 + os.getpid() % 400 * 10, 48000):
        probe = socket.socket()
        try:
            probe.bind(("127.0.0.1", port))
        except OSError:
            probe.close()
            continue
        probes.append(probe)
        if len(probes) == count:
            break
    found = [it.getsockname()[1] for it in probes]
    for it in probes:
        it.close()
    return found


def make_place(name):
    """Where the backups go: it outlives every VPS of a stage."""
    docker("volume", "create", name)
    docker("run", "--rm", "--network", "none", "-v", f"{name}:/place", HELPER,
           "chown", "10001:10001", "/place")


class Vps:
    """A folder as on a VPS with everything that runs from it. The real one is
    never touched: name, ports, volumes, and `.env` are others."""

    def __init__(self, folder, project, place, doors=None, site="http://:80", more=""):
        self.folder, self.project, self.place = folder, project, place
        self.doors = doors or dict(zip(("http", "https", "mail", "backup_mail", "media_tcp", "media_udp"),
                                    ports(6)))
        self.address = f"http://127.0.0.1:{self.doors['http']}"
        for name in SOURCES:
            source, target = BACKEND.parent / name, folder / name
            target.parent.mkdir(parents=True, exist_ok=True)
            if source.is_dir():
                shutil.copytree(source, target, ignore=shutil.ignore_patterns(
                    ".env", ".env.new", ".lock", ".before-update", "ssh", "target", ".DS_Store"))
            else:
                shutil.copy2(source, target)
        self.deploy = folder / "backend/deploy"
        self.override = self.deploy / "test.yml"
        self.override.write_text(OVERRIDE.format(
            place=place, address=self.address, site=site, **self.doors) + more)
        self.log = open(folder / "inupm.log", "a")

    def env(self):
        return os.environ | {
            "COMPOSE_PROJECT_NAME": self.project,
            "COMPOSE_FILE": f"{self.deploy / 'compose.yml'}:{self.override}",
        }

    # The commands of the guide

    def begin(self, *words, answer="", more=None):
        """One command that goes on beside this script."""
        running = subprocess.Popen(
            [self.deploy / "inupm", *words], env=self.env() | (more or {}), stdin=subprocess.PIPE,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True)
        running.stdin.write(answer + "\n")
        running.stdin.close()
        running.said = []

        def read():
            for line in running.stdout:
                running.said.append(line)
                self.log.write(line)
                self.log.flush()
        running.reader = threading.Thread(target=read, daemon=True)
        running.reader.start()
        return running

    def end(self, running, most=900):
        code = running.wait(timeout=most)
        running.reader.join(10)
        return code, "".join(running.said)

    def run(self, *words, answer="", most=900):
        code, said = self.end(self.begin(*words, answer=answer), most)
        if code != 0:
            raise RuntimeError(f"./inupm {' '.join(words)} ended with {code}: {said[-1500:]}")
        return said

    def fails(self, *words, says, answer="", most=900):
        """A command that has to fail with clear words."""
        code, said = self.end(self.begin(*words, answer=answer), most)
        expect(code != 0, f"./inupm {' '.join(words)} has to fail: {said[-800:]}")
        for one in [says] if isinstance(says, str) else says:
            expect(one in said, f"./inupm {' '.join(words)} has to say {one!r}: {said[-1500:]}")
        return said

    def set(self, **values):
        """Lines of `.env`, as someone would write them there."""
        path = self.deploy / ".env"
        text = path.read_text()
        for name, value in values.items():
            text, count = re.subn(rf"(?m)^{name}=.*$", lambda _: f"{name}='{value}'", text)
            expect(count == 1, f"{name} stands once in .env")
        path.write_text(text)

    def secrets(self):
        text = (self.deploy / ".env").read_text()
        return [re.search(rf"(?m)^{name}='?([^'\n]+)", text)[1]
                for name in ("INUPM_SECRET", "INUPM_DB_PASSWORD", "RESTIC_PASSWORD",
                             "INUPM_LIVEKIT_SECRET")]

    def fill_in(self, **more):
        self.set(INUPM_DOMAIN="inupm.test", INUPM_SMTP_URL="smtp://127.0.0.1:1025",
                 INUPM_MAIL_FROM="inupm <hello@inupm.test>",
                 INUPM_ADMIN_MAIL="admin@inupm.test", RESTIC_REPOSITORY="/place/repo",
                 INUPM_MEDIA_ADDRESS="127.0.0.1", **more)

    # Looking inside

    def compose(self, *words, is_good=True, most=300, give=None):
        done = subprocess.run(["docker", "compose", *words], env=self.env(), cwd=self.deploy,
                              capture_output=True, text=True, timeout=most, input=give)
        if is_good and done.returncode != 0:
            raise RuntimeError(f"compose {' '.join(words)}: {done.stderr[-800:]}")
        return (done.stdout + ("" if is_good else done.stderr)).strip()

    def name(self, service):
        return f"{self.project}-{service}-1"

    def sql(self, words):
        return self.compose("exec", "-T", "database", "psql", "-U", "inupm", "-d", "inupm",
                            "-v", "ON_ERROR_STOP=1", "-XqAtc", words)

    def health(self, service="server"):
        return docker("inspect", "-f", "{{.State.Health.Status}}", self.name(service),
                      is_good=False)

    def restic(self, *words):
        return self.compose("exec", "-T", "backup", "restic", "--quiet", *words)

    def snapshots(self, tag=None):
        try:
            found = json.loads(self.restic("snapshots", "--no-lock", "--json") or "[]")
        except RuntimeError as error:
            if '"code":10' not in str(error):
                raise
            found = []  # the place is still empty
        return [it for it in found if tag is None or tag in it.get("tags", [])]

    def mailboxes(self):
        """Both end with the container whose network they share."""
        self.compose("up", "-d", "--no-deps", "--force-recreate", "mail-server", "mail-backup")
        for door in ("mail", "backup_mail"):
            address = f"http://127.0.0.1:{self.doors[door]}/api/v1/info"
            until(lambda: answers(address), "the mailbox")

    def destroy(self):
        """The VPS is gone, with all containers, volumes, and images."""
        self.compose("--profile", "*", "down", "-v", "--timeout", "5", "--remove-orphans",
                     is_good=False)
        docker("image", "rm", *(f"{self.project}-{part}:{tag}" for part in ("server", "backup")
                                for tag in ("latest", "installed", "previous", "undone", "works")),
               is_good=False)


def until(look, words, most=60):
    end = time.monotonic() + most
    while not (found := look()):
        if time.monotonic() > end:
            raise RuntimeError(f"waited in vain for {words}")
        time.sleep(0.1)
    return found


def answers(address):
    try:
        with urllib.request.urlopen(address, timeout=5) as answer:
            return answer.status == 200
    except OSError:
        return False


# Requests of someone who has a session


def ask(address, token, method, path, body=None, head=()):
    """The status and the bytes."""
    data = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
    request = urllib.request.Request(f"{address}/v1{path}", data, method=method, headers={
        "authorization": f"Bearer {token}", "inupm-protocol": "2",
        "content-type": "application/json", **dict(head)})
    try:
        with urllib.request.urlopen(request, timeout=60) as answer:
            return answer.status, answer.read()
    except urllib.error.HTTPError as error:
        return error.code, error.read()


class Hand:
    """One person without an application."""

    def __init__(self, address, workspace, token):
        self.address, self.workspace, self.token = address, workspace, token

    def ask(self, method, path, body=None, head=()):
        status, answer = ask(self.address, self.token, method,
                             f"/workspaces/{self.workspace}/{path}", body, head)
        if status != 200:
            raise RuntimeError(f"{method} {path.split('/')[0]} was answered with {status}: "
                               f"{answer[:200]!r}")
        return answer

    def snapshot(self):
        return json.loads(self.ask("GET", "snapshot"))

    def send(self, place, body, data=None):
        """A message, with a file if there are bytes for one. Returns its ID."""
        files = []
        if data is not None:
            files = [content()]
            self.ask("POST", "files", {"id": files[0], "name": "uji.bin", "size": len(data),
                                       "purpose": "message"})
            for nth in range(0, len(data), PART):
                part = data[nth:nth + PART]
                self.ask("PUT", f"files/{files[0]}/parts/{nth // PART}", part,
                         {"inupm-part-sha256": hashlib.sha256(part).hexdigest()})
        message = {"command": "send_message", "id": content(), "conversation": place,
                   "body": body, "files": files}
        answer = json.loads(self.ask("POST", "commands", {
            "id": secrets.token_hex(16), "commands": [message]}))
        expect("accepted" in json.dumps(answer), f"the message is taken: {answer}")
        return files[0] if files else message["id"]

    def file(self, id):
        return self.ask("GET", f"files/{id}")
