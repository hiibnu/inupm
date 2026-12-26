#!/usr/bin/env python3
"""Real people from the first screen to the last, end to end.

Starts the server on 127.0.0.1 with a database of its own and a Google that
runs in here, and lets several applications sign in, make workspaces, invite,
join, write, switch, and sign out. The codes come out of a mailbox, and the
browser is played by this script, so nothing real is opened or written to.
Sessions are kept in files, never in the Keychain.

    cargo build
    (cd ../client-desktop && cargo build --features inupm/driver)
    DATABASE_URL=postgres://... scripts/accounts.py /some/empty/folder

The mailbox is the one of `compose.yml`, or the one in TEST_SMTP_URL and
TEST_MAILBOX_URL. The folder gets the data of the applications, the logs, and
in `screens` a picture of every step. Everything else is as in `two_apps.py`.
"""

import base64
import hashlib
import html
import http.server
import json
import os
import pathlib
import re
import secrets
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

from two_apps import (
    App, Line, Server, ask_ok, bodies, expect, free_port, settle, sql,
)

SMTP = os.environ.get("TEST_SMTP_URL", "smtp://127.0.0.1:1025")
MAILBOX = os.environ.get("TEST_MAILBOX_URL", "http://127.0.0.1:8025")
# So that a mail of an earlier run is never taken for one of this.
RUN = secrets.token_hex(4)
WORDS = {
    "id": {"menu": "Menu {}", "sign_out": "Keluar dari akun", "new": "Buat ruang kerja…",
           "paste": "Tempel tautan undangan…", "members": "Anggota dan peran",
           "rename": "Ganti nama ruang kerja…",
           "end": "Nonaktifkan", "guest": "Tamu", "again": "Kirim ulang kode"},
    "en": {"menu": "{} menu", "sign_out": "Sign out", "new": "Create a workspace…",
           "paste": "Paste an invitation link…", "members": "Members and roles",
           "end": "Deactivate", "guest": "Guest", "again": "Send a new code"},
}


def address(name):
    return f"{name.lower()}.{RUN}@inupm.test"


def until(look, words, most=15):
    end = time.monotonic() + most
    while not (found := look()):
        if time.monotonic() > end:
            raise RuntimeError(f"waited in vain for {words}")
        time.sleep(0.05)
    return found


# The mailbox


def mails(to):
    """The mails to an address, the newest first."""
    query = urllib.parse.urlencode({"query": f"to:{to}", "limit": 50})
    with urllib.request.urlopen(f"{MAILBOX}/api/v1/search?{query}", timeout=10) as answer:
        ids = [it["ID"] for it in json.load(answer)["messages"]]
    found = []
    for one in ids:
        with urllib.request.urlopen(f"{MAILBOX}/api/v1/message/{one}", timeout=10) as answer:
            found.append(json.load(answer))
    return found


def codes(to):
    found = (re.search(r"\b\d{6}\b", it["Text"]) for it in mails(to))
    return [it.group() for it in found if it]


# Google, and the browser


