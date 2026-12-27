"""What others see of a VPS: which doors there are, who counts as a caller, slow
callers, HTTPS, and where secrets could be read."""

import asyncio
import json
import re
import secrets
import socket
import ssl
import subprocess
import threading
import time

from deploy_stage import Hand, Vps, docker, expect, make_place, until
from load import make_company

SITE = "inupm.localhost"
CADDY = "caddy:2.11.9@sha256:ba5419d52b77fc3e52d78418342ed27f009d9d36dbae790d12a5dfbbde1b4ab7"
MARK = "KataRahasia"
SLOW = 9000


class Outside:
    def __init__(self, folder, name):
        self.place = f"{name}-place"
        make_place(self.place)
        # Caddy makes certificates for such a name itself, and asks nobody.
        self.vps = Vps(folder / "vps", name, self.place, site=SITE)
        self.port = self.vps.doors["https"]

    def close(self):
        self.vps.destroy()
        docker("volume", "rm", self.place, is_good=False)

    def connect(self, most=30, context=None):
        plain = socket.create_connection(("127.0.0.1", self.port), timeout=most)
        return (context or self.tls).wrap_socket(plain, server_hostname=SITE)

    def request(self, method, path, body=b"", **head):
        """The status, the head, and the body, over HTTPS that is checked."""
        with self.connect() as line:
            line.sendall(plain_request(method, path, body, **head))
            answer = b"".join(iter(lambda: line.recv(65536), b""))
        top, _, rest = answer.partition(b"\r\n\r\n")
        return int(top.split()[1]), top.decode().lower(), rest

    def neighbour(self, words):
        """Someone with another address: a container beside Caddy."""
        address = docker("inspect", "-f", "{{range $k, $v := .NetworkSettings.Networks}}"
                                          "{{$v.IPAddress}}{{end}}", self.vps.name("caddy"))
        return subprocess.run(
            ["docker", "run", "--rm", "--network", f"{self.vps.project}_outside",
             "--add-host", f"{SITE}:{address}", "--entrypoint", "sh", CADDY, "-c", words],
            capture_output=True, text=True, timeout=180)


def plain_request(method, path, body=b"", **head):
    head = {"host": SITE, "inupm-protocol": "2", "content-type": "application/json",
            "content-length": len(body), "connection": "close",
            **{name.replace("_", "-"): value for name, value in head.items()}}
    return f"{method} {path} HTTP/1.1\r\n".encode() + b"".join(
        f"{name}: {value}\r\n".encode() for name, value in head.items()) + b"\r\n" + body


def installed(it):
    """An installation with HTTPS from the own authority of Caddy."""
    vps = it.vps
    vps.run("init")
    vps.fill_in()
    vps.run("start", most=3600)
    root = "/data/caddy/pki/authorities/local/root.crt"
    until(lambda: "BEGIN" in vps.compose("exec", "-T", "caddy", "cat", root, is_good=False),
          "the certificate")
    it.tls = ssl.create_default_context(
        cadata=vps.compose("exec", "-T", "caddy", "cat", root))
    until(lambda: vps.snapshots("good"), "the first backup")


def doors(it):
    """Only Caddy and the media have doors, the database has no way out, and only its neighbours
    inside reach it."""
    vps = it.vps
    # As it is without the additions for tests.
    whole = subprocess.run(
        ["docker", "compose", "-f", vps.deploy / "compose.yml", "--profile", "*", "config",
         "--format", "json"], env=vps.env(), capture_output=True, text=True, check=True)
    services = json.loads(whole.stdout)["services"]
    open_ = {name: [(one["published"], one["target"], one["protocol"]) for one in service["ports"]]
             for name, service in services.items() if service.get("ports")}
    expect(open_ == {"caddy": [("80", 80, "tcp"), ("443", 443, "tcp")],
                     "livekit": [("7881", 7881, "tcp"), ("7882", 7882, "udp")]},
           f"the doors: {open_}")
    for name, service in services.items():
        expect(service["read_only"] and service["cap_drop"] == ["ALL"]
               and service["security_opt"] == ["no-new-privileges:true"]
               and service["mem_limit"] and "@sha256:" in service["image"]
               or service["image"].startswith(vps.project), f"{name} is shut in")
    print(f"  memory at most: "
          f"{sum(int(it['mem_limit']) for n, it in services.items() if n != 'restore') >> 20} MiB")
    reach = it.neighbour("nc -zw 3 database 5432; echo $?")
    expect(reach.stdout.strip() != "0", "the database is not reached from outside")
    out = vps.compose("exec", "-T", "database", "bash", "-c",
                      "timeout 5 bash -c '</dev/tcp/1.1.1.1/53' 2> /dev/null; echo $?")
    expect(out != "0", "and reaches nothing outside")
    for service in ("server", "caddy", "database", "backup", "livekit"):
        policy = docker("inspect", "-f", "{{.HostConfig.RestartPolicy.Name}}", vps.name(service))
        expect(policy == "unless-stopped", f"{service} comes back after a reboot")


