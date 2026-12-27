"""The media server on a VPS: how it is reached, how it comes to an installation
from before there were calls, and that nothing else needs it."""

import asyncio
import base64
import json
import re
import secrets
import socket
import urllib.error
import urllib.request

from deploy_stage import Hand, Vps, docker, expect, make_place, until
from load import make_company

NEVER = "CALLS DO NOT WORK"


class Calls:
    def __init__(self, folder, name):
        self.place = f"{name}-place"
        make_place(self.place)
        self.vps = Vps(folder / "vps", name, self.place)

    def close(self):
        self.vps.destroy()
        docker("volume", "rm", self.place, is_good=False)

    def id(self, service):
        return docker("inspect", "-f", "{{.Id}}", self.vps.name(service))

    def address(self):
        words = docker("inspect", "-f", "{{range .Config.Env}}{{println .}}{{end}}",
                       self.vps.name("livekit"))
        return re.search(r"(?m)^NODE_IP=(.*)$", words)[1]

    def status(self, path, method="GET"):
        request = urllib.request.Request(self.vps.address + path, method=method,
                                         data=b"{}" if method == "POST" else None)
        try:
            with urllib.request.urlopen(request, timeout=10) as answer:
                return answer.status, answer.read()
        except urllib.error.HTTPError as error:
            return error.code, error.read()


def older_installation(it):
    """An `.env` from before calls gets its key once, and everything runs."""
    vps, path = it.vps, it.vps.deploy / ".env"
    vps.run("init")
    vps.fill_in()
    # Without a line break at the end, as some editors leave it.
    lines = [one for one in path.read_text().splitlines()
             if not one.startswith(("INUPM_LIVEKIT", "INUPM_MEDIA"))]
    path.write_text("\n".join(lines + ["RUST_LOG=info"]))
    said = vps.run("start", most=3600)
    expect("Their key was added" in said and "7882" in said and NEVER not in said, said[-900:])
    text = path.read_text()
    expect(len(re.findall(r"(?m)^INUPM_LIVEKIT_SECRET=[0-9a-f]{64}$", text)) == 1, "one key")
    expect("RUST_LOG=info\n" in text, "the last line stayed whole")
    expect(it.address() == "192.0.2.7", "the address of the domain")
    before = [it.id(one) for one in ("livekit", "caddy", "server")]
    said = vps.run("start")
    expect("was added" not in said and path.read_text() == text, "nothing is added twice")
    expect([it.id(one) for one in ("livekit", "caddy", "server")] == before, "nothing stopped")


def address(it):
    """The address stays without an answer, and one in `.env` counts more."""
    vps = it.vps
    before = it.id("livekit")
    vps.set(INUPM_DOMAIN="tidak-ada.test")
    expect(NEVER not in vps.run("start"), "the last address goes on")
    expect(it.id("livekit") == before, "and no call was cut off")
    vps.compose("rm", "-sf", "livekit")
    expect(NEVER in vps.run("start"), "without any address there are no calls")
    expect(it.status("/v1/session")[0] == 426 and vps.health() == "healthy", "all else runs")
    vps.set(INUPM_DOMAIN="inupm.test")
    with open(vps.deploy / ".env", "a") as env:
        env.write("INUPM_MEDIA_ADDRESS=127.0.0.1\n")
    vps.run("start")
    expect(it.address() == "127.0.0.1", "the one in .env")


def ways_in(it):
    """Through Caddy only the joining, and nothing of the API or the webhooks."""
    for path in ("/twirp/livekit.RoomService/ListRooms", "/rtc/../twirp/livekit.RoomService/ListRooms",
                 "/rtc/%2e%2e/twirp/livekit.RoomService/ListRooms",
                 "/rtc/..%2ftwirp/livekit.RoomService/ListRooms", "/v1/media/events",
                 "/V1/media/events", "/v1/%6dedia/events", "/v1//media/events", "/v1/media/entry",
                 "/debug/pprof"):
        status, body = it.status(path, "POST")
        # 401 is what LiveKit says to a stranger.
        expect(status == 404, f"{path}: {status} {body[:80]}")
    status, body = it.status("/rtc/validate")
    expect(status == 401, f"a token is needed: {status} {body[:80]}")
    inside = it.vps.compose("exec", "-T", "caddy", "wget", "-qO-", "http://livekit:7880/")
    expect(inside == "OK", "it is reached from inside")
    user = it.vps.compose("exec", "-T", "livekit", "id", "-u")
    expect(user == "10002", "without rights")
    reach = it.vps.compose("exec", "-T", "livekit", "getent", "hosts", "database", is_good=False)
    expect(not reach, "and it does not find the database")


