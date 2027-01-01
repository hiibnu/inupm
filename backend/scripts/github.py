#!/usr/bin/env python3
"""Pushes at GitHub, end to end: an owner connects a repository in the
application, this script signs and sends what GitHub would, and two people see it.

    cargo build
    (cd ../client-desktop && cargo build --features inupm/driver)
    DATABASE_URL=postgres://... scripts/github.py /some/empty/folder

Nothing of it reaches the real GitHub. Everything else is as in `chat.py`, whose
classes this uses. A picture of every step is in `screens`.
"""

import hashlib
import hmac
import json
import urllib.error
import urllib.request

from chat import begin
from chat_stage import Stage, until
from two_apps import expect

HEAD = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678"
REPOSITORY = "studioalva-dev/gudang"


def sent(hook, event, body, secret=None):
    """What GitHub does. Returns the status."""
    body = json.dumps(body).encode()
    key = (secret or hook["setup"]["secret"]).encode()
    request = urllib.request.Request(hook["setup"]["url"], data=body, headers={
        "content-type": "application/json",
        "x-github-event": event,
        "x-hub-signature-256": "sha256=" + hmac.new(key, body, hashlib.sha256).hexdigest(),
    })
    try:
        with urllib.request.urlopen(request, timeout=10) as answer:
            return answer.status
    except urllib.error.HTTPError as error:
        return error.code


def push(title, commits=1):
    commit = {"id": HEAD, "message": f"{title}\n\nRincian"}
    return {
        "ref": "refs/heads/main", "deleted": False, "commits": [commit] * commits,
        "head_commit": commit, "repository": {"full_name": REPOSITORY},
        "pusher": {"name": "sari-dev"}, "sender": {"login": "sari-dev"},
    }


def hooks(stage):
    status, answer = stage.server.ask("Rani", "hooks")
    expect(status == 200, f"the list of connections: {status}")
    return answer["hooks"]


def lines(person):
    """What the pushes in the open channel say, and below them."""
    pushes = person.stage.sql("SELECT id FROM messages WHERE line ->> 'line' = 'push' ORDER BY id")
    return " ".join(it["label"] or "" for id in pushes.split() for part in ("event", "commit")
                    for it in person.tell(f"find id:{part}-{id}").get("elements", []))


def open_page(person):
    person.press("id:workspace-menu")
    person.item("app.page")
    person.until("id:server-apps")


def github(stage):
    rani = stage.person("Rani", "id", "dark")
    dewi = stage.person("Dewi", "en", "light")
    for scene in (hidden, connected, heard, pushed, forged, renewed, removed):
        print(f"{stage.name}: {' '.join(scene.__doc__.split())}", flush=True)
        scene(stage, rani, dewi)
        stage.agree(rani, dewi)
    for person in (rani, dewi):
        for file in (it for it in person.data.rglob("*") if it.is_file()):
            held = file.read_bytes()
            expect(not any(it.encode() in held for it in stage.secrets), f"{file.name} has a secret")
    for log in stage.folder.glob("*.log"):
        text = log.read_text(errors="replace")
        for word in (*stage.secrets, REPOSITORY, "sari-dev", "struk"):
            expect(word not in text, f"{log.name} holds {word[:12]}")


def hidden(stage, rani, dewi):
    """A member finds no way to the page, and an owner sees no examples."""
    dewi.press("id:workspace-menu")
    expect(not dewi.has(f"role:menuitem {dewi.say_word('app.page')}"), "no way for Dewi")
    dewi.do("key escape")
    dewi.rest()
    open_page(rani)
    rani.until("id:connect-github")
    rani.picture("kosong")


def connected(stage, rani, dewi):
    """Connecting shows what has to be entered at GitHub."""
    rani.press("id:connect-github")
    rani.until(f"role:button {rani.say_word('app.connect')}")
    rani.picture("pilih-kanal")
    rani.press(f"role:button {rani.say_word('app.connect')}")
    rani.until("id:hook-guide")
    [hook] = hooks(stage)
    stage.secrets = [hook["setup"]["secret"]]
    shown = rani.one("id:hook-secret")["label"]
    expect(shown != hook["setup"]["secret"], "the secret is hidden at first")
    expect(rani.one("id:hook-url")["label"] == hook["setup"]["url"], "the address is shown")
    rani.picture("petunjuk")