class Google:
    """Gives out codes for whomever a scenario names, and checks what the server
    has to send."""

    def __init__(self):
        self.id, self.secret = "e2e-client", secrets.token_hex(16)
        self.codes = {}
        self.redirect = None
        google = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_POST(self):
                size = int(self.headers["content-length"])
                form = dict(urllib.parse.parse_qsl(self.rfile.read(size).decode()))
                token = google.exchange(form)
                body = json.dumps({"id_token": token} if token else {"error": "invalid_grant"})
                self.send_response(200 if token else 400)
                self.send_header("content-length", str(len(body)))
                self.end_headers()
                self.wfile.write(body.encode())

            def log_message(self, *_):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.address = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def exchange(self, form):
        challenge, token = self.codes.pop(form.get("code"), (None, None))
        proof = base64url(hashlib.sha256(form.get("code_verifier", "").encode()).digest())
        is_right = (
            challenge == proof
            and form.get("grant_type") == "authorization_code"
            and form.get("client_id") == self.id
            and form.get("client_secret") == self.secret
            and form.get("redirect_uri") == self.redirect
        )
        return token if is_right else None

    def visit(self, url, person=None):
        """What the browser does: someone chooses an account, or cancels. Follows
        the way back into the application, and returns what the browser shows."""
        expect(url.startswith(f"{self.address}/auth?"), "the browser goes to Google")
        asked = dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(url).query))
        expect(asked["code_challenge_method"] == "S256", "with a challenge")
        expect(asked["redirect_uri"] == self.redirect, "and back to the server")
        answer = {"state": asked["state"]}
        if person is None:
            answer["error"] = "access_denied"
        else:
            code = secrets.token_urlsafe(16)
            claims = {
                "iss": "https://accounts.google.com", "aud": self.id,
                "exp": int(time.time()) + 3600, "nonce": asked["nonce"],
                "email_verified": True, "hd": "inupm.test", **person,
            }
            token = f"{base64url(b'{}')}.{base64url(json.dumps(claims).encode())}.x"
            self.codes[code] = (asked["code_challenge"], token)
            answer["code"] = code
        back = f"{self.redirect}?{urllib.parse.urlencode(answer)}"
        with urllib.request.urlopen(back, timeout=15) as page:
            expect(page.url.startswith("http://127.0.0.1:"), "it ends in the application")
            return html.unescape(page.read().decode())