def joining(it):
    """A person starts a call and is let in through Caddy with the token of the answer,
    until they leave."""
    vps = it.vps
    # So that the server says what it was asked.
    with open(vps.deploy / ".env", "a") as env:
        env.write("RUST_LOG=info,inupm_server=debug\n")
    vps.run("start")
    command = f"docker exec -i {vps.name('database')} psql -U inupm -d inupm"
    workspace, places, _ = asyncio.run(make_company(vps.address, command, 0, 5))
    token, rooms = next(iter(places.items()))
    hand = Hand(vps.address, workspace, token)
    answer = json.loads(hand.ask("POST", "calls/start", {"conversation": rooms[0]}))
    seen = json.dumps(answer)
    ticket = re.search(r'"(ey[\w-]+\.[\w-]+\.[\w-]+)"', seen)
    expect(ticket and re.search("wss?://", seen), "a token and an address")
    status, body = it.status(f"/rtc/validate?access_token={ticket[1]}")
    expect(status == 200, f"LiveKit takes it: {status} {body[:80]}")
    it.token = ticket[1]
    # The first words of LiveKit name the servers that an application asks for its address.
    with socket.create_connection(("127.0.0.1", vps.doors["http"]), 10) as line:
        key = base64.b64encode(secrets.token_bytes(16)).decode()
        line.sendall(f"GET /rtc?access_token={it.token}&protocol=15 HTTP/1.1\r\nhost: inupm.test\r\n"
                     "connection: upgrade\r\nupgrade: websocket\r\nsec-websocket-version: 13\r\n"
                     f"sec-websocket-key: {key}\r\n\r\n".encode())
        said = b""
        while b"stun:" not in said and (more := line.recv(65536)):
            said += more
    expect(b" 101 " in said.split(b"\r\n")[0] and b"stun:127.0.0.1:9" in said
           and b"google" not in said and b"twilio" not in said, "nobody else is asked")

    def is_heard():
        lines = vps.run("logs", "server").splitlines()
        return any("/v1/media/events" in one and "status=200" in one for one in lines)

    until(is_heard, "what the media server tells")
    seat = {"call": answer["call"]["id"], "seat": answer["seat"]}
    hand.ask("POST", "calls/leave", seat)
    status, body = it.status(f"/rtc/validate?access_token={ticket[1]}")
    expect(status == 401, f"the token is worth nothing any more: {status} {body[:80]}")


def on_its_own(it):
    """A new server leaves the media server alone, and one that cannot start holds up
    nobody."""
    vps = it.vps
    before = it.id("livekit"), it.id("caddy"), it.id("server")
    vps.set(INUPM_DB_CONNECTIONS="9")
    vps.run("start")
    after = it.id("livekit"), it.id("caddy"), it.id("server")
    expect(after[:2] == before[:2] and after[2] != before[2], "only the server is new")
    vps.compose("rm", "-sf", "livekit")
    with socket.socket() as other:
        other.bind(("127.0.0.1", vps.doors["media_tcp"]))
        other.listen()
        expect(NEVER in vps.run("start"), "it says so")
        expect(it.status("/v1/session")[0] == 426, "and everything else runs")
    expect(NEVER not in vps.run("start"), "and then it is back")


def quiet(it):
    """Neither key nor token nor room in a log."""
    logs = it.vps.run("logs") + it.vps.run("status")
    for one in (*it.vps.secrets(), it.token, "inupm-"):
        found = [line for line in logs.splitlines()
                 if one in line.replace(it.vps.project, "")]
        expect(not found, f"a log holds {one[:6]}…: {found[:2]}")


SCENES = (older_installation, ways_in, address, joining, on_its_own, quiet)


def calls(folder, name):
    it = Calls(folder, name)
    try:
        for scene in SCENES:
            print(f"calls: {' '.join(scene.__doc__.split())}", flush=True)
            scene(it)
    finally:
        it.close()