def heard(stage, rani, dewi):
    """The hello of GitHub arrives, and the guide that is open says so by itself."""
    [hook] = hooks(stage)
    hello = {"zen": "Design for failure.", "repository": {"full_name": REPOSITORY}}
    expect(sent(hook, "ping", hello) == 204, "the ping is taken")
    until(lambda: REPOSITORY in (rani.one("id:hook-state")["label"] or ""),
          "the guide to say that it is connected", 40)
    rani.picture("tersambung")
    rani.press("id:close-guide")
    rani.until("id:hook-guide", False)
    rani.picture("daftar")


def pushed(stage, rani, dewi):
    """A push shows at both within seconds, and is quiet."""
    for person in (rani, dewi):
        person.go("umum")
    [hook] = hooks(stage)
    expect(sent(hook, "push", push("Perbaiki cetak struk", 3)) == 204, "the push is taken")
    for person in (rani, dewi):
        until(lambda: "sari-dev" in lines(person), f"the push at {person.name}", 10)
        expect("Perbaiki cetak struk" in lines(person), "the title of the commit")
        expect("Rani" not in lines(person).split("sari-dev")[-1], "nobody here did it")
        person.picture("push")
    dewi.small_picture("push")
    unread = stage.sql("SELECT count(*) FROM inbox_items")
    expect(unread == "0", f"nobody has a notice: {unread}")
    # Sent again by hand at GitHub.
    expect(sent(hook, "push", push("Perbaiki cetak struk", 3)) == 204, "it is known")
    expect(stage.sql("SELECT count(*) FROM messages WHERE line ->> 'line' = 'push'") == "1",
           "it shows once")


def forged(stage, rani, dewi):
    """What is not signed with the secret changes nothing."""
    [hook] = hooks(stage)
    expect(sent(hook, "push", push("Palsu"), "salah") == 404, "a wrong secret")
    rani.rest(1000)
    expect("Palsu" not in lines(rani), "nothing shows")


def renewed(stage, rani, dewi):
    """Another secret ends the old one, and the guide shows the new one."""
    [hook] = hooks(stage)
    open_page(rani)
    rani.press(f"id:hook-menu-{hook['id']}")
    rani.picture("menu")
    rani.item("app.renew_more")
    rani.picture("ganti-secret")
    rani.press(f"role:button {rani.say_word('app.renew')}")
    rani.until("id:hook-guide")
    [new] = hooks(stage)
    stage.secrets.append(new["setup"]["secret"])
    expect(new["setup"]["url"] == hook["setup"]["url"], "the address stays")
    expect(sent(hook, "push", push("Lama")) == 404, "the old secret is over")
    expect(sent(new, "push", push("Struk baru")) == 204, "the new one counts")
    rani.press("id:close-guide")
    until(lambda: "Struk baru" in lines(dewi), "the push at Dewi", 10)
    # As long as the words may be, in the smallest window.
    expect(sent(new, "push", push("Judul yang panjang sekali " * 20)) == 204, "a long title")
    until(lambda: "panjang sekali" in lines(dewi), "the long title at Dewi", 10)
    dewi.small_picture("push-panjang")


def removed(stage, rani, dewi):
    """After the end nothing arrives. What was said stays."""
    [hook] = hooks(stage)
    rani.press(f"id:hook-menu-{hook['id']}")
    rani.item("app.disconnect_more")
    rani.picture("lepas")
    rani.press(f"role:button {rani.say_word('app.disconnect')}")
    rani.until(f"id:hook-{hook['id']}", False)
    expect(hooks(stage) == [], "none is left")
    expect(sent(hook, "push", push("Terlambat")) == 404, "it is over")
    expect("Struk baru" in lines(dewi), "the lines stay")
    rani.picture("sesudah-lepas")


if __name__ == "__main__":
    begin(__file__, __doc__, Stage, {"github": github})
