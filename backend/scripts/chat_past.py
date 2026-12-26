"""A long history: loading it in parts, going back to a message, and searching."""

from chat_stage import tell, until
from two_apps import expect, find

LONG = 3_000


def past(stage):
    history(stage)
    rani = stage.person("Rani", "id", "light")
    dewi = stage.person("Dewi", "en", "dark")
    for scene in (reading_back, going_to_a_pin, searching, searching_here, jumping,
                  searching_offline, twice_at_once):
        tell(stage, scene)
        scene(stage, rani, dewi)
        stage.agree(rani, dewi)


def history(stage, count=LONG):
    """Years of messages in the channel for everybody, written before anyone
    looks, so no application is told of them. The oldest one is pinned."""
    stage.sql(f"""
        WITH place AS (
            SELECT c.workspace_id, c.id, w.r, w.d FROM conversations c JOIN (
                SELECT workspace_id, min(id) FILTER (WHERE name = 'Rani') AS r,
                    min(id) FILTER (WHERE name = 'Dewi') AS d
                FROM members GROUP BY workspace_id
            ) w USING (workspace_id)
            WHERE c.name = 'umum' AND w.r IS NOT NULL
        ), said AS (
            INSERT INTO messages (workspace_id, id, conversation_id, position, author_id,
                sent_at, body)
            SELECT workspace_id, 1000 + n, id, n, CASE WHEN n / 3 % 2 = 0 THEN r ELSE d END,
                now() - ({count} - n) * interval '20 minutes',
                CASE WHEN n = 1 THEN 'Selamat datang di kanal ini'
                    WHEN n % 25 = 0 THEN 'Jadwal kapal ke Makassar nomor ' || n
                    ELSE 'Catatan harian nomor ' || n END
            FROM place, generate_series(1, {count}) AS n
            RETURNING workspace_id, id, conversation_id, author_id, position
        ), counted AS (
            UPDATE conversations c SET last_position = {count} FROM place p
            WHERE c.workspace_id = p.workspace_id AND c.id = p.id
        ), seen AS (
            UPDATE conversation_members i SET seen_position = {count} FROM place p
            WHERE i.workspace_id = p.workspace_id AND i.conversation_id = p.id
        )
        INSERT INTO pins (workspace_id, message_id, conversation_id, pinned_by, at)
        SELECT workspace_id, id, conversation_id, author_id, now() FROM said WHERE position = 1
    """)


def held(person):
    """How many messages the copy on the disk has."""
    return sum(it["record"] == "message" for it in person.copy()["base"])


def oldest(person, last):
    """The first message of the history on the screen, `last` or before it."""
    found = next(it for it in range(last, 1000, -3) if person.has(f"id:message-{it}"))
    while person.has(f"id:message-{found - 1}"):
        found -= 1
    return found


def up(person, top):
    person.do(f"scroll id:message-{top} 0 1500")
    person.rest(120)
    return oldest(person, top)


def to_newest(person):
    person.press(f"role:button {person.say_word('chat.latest')}")


def reading_back(stage, rani, dewi):
    """Rani scrolls up, and the history comes in parts. The line is slow once."""
    rani.go("umum")
    rani.until(f"id:message-{1000 + LONG}")
    until(lambda: any((rani.data / "sync").glob("*.json")), "the copy")
    expect(held(rani) < LONG / 5, f"only the end is there: {held(rani)}")
    rani.picture("akhir-obrolan")
    rani.line.hold()
    top = oldest(rani, 1000 + LONG)
    for _ in range(12):
        top = up(rani, top)
    rani.until("id:earlier")
    rani.rest(300)
    rani.picture("memuat-yang-lama")
    rani.small_picture("memuat-yang-lama")
    rani.line.release()
    before = top
    for _ in range(12):
        top = up(rani, top)
    expect(top < before, "older ones came")
    rani.picture("di-atas")
    dewi.go("umum")
    dewi.write("Pesan baru selagi Rani membaca yang lama")
    new = stage.message("Pesan baru selagi Rani membaca yang lama")
    place = rani.one(f"id:message-{top}")["bounds"]
    rani.rest(800)
    expect(rani.one(f"id:message-{top}")["bounds"] == place, "the reader is not moved")
    rani.picture("pesan-baru-di-bawah")
    to_newest(rani)
    rani.until(f"id:message-{new}")


def going_to_a_pin(stage, rani, dewi):
    """Dewi goes to the very first message, and back to the newest."""
    dewi.press("id:chat-pins")
    dewi.rest(600)
    dewi.picture("old-pin")
    dewi.press("id:pinned-1001")
    dewi.until("id:message-1001")
    dewi.rest(500)
    dewi.picture("the-first-message")
    to_newest(dewi)
    dewi.until(f"id:message-{stage.message('Pesan baru selagi Rani membaca yang lama')}")


