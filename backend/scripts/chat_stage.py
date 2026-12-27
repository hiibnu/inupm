"""What the stages of `chat.py` share: the words of the interface, files to send,
a person at an application, and a server with everybody who uses it."""

import json
import random
import re
import struct
import time
import zlib

from two_apps import BACKEND, LATER, App, Server, by_key, find, sql, wrong_items

LOCALES = BACKEND.parent / "client-desktop/locales"
# People who do not wait for a second longer than they have to.
SOON = 5


def words_of(locale):
    """The words of the interface, such as `keep.pin`. The files are flat enough
    to be read without a parser."""
    found, section = {}, None
    for line in (LOCALES / f"{locale}.yml").read_text().splitlines():
        if top := re.fullmatch(r"(\w+):", line):
            section = top[1]
        elif entry := re.fullmatch(r'  (\w+): "(.*)"', line):
            found[f"{section}.{entry[1]}"] = entry[2].replace('\\"', '"')
    return found


WORDS = {locale: words_of(locale) for locale in ("id", "en")}


def until(look, words, most=15):
    end = time.monotonic() + most
    while not (found := look()):
        if time.monotonic() > end:
            raise RuntimeError(f"waited in vain for {words}")
        time.sleep(0.05)
    return found


def label(words):
    return json.dumps(f"label:{words}", ensure_ascii=False)


# Files to send


def picture(path, width, height, hue):
    """A hilly picture, so that a wrong crop or size is seen."""
    rows = bytearray()
    for y in range(height):
        rows.append(0)
        for x in range(width):
            hill = height * (0.55 + 0.2 * ((x / width * 3) % 1 - 0.5) ** 2 * 4)
            light = 230 - 90 * y // height if y < hill else 90
            rows += bytes(min(255, light + part) for part in hue) if y < hill else \
                bytes((60 + hue[1], 130 - hue[0] // 2, 90))
    chunks = [
        (b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)),
        # What a camera writes, and nobody else may read of a photo.
        (b"tEXt", b"GPS\0-6.2088, 106.8456"),
        (b"IDAT", zlib.compress(bytes(rows))),
        (b"IEND", b""),
    ]
    data = b"\x89PNG\r\n\x1a\n"
    for kind, body in chunks:
        data += struct.pack(">I", len(body)) + kind + body
        data += struct.pack(">I", zlib.crc32(kind + body))
    path.write_bytes(data)
    return path


def noise(path, size):
    path.write_bytes(random.Random(size).randbytes(size))
    return path


# The applications


class Person(App):
    def __init__(self, stage, name, locale, appearance):
        super().__init__(stage.server, name, stage.folder)
        self.stage, self.locale, self.words = stage, locale, WORDS[locale]
        self.shots = stage.shots
        (self.data / "preferences").write_text(f"appearance={appearance}\nlocale={locale}\n")

    def begin(self):
        self.start()
        self.until("role:button label:umum", most=30)

    def picture(self, name):
        self.stage.count += 1
        return self.shot(f"{self.stage.name}-{self.stage.count:02}-{name}-{self.locale}")

    def small_picture(self, name):
        """In the smallest window, which has no room for the sidebar."""
        self.do("resize 960 640")
        self.picture(f"{name}-kecil")
        self.do("resize 1440 900")
        self.rest()

    def say_word(self, key, **values):
        """What the interface says, with its values."""
        found = self.words[key]
        for name, value in values.items():
            found = found.replace(f"%{{{name}}}", str(value))
        return label(found)

    def rest(self, millis=250):
        self.do(f"wait {millis}")

    def press(self, selector):
        self.do(f"click {selector}")
        self.rest()

    def has(self, selector):
        return self.tell(f"find {selector}")["count"] > 0

    def one(self, selector):
        return self.tell(f"find {selector}")["elements"][0]

    def fill(self, key, words):
        self.do(f"click role:textinput {self.say_word(key)}")
        self.do("key secondary-a")
        self.do(f"type {words}")
        self.rest()

    def write(self, words):
        """In the field that has the keyboard."""
        self.do(f"type {words}")
        self.do("key enter")

    def item(self, key, **values):
        """An entry of the menu that is open."""
        self.press(f"role:menuitem {self.say_word(key, **values)}")

    def act(self, message, key):
        """Something from the menu of a message."""
        self.do(f"move id:message-{message}")
        self.press(f"id:more-{message}")
        self.item(key)

    def react(self, message, kind):
        self.do(f"move id:message-{message}")
        self.press(f"id:add-reaction-{message}")
        self.press(f"id:react-{kind}")

    def attach(self, *paths):
        """The script plays the window of the system."""
        (self.system / "chosen").write_text("\n".join(map(str, paths)))
        self.press("id:attach-files")

    def heard(self):
        """What the notifications say."""
        return " ".join(it["label"] or "" for it in self.tell("find role:alert")["elements"])


class Stage:
    """One server with the people of one part of the script."""

    person_kind = Person
    server_kind = Server

    def __init__(self, name, folder, admin, shots):
        self.name, self.folder, self.shots, self.count = name, folder / name, shots, 0
        self.folder.mkdir(parents=True)
        self.server = self.server_kind(self.folder, admin)
        self.people = []

    def person(self, *about, **more):
        person = self.person_kind(self, *about, **more)
        self.people.append(person)
        person.begin()
        return person

    def sql(self, words):
        return sql(self.server.url, words)

    def message(self, words, nth=0):
        """The ID of what someone said, when it is on the server."""
        look = f"SELECT id FROM messages WHERE body = $q${words}$q$ ORDER BY id DESC OFFSET {nth}"
        found = until(lambda: self.sql(f"{look} LIMIT 1"), f"{words!r} on the server")
        return int(found)

    def member(self, name):
        return self.server.people[name]["member"]

    def chat(self, name):
        return find(self.server, "Rani", "conversation", name=name)["id"]

    def close(self):
        for person in self.people:
            person.kill()
        self.server.drop()

    def agree(self, *people, most=30):
        """Waits until nothing waits, and every copy says what the server says."""
        end = time.monotonic() + most
        while wrong := [it for person in people for it in self.differences(person)]:
            if time.monotonic() > end:
                raise RuntimeError("not the same in the end: " + "; ".join(wrong)[:1500])
            time.sleep(0.2)

    def differences(self, person):
        copy, records = person.copy(), self.server.records(person.name)
        if copy["queue"]:
            yield f"{person.name}: {len(copy['queue'])} batches wait"
        yield from wrong_items(self.server, person)
        base = by_key(copy["base"])
        for key, it in records.items():
            if base.get(key) != it:
                yield f"{person.name}: {key}: {base.get(key)} is not {it}"
        # More than a new copy gets: older messages, and those held apart.
        more = base.keys() - records.keys()
        for key in more:
            if key[0] not in ("message", *LATER):
                yield f"{person.name}: {key} is only here"
        texts = dict(line.split("|", 1) for line in self.sql(
            "SELECT id, coalesce(body, '') FROM messages WHERE deleted_at IS NULL").splitlines()
            if "|" in line)
        for _, message in (key for key in more if key[0] == "message"):
            text = base["message", message]["content"].get("body")
            if text is not None and texts.get(str(message)) != text:
                yield f"{person.name}: {text!r} is not what the server has"


def tell(stage, scene):
    print(f"{stage.name}: {' '.join(scene.__doc__.split())}", flush=True)
