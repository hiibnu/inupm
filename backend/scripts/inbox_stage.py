"""What the stages of `inbox.py` share: a second device, people without an
application, and the times that nobody wants to wait for."""

import hashlib
import json
import secrets
import time

from chat_stage import label, until
from tasks_stage import Work, Worker
from two_apps import find

# The second device of Rani.
LAPTOP = "Rani-laptop"


class Owner(Worker):
    """Someone with an inbox."""

    def begin(self):
        self.start()
        self.until("id:drafts", most=30)

    def titles(self):
        """What the system shows as the name of the window."""
        return [it["title"] for it in self.tell("windows")["windows"]]

    def inbox(self, filter="all"):
        self.press("id:inbox")
        self.press(f"role:tab {self.say_word(f'inbox.filter_{filter}')}")
        # The list stays where it was, and what is new is above that.
        self.tell("scroll role:listboxoption nth=0 0 5000")
        self.rest(100)

    def row(self, words):
        """The row of the inbox that says something."""
        return until(lambda: next(
            (it for it in self.tell("find role:listboxoption")["elements"]
             if words in (it["label"] or "")), None), f"{words!r} in the list of {self.name}")

    def row_id(self, words):
        return self.row(words)["path"][-1]

    def has_row(self, words):
        return any(words in (it["label"] or "")
                   for it in self.tell("find role:listboxoption")["elements"])

    def gone(self, words):
        until(lambda: not self.has_row(words), f"{words!r} to leave the list of {self.name}")

    def act_on(self, words, button):
        """One of the buttons that a row has under the pointer."""
        row = self.row_id(words)
        self.do(f"move id:{row}")
        self.rest(100)
        self.press(f"id:{button}-{row.rsplit('-', 1)[1]}")

    def no_notices(self):
        """Waits until the notifications went by themselves, so that a picture
        shows only what it is about."""
        until(lambda: self.tell("find role:alert").get("count", 0) == 0,
              f"no notice at {self.name}", most=20)

    def settings(self, page):
        self.press("id:settings")
        self.press(f"id:settings-{page}")
        self.rest(200)

    def later(self, words):
        """Writes something, and opens the choice of a time for it."""
        self.do(f"type {words}")
        self.press("id:send-later")
        self.rest(200)

    def menu_of(self, element):
        """What a right click offers."""
        self.right(element)
        self.rest(150)

    def into(self, key):
        """Opens a menu inside of a menu."""
        self.do(f"move role:menuitem {self.say_word(key)}")
        self.rest(500)

    def hears(self, words, most=10):
        return until(lambda: words in self.told(), f"{words!r} at {self.name}", most=most)

    def told(self):
        """Everything that the notices on the screen say."""
        return self.tell("find role:alert").get("elements", []) and self.heard()


class Desk(Work):
    person_kind = Owner

    def __init__(self, *about):
        super().__init__(*about)
        self.last = 0

    def start_laptop(self, locale, appearance):
        """The same person signs in on another computer."""
        token = secrets.token_hex(32)
        mark = hashlib.sha256(bytes.fromhex(token)).hexdigest()
        rani = self.server.people["Rani"]
        self.sql("INSERT INTO sessions (account_id, token_hash) SELECT account_id,"
                 f" decode('{mark}', 'hex') FROM members WHERE id = {rani['member']}")
        self.server.people[LAPTOP] = {**rani, "token": token}
        return self.person(LAPTOP, locale, appearance)

    def new_id(self):
        """As the mint of an application makes them."""
        millis = int(time.time() * 1000) - 1_767_225_600_000
        self.last = max(self.last + 1, millis << 14 | secrets.randbits(14))
        return self.last

    def tells(self, who, command, **fields):
        """What someone does without an application."""
        answer = self.server.command(who, {"command": command, **fields})
        if answer["outcome"]["result"] != "accepted":
            raise RuntimeError(f"{command} of {who}: {json.dumps(answer)[:300]}")
        return answer

    def says(self, name, chat, words, **more):
        id = self.new_id()
        self.tells(name, "send_message", id=id, conversation=self.chat(chat), body=words, **more)
        return id

    def comments(self, name, title, words, **more):
        id = self.new_id()
        self.tells(name, "add_comment", id=id, task=self.task(title), body=words, **more)
        return id

    def today(self):
        """The last day whose morning began, so that a task of it is due now."""
        return int(self.sql("SELECT last_morning(clock_timestamp(), 420) - date '1970-01-01'"))

    def gives(self, name, owner, title, day=None):
        """A task from one to another."""
        gudang = find(self.server, "Rani", "project", name="Gudang")
        id = self.new_id()
        self.tells(name, "create_task", id=id, project=gudang["id"], title=title,
                   stage=self.first_stage(gudang["id"]), owner=self.member(owner),
                   **({} if day is None else {"dates": {"due": {"day": day}}}))
        return id

    def first_stage(self, project):
        return int(self.sql(f"SELECT id FROM stages WHERE project_id = {project}"
                            " AND kind = 'not_started' ORDER BY place LIMIT 1"))

    def soon(self, seconds=2):
        """A time on the wire."""
        return int((time.time() + seconds) * 1000)

    def cursor(self, name="Rani"):
        return int(self.sql("SELECT max(seq) FROM workspace_counters"))

    def item(self, name, reason):
        """The newest item of a reason."""
        items = [it for it in self.server.inbox(name).values() if it["reason"] == reason]
        return max(items, key=lambda it: it["shown_at"])