def says(person):
    """The line below the field of the search."""
    return person.one("id:search-summary")["label"]


def searching(stage, rani, dewi):
    """The server finds what this computer does not hold, a page at a time."""
    rani.do("key cmd-shift-f")
    rani.until("id:search")
    rani.do("type kapal makassar")
    rani.until("id:more-results")
    rani.rest(500)
    rani.picture("hasil-pencarian")
    rani.small_picture("hasil-pencarian")
    first = says(rani)
    expect(str(LONG // 25) in first, f"all of them are counted: {first}")
    rani.do("key secondary-a")
    rani.do("type kapal 25")
    rani.rest(600)
    rani.picture("hasil-sedikit")
    rani.do("key secondary-a")
    # Signs only part words. As a pattern, these would find far more.
    rani.do("type 100%_")
    rani.rest(1200)
    count = says(rani)
    expect(count.startswith("13 "), f"100, 1000 to 1009, 1100, 2100: {count}")
    rani.do("key secondary-a")
    rani.do("type kapal terbang")
    rani.rest(1200)
    expect(says(rani).startswith("0 ") or says(rani) == rani.words["search.nothing"],
           f"nothing: {says(rani)}")
    rani.picture("tanpa-hasil")


def searching_here(stage, rani, dewi):
    """Dewi looks for a word in the open conversation."""
    dewi.go("umum")
    dewi.do("key cmd-f")
    dewi.until("id:find-bar")
    dewi.do("type makassar")
    dewi.until("id:find-count")
    dewi.rest(1200)
    dewi.picture("find-in-chat")
    count = dewi.one("id:find-count")["label"]
    expect(str(LONG // 25) in count, f"all of them are counted: {count}")
    for _ in range(4):
        dewi.press("id:find-older")
    dewi.rest(900)
    dewi.picture("find-older")
    dewi.press("id:find-close")


def jumping(stage, rani, dewi):
    """Cmd+K finds an old message, too."""
    dewi.do("key cmd-k")
    dewi.until("id:switcher")
    dewi.do("type selamat datang")
    dewi.rest(1200)
    dewi.picture("jump")
    dewi.do("key enter")
    dewi.until("id:message-1001")


def searching_offline(stage, rani, dewi):
    """Without a line the search says that it knows only a part."""
    rani.go("umum")
    rani.line.cut()
    rani.until("id:connection-line")
    rani.do("key cmd-shift-f")
    rani.rest()
    rani.do("key secondary-a")
    rani.do("type catatan")
    rani.rest(1200)
    rani.picture("cari-offline")
    expect(rani.words["search.only_loaded"] in says(rani), f"it says so: {says(rani)}")
    rani.do("key escape")
    rani.do("key cmd-k")
    rani.do("type catatan")
    rani.until("id:switcher-note")
    rani.picture("lompat-offline")
    # The first one clears the field.
    rani.do("key escape")
    rani.do("key escape")
    rani.rest()
    rani.go("umum")
    rani.until("id:connection-line")
    rani.line.mend()
    rani.until("id:connection-line", False, most=60)


def twice_at_once(stage, rani, dewi):
    """Both start the same chat and the same channel without a line. In the end
    there is one chat, and nobody's words are lost."""
    for person, other in ((rani, "Dewi"), (dewi, "Rani")):
        person.line.cut()
        person.until("id:connection-line")
        person.press("id:new-chat")
        person.do(f"type {other}")
        person.do("key enter")
        person.press("id:confirm-form")
        person.rest(300)
        person.write(f"Halo {other}")
        person.do("key cmd-shift-l")
        person.rest()
        person.press("id:create-channel")
        person.fill("channel.name", "acara")
        person.press("id:confirm-form")
        person.rest(300)
        person.write(f"Acara menurut {person.name}")
    rani.line.mend()
    stage.message("Acara menurut Rani")
    dewi.line.mend()
    stage.message("Halo Rani")
    until(lambda: not rani.copy()["queue"], "Rani's changes", 60)
    dewi.rest(1500)
    dewi.picture("the-name-was-taken")
    expect(stage.sql("SELECT count(*) FROM conversations WHERE kind = 'direct'") == "1", "one chat")
    expect(stage.sql("SELECT count(*) FROM conversations WHERE name = 'acara'") == "1",
           "one channel")
    chat = int(stage.sql("SELECT id FROM conversations WHERE kind = 'direct'"))
    for person in (rani, dewi):
        person.press(f"id:conversation-{chat}")
        for name in ("Dewi", "Rani"):
            person.until(f"id:message-{stage.message(f'Halo {name}')}")
    rani.picture("satu-obrolan")
    expect(find(stage.server, "Dewi", "conversation", name="acara") is not None, "it is there")
    kept = b"".join(it.read_bytes() for it in dewi.data.rglob("*") if it.is_file())
    expect(b"Acara menurut Dewi" in kept, "her words are not lost")