def https(it):
    """HTTPS that is really checked, HTTP that leads there, and the headers."""
    status, head, _ = it.request("GET", "/v1/session")
    expect(status == 401, f"nobody without a session: {status}")
    for one in ("strict-transport-security: max-age=31536000", "x-content-type-options: nosniff",
                "x-frame-options: deny", "referrer-policy: ", "content-security-policy: "):
        expect(one in head, one)
    expect("\r\nserver:" not in head and "\r\nvia:" not in head, "nothing about programs")
    for path in ("/healthz", "//healthz", "/%68ealthz", "/./healthz", "/v1/../healthz", "/HEALTHZ",
                 "/healthz/", "/healthz%2f", "/healthz;a", "*"):
        expect(it.request("GET", path)[0] == 404, f"{path} is not for the outside")
    _, _, body = it.request("GET", "http://database:5432/")
    expect(not body, f"Caddy is no way to other places: {body[:80]}")
    # Far more than such a request may hold: nobody reads it to its end.
    with it.connect() as line:
        line.sendall(plain_request("POST", "/v1/sign-in/code", content_length=10 ** 10))
        sent = 0
        try:
            while sent < 200 << 20:
                line.sendall(bytes(1 << 20))
                sent += 1 << 20
        except OSError:
            pass
    expect(sent < 100 << 20, f"{sent >> 20} MiB were taken")
    with socket.create_connection(("127.0.0.1", it.vps.doors["http"]), timeout=10) as line:
        line.sendall(plain_request("GET", "/v1/session"))
        answer = line.recv(4096).decode().lower()
    expect(" 308 " in answer and f"location: https://{SITE}/v1/session" in answer, answer)
    old = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    old.check_hostname, old.verify_mode = False, ssl.CERT_NONE
    old.set_ciphers("ALL:@SECLEVEL=0")
    old.minimum_version = old.maximum_version = ssl.TLSVersion.TLSv1_1
    try:
        it.connect(context=old).close()
        raise RuntimeError("TLS 1.1 is still spoken")
    except OSError:
        pass


def forged(it):
    """A caller who names other addresses stays one caller, and others are not
    counted with them."""
    it.vps.mailboxes()
    seen = []
    for nth in range(70):
        body = json.dumps({"email": f"{secrets.token_hex(6)}@inupm.test", "language": "id"})
        status, _, _ = it.request(
            "POST", "/v1/sign-in/code", body.encode(), x_forwarded_for=f"10.9.8.{nth}",
            forwarded=f"for=10.9.8.{nth}", x_real_ip=f"10.9.8.{nth}")
        seen.append(status)
    expect(seen.count(200) == 60 and seen[60:] == [429] * 10, f"60 codes a day: {seen}")
    body = json.dumps({"email": f"{secrets.token_hex(6)}@inupm.test", "language": "id"})
    other = it.neighbour(
        "wget -qO- --no-check-certificate --header 'inupm-protocol: 2'"
        f" --header 'content-type: application/json' --post-data '{body}'"
        f" https://{SITE}/v1/sign-in/code; echo ended $?")
    expect("ended 0" in other.stdout, f"another address is another caller: {other}")