def base64url(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


# The server and the applications


class AccountServer(Server):
    def __init__(self, folder, admin, google):
        self.google = google
        smtp = urllib.parse.urlsplit(SMTP)
        # Cut, it is a mail server that does not answer.
        self.mail = Line(smtp.port, smtp.hostname)
        super().__init__(folder, admin)
        google.redirect = f"{self.address}/v1/google/callback"
        # Only whoever signs in here is asked for.
        self.people = {}

    def env(self):
        return super().env() | {
            "INUPM_SMTP_URL": self.mail.address.replace("http", "smtp", 1),
            "GOOGLE_CLIENT_ID": self.google.id,
            "GOOGLE_CLIENT_SECRET": self.google.secret,
            "GOOGLE_AUTH_URL": f"{self.google.address}/auth",
            "GOOGLE_TOKEN_URL": f"{self.google.address}/token",
        }

    def request(self, path, token=None, body=None):
        headers = {"inupm-protocol": "1", "content-type": "application/json"}
        if token:
            headers["authorization"] = f"Bearer {token}"
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(self.address + path, data=data, headers=headers)
        try:
            with urllib.request.urlopen(request, timeout=20) as answer:
                return answer.status, json.load(answer)
        except urllib.error.HTTPError as error:
            return error.code, json.loads(error.read() or b"null")

    def meet(self, app, workspace):
        """From here on `ask` can speak for whoever signed in."""
        session = ask_ok(self.request("/v1/session", app.session()))
        found = next(it for it in session["memberships"] if it["name"] == workspace)
        self.people[app.name] = {
            "workspace": found["workspace"], "member": found["member"], "token": app.session(),
        }


class Desk(App):
    """An application that begins with nobody."""

    def __init__(self, server, name, folder, locale="id", appearance="light"):
        super().__init__(server, name, folder)
        self.locale, self.words = locale, WORDS[locale]
        self.count = 0
        (self.data / "preferences").write_text(f"appearance={appearance}\nlocale={locale}\n")

    def token(self):
        """None, so that someone has to sign in."""
        return ""

    def env(self):
        return super().env() | {"INUPM_BROWSER": "file"}

    def picture(self, name):
        self.count += 1
        return self.shot(f"{self.count:02}-{name}-{self.locale}")

    def session(self):
        """The file is only there in debug builds."""
        path = self.data / "keys.json"
        expect(path.stat().st_mode & 0o777 == 0o600, "nobody else reads the session")
        return json.loads(path.read_bytes())["session"]

    def copy(self):
        """Of the workspace that `ask` speaks for."""
        workspace = int(self.server.people[self.name]["workspace"])
        copies = [json.loads(it.read_bytes()) for it in (self.data / "sync").glob("*.json")]
        return next(it for it in copies if it["workspace"] == workspace)

    def fill(self, selector, words):
        self.do(f"click {selector}")
        self.do("key secondary-a")
        self.do(f"type {words}")

    def until_label(self, name, most=15):
        self.until(json.dumps("label:" + self.words[name], ensure_ascii=False), most=most)

    def ask_code(self, email):
        """Asks for a code and returns it when both the mail and the step are there."""
        before = len(codes(email))
        self.until("id:send-code")
        self.fill("role:textinput", email)
        self.do("key enter")
        self.until("id:code")
        return until(lambda: len(it := codes(email)) > before and it[0], "a code")

    def sign_in(self, email):
        code = self.ask_code(email)
        self.do(f"type {code}")
        self.until("id:code", False)

    def menu(self, item):
        self.do("click id:workspace-menu")
        self.do("wait 250")
        if item:
            self.do(f"click role:menuitem {json.dumps('label:' + item, ensure_ascii=False)}")
            self.do("wait 250")

    def switch_to(self, workspace):
        self.menu(None)
        # The role is part of the label, and so is what is new there.
        labels = (it["label"] for it in self.tell("find role:menuitem")["elements"])
        label = next(it for it in labels if it.startswith(f"{workspace} ("))
        self.do(f"click role:menuitem {json.dumps('label:' + label, ensure_ascii=False)}")
        self.at(workspace)

    def at(self, workspace, most=20):
        name = json.dumps("label:" + self.words["menu"].format(workspace), ensure_ascii=False)
        self.until(f"id:workspace-menu {name}", most=most)
        self.do("wait 300")

    def members(self):
        self.menu(self.words["members"])
        self.until("id:members-people")

    def browser(self):
        """The address that the application wanted to open."""
        path = self.data / "browser-address"
        until(path.exists, "the browser")
        url = path.read_text()
        path.unlink()
        return url

    def holds(self, words):
        """The files of this folder in which something can be read."""
        files = (it for it in self.data.rglob("*") if it.is_file())
        return [it.name for it in files if words.encode() in it.read_bytes()]


# The scenarios, in the order in which they run


def first_sign_in(it):
    """Rani signs in with a code, past everything that can go wrong."""
    rani, server, email = it.rani, it.server, address("Rani")
    rani.line.cut()
    rani.start()
    rani.until("id:send-code")
    expect(rani.tell("find id:ask-google")["count"] == 0, "no Google before the server says so")
    rani.fill("role:textinput", email)
    rani.do("key enter")
    rani.until("role:alert")
    rani.picture("tanpa-jaringan")
    rani.line.mend()
    rani.until("id:ask-google", most=40)
    server.mail.cut()
    rani.do("click id:send-code")
    rani.do("wait 1500")
    rani.until("role:alert")
    rani.picture("server-bermasalah")
    expect(not codes(email), "nobody got a code")
    server.mail.mend()

    rani.line.hold()
    rani.do("click id:send-code")
    rani.picture("mengirim-kode")
    # A second press sends nothing twice.
    rani.do("click id:send-code")
    rani.line.release()
    rani.until("id:code")
    code = until(lambda: codes(email), "a code")[0]
    rani.picture("kode")
    wrong = f"{(int(code) + 1) % 1_000_000:06}"
    rani.do(f"type {wrong}")
    rani.until("role:alert")
    rani.picture("kode-salah")
    for _ in range(4):
        rani.do("wait 200")
        rani.do(f"type {wrong}")
        rani.do("wait 700")
    rani.picture("kode-lima-kali-salah")
    rani.do(f"type {code}")
    rani.do("wait 700")
    expect(rani.tell("find id:code")["count"] == 1, "the right code comes too late")
    rani.until_label("again", most=40)
    rani.do("click id:send-again")
    until(lambda: len(codes(email)) == 2, "one more code, and no more than that")
    rani.do("wait 300")
    rani.picture("kode-baru")
    rani.line.hold()
    rani.do(f"type {codes(email)[0]}")
    rani.picture("memeriksa-kode")
    rani.line.release()
    rani.until("id:sign-in-choices")
    rani.picture("belum-punya-ruang-kerja")


def founding(it):
    """She makes a workspace, and presses twice while the answer is slow."""
    rani, server = it.rani, it.server
    rani.do("click id:create-workspace-0")
    rani.until("id:your-profile")
    rani.do("click role:textinput")
    rani.do("type Rani Wijaya")
    rani.picture("nama")
    rani.do("key enter")
    rani.until("id:new-workspace")
    rani.do("click role:textinput")
    rani.do("type Toko Sentosa")
    rani.picture("ruang-kerja-baru")
    it.fill_founding(rani, pictures=True)
    rani.line.hold()
    rani.do("click id:step-on")
    rani.do("click id:step-on")
    rani.picture("membuat-ruang-kerja")
    rani.line.release()
    rani.at("Toko Sentosa")
    server.meet(rani, "Toko Sentosa")
    count = sql(server.url, "SELECT count(*) FROM workspaces WHERE name = 'Toko Sentosa'")
    expect(count == "1", "one workspace")
    rani.say("umum", "Selamat datang di Toko Sentosa")
    rani.picture("ruang-kerja")


def inviting(it):
    """She invites Dewi, Tono as a guest, and turns the link on."""
    rani, server = it.rani, it.server
    rani.members()
    rani.picture("anggota")
    rani.do("click id:members-invites")
    rani.until("id:invites")
    rani.picture("undangan-kosong")

    def invite(emails):
        rani.do("click id:invite-people")
        rani.do("wait 400")
        rani.do(f"type {emails}")

    invite(address("Rani"))
    rani.do("click id:confirm-form")
    rani.until("id:invite-problem")
    rani.picture("undang-gagal")
    rani.do("key secondary-a")
    rani.do(f"type {address('Dewi')}, {address('Joko')}")
    rani.line.hold()
    rani.do("click id:confirm-form")
    rani.picture("mengundang")
    rani.line.release()
    rani.until("id:confirm-form", False)
    invite(address("Tono"))
    rani.do("click id:invite-role")
    rani.do("wait 250")
    rani.do(f"click role:menuitem label:{rani.words['guest']}")
    rani.do("wait 250")
    rani.do("click id:invite-channel")
    rani.do("wait 250")
    rani.do("click role:menuitem nth=0")
    rani.do("wait 250")
    rani.picture("undang-tamu")
    rani.do("click id:confirm-form")
    rani.until("id:confirm-form", False)
    rani.do("click id:invite-link")
    rani.until("id:copy-link")
    rani.do("wait 6000")
    rani.picture("undangan")
    for name in ("Dewi", "Tono", "Joko"):
        mail = until(lambda: mails(address(name)), "the invitation")[0]
        expect("Rani Wijaya" in mail["Text"] and "Toko Sentosa" in mail["Text"], "who and where")
        expect("Toko Sentosa" not in mail["Subject"], "no name in the subject")


def joining(it):
    """Dewi signs in, finds the invitation, joins, and both write."""
    rani, dewi, server = it.rani, it.dewi, it.server
    dewi.start()
    dewi.until("id:ask-google")
    dewi.picture("sign-in")
    code = dewi.ask_code(address("Dewi"))
    dewi.picture("code")
    sql(server.url, "UPDATE sign_in_attempts SET sent_at = now() - interval '11 minutes',"
                    " expires_at = now() - interval '1 minute' WHERE used_at IS NULL")
    dewi.do(f"type {code}")
    dewi.until("role:alert")
    dewi.picture("code-expired")
    dewi.until_label("again", most=40)
    dewi.do("click id:send-again")
    until(lambda: len(codes(address("Dewi"))) == 2, "a new code")
    dewi.do("wait 500")
    dewi.do(f"type {codes(address('Dewi'))[0]}")
    dewi.until("id:your-profile")
    dewi.do("click role:textinput")
    dewi.do("type Dewi Lestari")
    dewi.picture("invited")
    dewi.line.hold()
    dewi.do("key enter")
    dewi.picture("joining")
    dewi.line.release()
    dewi.at("Toko Sentosa")
    server.meet(dewi, "Toko Sentosa")
    rani.do("click id:members-people")
    until(lambda: any((it["label"] or "").startswith("Dewi Lestari, Anggota")
                      for it in rani.tell("find role:group")["elements"]), "Dewi in the list")
    rani.do("wait 300")
    rani.picture("anggota-baru")
    dewi.say("umum", "Halo Rani")
    rani.say("umum", "Halo Dewi")
    # First, because two copies are also the same before anything was sent.
    until(lambda: {"Halo Rani", "Halo Dewi"} <= set(bodies(server, "Dewi")), "both to write")
    settle(server, [rani, dewi])
    dewi.do("wait 500")
    dewi.picture("chat")
    dewi.members()
    expect(dewi.tell("find id:members-invites")["count"] == 0, "a member sees no invitations")
    status, _ = server.ask("Dewi", "invitations")
    expect(status == 404, "and gets none")
    dewi.picture("members")


def by_google(it):
    """Tono comes in with Google: cancels first, then joins as a guest."""
    tono, server, google = it.tono, it.server, it.google
    email = address("Tono")
    tono.start()
    tono.until("id:ask-google")
    tono.do("click id:ask-google")
    url = tono.browser()
    tono.until("id:google")
    tono.picture("google-menunggu")
    page = google.visit(url)
    expect("inupm" in page, "the browser says that it is over")
    tono.until("id:send-code")
    tono.do("wait 200")
    tono.picture("google-dibatalkan")
    tono.do("click id:ask-google")
    person = {"sub": secrets.token_hex(8), "email": email, "name": "Tono Saputra"}
    google.visit(tono.browser(), person)
    tono.until("id:your-profile")
    tono.do("wait 300")
    tono.picture("tamu-diundang")
    tono.do("click id:finish-profile")
    tono.at("Toko Sentosa")
    server.meet(tono, "Toko Sentosa")
    tono.say("umum", "Saya sudah masuk")
    settle(server, [it.rani, it.dewi, tono])
    tono.picture("tamu")
    names = [r["name"] for (kind, _), r in server.records("Tono").items()
             if kind == "conversation" and r.get("name")]
    expect(names == ["umum"], f"a guest has one channel: {names}")


def too_often(it):
    """Whoever asks again and again has to wait."""
    joko = it.joko
    joko.start()
    joko.until("id:send-code")
    # Used up elsewhere on this computer.
    for _ in range(6):
        ask_ok(it.server.request(
            "/v1/sign-in/code", body={"email": address("Banyak"), "language": "en"}))
    joko.fill("role:textinput", address("Banyak"))
    joko.do("key enter")
    joko.until("role:alert")
    joko.picture("too-many")


def declining(it):
    """Rani sends the invitation to Joko again, twice too fast, and he declines
    it."""
    rani, joko, server = it.rani, it.joko, it.server
    email = address("Joko")
    waiting = ask_ok(server.ask("Rani", "invitations"))["waiting"]
    one = next(i["id"] for i in waiting if i["email"] == email)
    sql(server.url, "UPDATE invitations SET sent_at = sent_at - interval '2 minutes'")
    rani.members()
    rani.do("click id:members-invites")
    rani.until(f"id:invite-again-{one}")
    before = len(mails(email))
    rani.do(f"click id:invite-again-{one}")
    until(lambda: len(mails(email)) > before, "the second mail")
    rani.do("wait 700")
    rani.do(f"click id:invite-again-{one}")
    rani.do("wait 1000")
    rani.picture("kirim-ulang-terlalu-cepat")
    expect(len(mails(email)) == before + 1, "one mail more")
    joko.sign_in(email)
    joko.until("id:your-profile")
    joko.do("click id:leave-profile")
    joko.until("id:sign-in-choices")
    joko.do("wait 200")
    joko.picture("invitation")
    joko.do(f"click id:decline-{one}")
    joko.until(f"id:undo-decline-{one}")
    joko.do("resize 960 640")
    joko.picture("declined-narrow")
    joko.do("resize 1440 900")
    joko.do("click id:create-workspace-0")
    joko.until("id:your-profile")
    joko.do("click role:textinput")
    joko.do("type Joko Susilo")
    joko.do("key enter")
    joko.until("id:new-workspace")
    joko.do("type Joko Studio")
    it.fill_founding(joko)
    joko.do("click id:step-on")
    joko.at("Joko Studio")

    def is_gone():
        waiting = ask_ok(server.ask("Rani", "invitations"))["waiting"]
        return all(i["email"] != email for i in waiting)
    until(is_gone, "the invitation to end")


def second_workspace(it):
    """Rani makes another one. Dewi comes in with its link."""
    rani, dewi, server = it.rani, it.dewi, it.server
    rani.menu(rani.words["new"])
    rani.until("id:new-workspace")
    rani.do("wait 300")
    rani.picture("ruang-kerja-kedua")
    rani.do("click role:textinput nth=0")
    rani.do("type Gudang Bandung")
    it.fill_founding(rani)
    rani.do("click id:step-on")
    rani.at("Gudang Bandung")
    second = next(m for m in ask_ok(server.request("/v1/session", rani.session()))["memberships"]
                  if m["name"] == "Gudang Bandung")["workspace"]
    link = ask_ok(server.request(
        f"/v1/workspaces/{second}/invitations/link", rani.session(), {"to": "on"}))["link"]["url"]
    with urllib.request.urlopen(link, timeout=10) as page:
        expect("Gudang" not in page.read().decode(), "the page names nobody")
    # Everyone here reaches the server at an address of their own.
    link = link.replace(server.address, dewi.line.address)
    dewi.menu(dewi.words["paste"])
    dewi.until("id:paste-invitation")
    dewi.do("wait 300")
    dewi.do("type https://other.example/i/" + "0" * 64)
    dewi.do("key enter")
    dewi.until("role:alert")
    dewi.picture("link-of-another-server")
    dewi.do("key secondary-a")
    dewi.do("type " + link[:-4] + "0000")
    dewi.do("key enter")
    dewi.do("wait 700")
    dewi.until("role:alert")
    dewi.picture("link-dead")
    dewi.do("key secondary-a")
    dewi.do(f"type {link}")
    dewi.do("key enter")
    dewi.until("id:found-invitation")
    dewi.picture("link-found")
    dewi.do("click id:follow-link")
    dewi.at("Gudang Bandung")
    rani.menu(rani.words["rename"])
    rani.until("id:confirm-form")
    rani.do("wait 300")
    rani.do("key secondary-a")
    rani.do("type Gudang Cimahi")
    rani.do("key enter")
    # Whoever is connected sees it at once.
    dewi.at("Gudang Cimahi")
    rani.menu(None)
    rani.picture("pilih-ruang-kerja")
    rani.do("key escape")
    dewi.menu(None)
    dewi.picture("switcher")
    dewi.do("key escape")


def switching(it):
    """Rani writes in both without a network, and each message goes where it
    belongs."""
    rani, dewi, server = it.rani, it.dewi, it.server
    first = server.people["Rani"]["workspace"]
    rani.line.cut()
    rani.say("umum", "Ditulis di gudang")
    rani.do("wait 300")
    rani.switch_to("Toko Sentosa")
    rani.say("umum", "Ditulis di toko")
    rani.do("wait 500")
    rani.picture("tanpa-jaringan-di-ruang-lain")
    rani.line.mend()
    server.meet(rani, "Gudang Cimahi")
    until(lambda: "Ditulis di gudang" in bodies(server, "Rani"), "the first message", 60)
    expect("Ditulis di toko" not in bodies(server, "Rani"), "not in the wrong one")
    server.meet(rani, "Toko Sentosa")
    expect(server.people["Rani"]["workspace"] == first, "back in the first")
    until(lambda: "Ditulis di toko" in bodies(server, "Rani"), "the second message", 60)
    said = bodies(server, "Rani")
    expect(said.count("Ditulis di toko") == 1 and "Ditulis di gudang" not in said, "once each")
    dewi.switch_to("Toko Sentosa")


def raising(it):
    """Rani makes Dewi an admin, who then sees the invitations."""
    rani, dewi, server = it.rani, it.dewi, it.server
    rani.members()
    rani.do(f"click id:member-role-{server.people['Dewi']['member']}")
    rani.do("wait 250")
    rani.do("click role:menuitem label:Admin")
    dewi.members()
    dewi.until("id:members-invites")
    expect(server.ask("Dewi", "invitations")[0] == 200, "the server agrees")
    dewi.do("click id:members-invites")
    dewi.until("id:invite-link")
    dewi.do("wait 500")
    dewi.picture("invitations")
    dewi.do("resize 960 640")
    dewi.picture("invitations-narrow")
    dewi.do("resize 1440 900")


def restarting(it):
    """The next start needs neither a code nor a network."""
    rani = it.rani
    rani.do("wait 1500")
    rani.quit()
    rani.line.cut()
    rani.start()
    rani.at("Toko Sentosa")
    rani.go("umum")
    rani.picture("dibuka-lagi-tanpa-jaringan")
    rani.line.mend()
    rani.until("id:connection-line", False, most=60)
    rani.say("umum", "Masih masuk")
    until(lambda: "Masih masuk" in bodies(it.server, "Dewi"), "the message", 30)


def deactivated(it):
    """Rani takes Tono out, and he is out at once."""
    rani, tono, server = it.rani, it.tono, it.server
    rani.members()
    member = server.people["Tono"]["member"]
    rani.do(f"click id:member-menu-{member}")
    rani.do("wait 250")
    rani.do(f"click role:menuitem label:{rani.words['end']}")
    rani.until("id:go-on")
    rani.do("wait 300")
    rani.picture("nonaktifkan")
    rani.do("click id:go-on")
    until(lambda: server.ask("Tono", "snapshot")[0] == 404, "the server to refuse him")
    tono.do("wait 1500")
    tono.picture("dinonaktifkan")
    expect("tidak tersambung lagi" in tono.tell("find id:connection-line")["elements"][0]["label"],
           "nothing promises that his words still go out")
    rani.do("wait 500")
    rani.picture("sudah-dinonaktifkan")
    rani.do(f"click id:restore-member-{member}")
    until(lambda: server.ask("Tono", "snapshot")[0] == 200, "the server to let him in again")


def signing_out(it):
    """Rani signs out with something unsent, and is asked first."""
    rani, server = it.rani, it.server
    token = rani.session()
    rani.line.cut()
    rani.go("umum")
    rani.until("id:connection-line")
    rani.say("umum", "Belum terkirim")
    rani.do("wait 500")
    rani.menu(rani.words["sign_out"])
    rani.until("id:warning")
    rani.do("wait 300")
    rani.picture("keluar-dengan-yang-belum-terkirim")
    rani.do("click id:stay")
    rani.do("wait 500")
    expect(rani.holds("Belum terkirim"), "nothing was thrown away")
    rani.menu(rani.words["sign_out"])
    rani.until("id:go-on")
    rani.do("click id:go-on")
    rani.until("id:send-code")
    rani.do("wait 1500")
    rani.picture("sudah-keluar")
    for words in ("Belum terkirim", "Toko Sentosa", "Rani Wijaya", "Dewi Lestari", address("Rani")):
        expect(not rani.holds(words), f"{words!r} is still in {rani.holds(words)}")
    expect(server.request("/v1/session", token)[0] == 200, "the server did not hear of it yet")
    rani.line.mend()
    until(lambda: server.request("/v1/session", token)[0] == 401, "the end of the session", 60)
    expect("Belum terkirim" not in bodies(server, "Dewi"), "it was not sent")


def someone_else(it):
    """Sari signs in on the computer of Rani and sees nothing of her."""
    sari = it.rani
    sari.sign_in(address("Sari"))
    sari.until("id:sign-in-choices")
    sari.picture("akun-lain")
    for words in ("Toko Sentosa", "Rani Wijaya", "Gudang Cimahi"):
        expect(sari.tell(f"find {json.dumps('label:' + words)}")["count"] == 0, "nothing on screen")
        expect(not sari.holds(words), "nothing on the disk")


def leaving_online(it):
    """Dewi signs out with nothing to lose, and is not asked."""
    dewi, server = it.dewi, it.server
    settle(server, [dewi])
    token = dewi.session()
    dewi.menu(dewi.words["sign_out"])
    dewi.until("id:send-code")
    dewi.do("wait 500")
    dewi.picture("signed-out")
    until(lambda: server.request("/v1/session", token)[0] == 401, "the end of the session")
    expect(not dewi.holds("Toko Sentosa"), "no copy stays")


def no_secrets_in_logs(it):
    """No log holds an address, a name, a text, or a session."""
    for path in it.folder.glob("*.log"):
        log = path.read_text(errors="replace")
        for words in (RUN, "Rani Wijaya", "Toko Sentosa", "Halo Dewi", it.google.secret):
            expect(words not in log, f"{path.name} holds something private")


SCENARIOS = [
    first_sign_in, founding, inviting, joining, by_google, too_often, declining, second_workspace,
    switching, raising, restarting, deactivated, signing_out, someone_else, leaving_online,
    no_secrets_in_logs,
]


class Stage:
    def __init__(self, folder, admin):
        self.folder = folder
        self.google = Google()
        self.server = AccountServer(folder, admin, self.google)
        self.apps = []

    def open(self):
        self.server.start()
        for name, locale, appearance in (
            ("Rani", "id", "light"), ("Dewi", "en", "dark"),
            ("Tono", "id", "dark"), ("Joko", "en", "light"),
        ):
            app = Desk(self.server, name, self.folder, locale, appearance)
            self.apps.append(app)
            setattr(self, name.lower(), app)

    def fill_founding(self, app, pictures=False):
        """What a new workspace needs after its name."""
        for name in ("ajak-orang", "kanal-dan-proyek"):
            app.do("click id:step-on")
            app.do("wait 300")
            if pictures:
                app.picture(name)
        app.do("click role:textinput nth=1")
        app.do("type Pembukaan")

    def close(self):
        for app in self.apps:
            app.kill()
        self.server.drop()
        self.google.server.shutdown()


def main():
    if len(sys.argv) != 2 or "DATABASE_URL" not in os.environ:
        sys.exit(__doc__)
    folder = pathlib.Path(sys.argv[1]).resolve()
    folder.mkdir(parents=True, exist_ok=True)
    if any(folder.iterdir()):
        sys.exit(f"{folder} is not empty")
    stage = Stage(folder, os.environ["DATABASE_URL"])
    try:
        stage.open()
        for scenario in SCENARIOS:
            print(f"{scenario.__name__}: {' '.join(scenario.__doc__.split())}", flush=True)
            scenario(stage)
        print("all of it holds")
    finally:
        stage.close()


if __name__ == "__main__":
    main()