def slow_callers(it):
    """One address with very many slow and silent connections holds up nobody else."""
    lines, good, most, ended = [], [], [], threading.Event()
    kinds = (
        b"GET /v1/session HTTP/1.1\r\nhost: ",  # a head that never ends
        plain_request("POST", "/v1/sign-in/code", b"")[:-2].replace(
            b"content-length: 0", b"content-length: 900") + b"\r\n{",  # a body that never comes
        plain_request("GET", f"/v1/workspaces/{it.hand.workspace}/snapshot",
                      authorization=f"Bearer {it.hand.token}"),  # an answer that nobody takes
    )

    def hold(kind, count):
        for _ in range(count):
            try:
                line = it.connect(60)
                line.sendall(kinds[kind])
                lines.append(line)
            except OSError:
                pass

    threads = [threading.Thread(target=hold, args=(nth % 3, SLOW // 30)) for nth in range(30)]
    for one in threads:
        one.start()

    def others():
        while not ended.is_set():
            begun = time.monotonic()
            answer = it.neighbour(
                f"i=0; while [ $i -lt 40 ]; do wget -qO- --no-check-certificate -T 5"
                f" --header 'inupm-protocol: 2' https://{SITE}/v1/session 2>&1 | grep -c 401;"
                " i=$((i+1)); done")
            most.append((time.monotonic() - begun) / 40)
            good.append(answer.stdout.split().count("1"))

    watcher = threading.Thread(target=others)
    watcher.start()
    for one in threads:
        one.join()
    until(lambda: len(good) >= 3, "the others", 170)
    ended.set()
    watcher.join()
    memory = docker("stats", "--no-stream", "--format", "{{.MemUsage}}", it.vps.name("caddy"),
                    it.vps.name("server")).split("\n")
    print(f"  {len(lines)} slow connections; the others: {good} of 40 answered, "
          f"{max(most) * 1000:.0f} ms each at most with starting; memory of Caddy and server: "
          f"{memory}", flush=True)
    expect(set(good) == {40}, f"everyone else is answered: {good}")
    for line in lines:
        line.close()
    expect(it.vps.health() == "healthy", "and the server is healthy")
    for service in ("caddy", "server"):
        restarts = docker("inspect", "-f", "{{.RestartCount}}", it.vps.name(service))
        expect(restarts == "0", f"{service} never ran out of memory")
    until(lambda: it.request("GET", "/v1/session")[0] == 401, "this address to be let in again")


def people(it):
    """A company, for whom there is something to load."""
    command = f"docker exec -i {it.vps.name('database')} psql -U inupm -d inupm"
    # `load` checks no certificate, which is what this needs here.
    workspace, places, _ = asyncio.run(
        make_company(f"https://{SITE}:{it.port}", command, 0, 60))
    token, rooms = next(iter(places.items()))
    it.hand = Hand(None, workspace, token)
    it.room = rooms[0]


def secrets_stay(it):
    """No secret in the logs, in the list of processes, in the images, or in what the
    guide asks to share."""
    vps = it.vps
    hidden = vps.secrets()
    seen, over = [], threading.Event()

    def look():
        while not over.is_set():
            names = docker("ps", "-q", "--filter",
                           f"label=com.docker.compose.project={vps.project}").split()
            seen.extend(docker("top", name, "-eo", "pid,args", is_good=False) for name in names)

    watcher = threading.Thread(target=look)
    watcher.start()
    vps.run("backup")
    vps.run("restore", answer="restore")
    vps.run("restore", "done", answer="remove")
    over.set()
    watcher.join()
    processes = "\n".join(seen)
    for name in ("restic", "caddy", "inupm-server", "postgres"):
        expect(name in processes, f"{name} was seen")
    # A request that fails in the middle, with everything in it that is private.
    vps.compose("stop", "server")
    status, _, _ = it.request("GET", f"/v1/invitations/{MARK}?q={MARK}", authorization=MARK)
    expect(status == 502, f"nobody answers: {status}")
    vps.run("start")
    logs = vps.run("logs")
    shown = {"the list of processes": processes, "the logs": logs, "the status": vps.run("status")}
    for kind in ("server", "backup"):
        image = f"{vps.project}-{kind}"
        shown[f"the image {kind}"] = docker("history", "--no-trunc", image) + \
            docker("image", "inspect", image)
    for place, text in shown.items():
        for one in (*hidden, MARK, it.hand.token):
            expect(one not in text, f"{place} shows a secret: {one[:4]}…")
    expect(not re.search(r'"(remote_ip|client_ip|uri)"', logs), "no address and no path")
    files = subprocess.run(
        ["docker", "run", "--rm", "--entrypoint", "bash", f"{vps.project}-backup", "-c",
         "find / -xdev \\( -name '.env*' -o -name '*.rs' -o -name '.git' -o -name 'Cargo.*' \\)"
         " 2> /dev/null"], capture_output=True, text=True, timeout=60).stdout
    expect(not files.strip(), f"no source in the image: {files}")


SCENES = (installed, doors, https, people, slow_callers, secrets_stay, forged)


def outside(folder, name):
    it = Outside(folder, name)
    try:
        for scene in SCENES:
            print(f"outside: {' '.join(scene.__doc__.split())}", flush=True)
            scene(it)
    finally:
        it.close()
