"""What belongs to one person on every device, teams, and work without a line."""

from chat_stage import tell, until
from two_apps import expect


def own(stage):
    more_people(stage)
    rani = stage.person("Rani", "id", "light")
    laptop = stage.start_laptop("en", "dark")
    dewi = stage.person("Dewi", "id", "dark")
    people = (rani, laptop, dewi)
    for scene in (a_team, team_called, half_written, written_twice, places, views, offline,
                  two_refused, nobody_else):
        tell(stage, scene)
        scene(stage, *people)
        stage.agree(*people)


def more_people(stage):
    """So many that calling all of them asks first."""
    for name in ("Agus", "Citra", "Eko", "Fitri"):
        stage.sql(f"""
            WITH account AS (INSERT INTO accounts DEFAULT VALUES RETURNING id),
                 member AS (INSERT INTO members (workspace_id, account_id, name)
                            SELECT w.id, account.id, '{name}' FROM workspaces w, account
                            WHERE w.name = 'Rakit' RETURNING workspace_id, id)
            INSERT INTO conversation_members (workspace_id, conversation_id, member_id, place)
            SELECT member.workspace_id, c.id, member.id, 1000 + member.id
            FROM member JOIN conversations c
              ON c.workspace_id = member.workspace_id AND c.name = 'umum'""")


def a_team(stage, rani, laptop, dewi):
    """Made, changed, deleted, and brought back. Everyone sees it."""
    rani.settings("teams")
    rani.picture("belum-ada-tim")
    rani.press("id:new-team")
    rani.do("type Tim Lapangan")
    rani.do(f"click role:textinput {rani.say_word('channel.find_people')}")
    rani.do("type Dewi")
    rani.do("key enter")
    rani.do("type Agus")
    rani.do("key enter")
    rani.rest(200)
    rani.picture("tim-baru")
    rani.press("id:confirm-form")
    team = int(until(lambda: stage.sql("SELECT id FROM teams WHERE deleted_at IS NULL"),
                     "the team"))
    for person in (laptop, dewi):
        person.settings("teams")
        person.until(f"id:team-{team}")
    rani.press(f"id:edit-team-{team}")
    rani.rest(200)
    rani.picture("ubah-tim")
    rani.do(f"click role:textinput {rani.say_word('channel.find_people')}")
    rani.do("type Budi")
    rani.do("key enter")
    rani.press("id:confirm-form")
    until(lambda: stage.sql("SELECT count(*) FROM team_members") == "4", "Budi in the team")
    rani.no_notices()
    rani.picture("tim-tersimpan")
    laptop.picture("the-team")
    laptop.small_picture("the-team")
    rani.press(f"id:delete-team-{team}")
    dewi.until(f"id:team-{team}", False)
    rani.rest(200)
    rani.picture("tim-dihapus")
    rani.undo("undo-team")
    dewi.until(f"id:team-{team}")


def team_called(stage, rani, laptop, dewi):
    """A team is called like a person. Before a crowd is called there is a question."""
    name = stage.sql("SELECT name FROM teams")
    rani.go("umum")
    rani.do("click id:composer")
    rani.do(f"type @{name[:3]}")
    rani.rest(300)
    rani.picture("menyebut-tim")
    rani.do("key enter")
    rani.do("type besok kumpul di gudang")
    rani.do("key enter")
    dewi.until("id:open-news")
    dewi.rest(300)
    dewi.picture("tim-dipanggil")
    expect(stage.sql("SELECT count(*) FROM inbox_items") == "3", "one for each in the team but Rani")
    dewi.press("id:open-news")
    dewi.rest(300)
    dewi.picture("panggilan-tim-di-obrolan")
    rani.do("click id:composer")
    rani.write("@kanal semua dokumen paling lambat Jumat")
    rani.until("id:crowd-question")
    rani.rest(200)
    rani.picture("tanya-sebelum-memanggil-banyak-orang")
    rani.small_picture("tanya-sebelum-memanggil")
    expect(stage.sql("SELECT count(*) FROM inbox_items") == "3", "nobody was called yet")
    rani.press("id:crowd-back")
    rani.until("id:crowd-question", False)
    rani.do("key enter")
    rani.until("id:crowd-question")
    rani.press("id:send nth=0")
    until(lambda: stage.sql("SELECT count(*) FROM inbox_items") == "9", "everyone but Rani")
    dewi.no_notices()


def half_written(stage, rani, laptop, dewi):
    """Begun on one device, finished on the other."""
    rani.do("click id:composer")
    rani.do("type Daftar belanja: lakban, spidol")
    until(lambda: stage.sql("SELECT body FROM drafts") == "Daftar belanja: lakban, spidol",
          "the draft on the server", most=30)
    rani.picture("draf-dimulai")
    laptop.press("id:drafts")
    laptop.rest(300)
    laptop.picture("the-draft-on-the-other-device")
    laptop.go("umum")
    laptop.rest(400)
    laptop.do("click id:composer")
    laptop.do("key secondary-down")
    laptop.do("type , dan tali")
    laptop.rest(200)
    laptop.picture("draft-finished-here")
    laptop.do("key enter")
    stage.message("Daftar belanja: lakban, spidol, dan tali")
    until(lambda: stage.sql("SELECT count(*) FROM drafts WHERE body <> ''") == "0",
          "no draft to be left", most=30)
    rani.press("id:drafts")
    rani.rest(400)
    rani.picture("tidak-ada-draf-lagi")
    rani.go("umum")
    rani.do("click id:composer")
    # An empty field: nothing of the draft is in what comes next.
    rani.write("Sudah saya catat")
    stage.message("Sudah saya catat")


def written_twice(stage, rani, laptop, dewi):
    """Both wrote without a line. Nothing is lost, and Rani decides."""
    laptop.go("umum")
    for person in (rani, laptop):
        person.line.cut()
        person.until("id:connection-line")
    rani.do("click id:composer")
    rani.do("type Kalimat dari komputer kantor")
    laptop.do("click id:composer")
    laptop.do("type Kalimat dari laptop di jalan")
    # Long enough for each to keep it.
    rani.rest(3500)
    rani.line.mend()
    until(lambda: stage.sql("SELECT body FROM drafts WHERE body <> ''")
          == "Kalimat dari komputer kantor", "the first words", most=60)
    laptop.line.mend()
    first = until(lambda: next((it for it in (laptop, rani) if it.has("id:other-words")), None),
                  "the other words", most=60)
    first.rest(300)
    first.picture("dua-teks-berbeda")
    first.small_picture("dua-teks-berbeda")
    first.press("id:insert-other")
    first.until("id:other-words", False)
    first.rest(300)
    first.picture("teks-lain-disisipkan")
    first.do("key enter")
    sent = until(lambda: stage.sql("SELECT body FROM messages WHERE body LIKE '%komputer kantor%'"
                                   " AND body LIKE '%laptop di jalan%'"), "both in one message")
    expect(len(sent) > 50, "none of the words is lost")
    until(lambda: stage.sql("SELECT count(*) FROM drafts WHERE body <> ''") == "0",
          "no draft to be left", most=30)


def places(stage, rani, laptop, dewi):
    """Stars, sections, and their order are the same on both devices."""
    umum, keuangan = stage.chat("umum"), stage.chat("keuangan")
    rani.menu_of(f"id:conversation-{keuangan}")
    rani.item("sidebar.star")
    laptop.until("id:starred-heading-0")
    laptop.menu_of(f"id:conversation-{umum}")
    laptop.into("sidebar.move")
    laptop.item("sidebar.new_section")
    laptop.do("type Setiap hari")
    laptop.rest(200)
    laptop.picture("new-section")
    laptop.press("id:confirm-form")
    section = int(until(lambda: stage.sql("SELECT id FROM sections WHERE name = 'Setiap hari'"),
                        "the section"))
    rani.until(f"id:section-heading-{section}")
    rani.press("id:channels-menu")
    rani.item("sidebar.new_section")
    rani.do("type Jarang")
    rani.press("id:confirm-form")
    second = int(until(lambda: stage.sql("SELECT id FROM sections WHERE name = 'Jarang'"),
                       "the second section"))
    laptop.until(f"id:section-heading-{second}")

    def order(person):
        tops = {it: person.one(f"id:section-heading-{it}")["bounds"]["y"]
                for it in (section, second)}
        return sorted(tops, key=tops.get)
    was = order(rani)
    expect(was == order(laptop), "the same order")
    rani.right(f"id:section-heading-{was[1]}")
    rani.item("sidebar.up")
    until(lambda: order(laptop) == order(rani) == was[::-1], "the new order on both")
    rani.picture("bintang-dan-bagian")
    laptop.picture("stars-and-sections")
    rani.right(f"id:section-heading-{second}")
    rani.item("sidebar.delete")
    laptop.until(f"id:section-heading-{second}", False)
    rani.rest(200)
    rani.picture("bagian-dihapus")
    rani.undo("undo-delete-section")
    laptop.until(f"id:section-heading-{second}")


def views(stage, rani, laptop, dewi):
    """A saved view of a project."""
    stage.gives("Budi", "Rani", "Periksa rem truk")
    rani.go("Gudang")
    laptop.go("Gudang")
    rani.no_notices()
    rani.layout("board")
    rani.press("id:task-views")
    rani.picture("tampilan-diubah")
    rani.item("view.save_as")
    rani.do("type Papan mingguan")
    rani.rest(200)
    rani.picture("simpan-tampilan")
    rani.press("id:confirm-name")
    until(lambda: stage.sql("SELECT name FROM saved_views") == "Papan mingguan", "the view")
    laptop.no_notices()
    laptop.press("id:task-views")
    laptop.rest(200)
    laptop.picture("the-view-on-the-other-device")
    laptop.pick("Papan mingguan")
    laptop.rest(400)
    laptop.picture("the-view-chosen")


def offline(stage, rani, laptop, dewi):
    """Personal things that are done without a line reach the other device."""
    umum = stage.chat("umum")
    rani.go("umum")
    rani.line.cut()
    rani.until("id:connection-line")
    rani.menu_of(f"id:conversation-{umum}")
    rani.item("sidebar.star")
    rani.do("click id:composer")
    rani.later("Ini ditulis tanpa sambungan")
    rani.pick(rani.tell("find role:menuitem")["elements"][0]["label"])
    rani.settings("notifications")
    rani.press("id:quiet.hour")
    rani.rest(300)
    rani.picture("tanpa-sambungan")
    rani.press("id:drafts")
    rani.rest(300)
    rani.picture("terjadwal-tanpa-sambungan")
    stage.says("Dewi", "umum", "@Rani masih di luar?")
    rani.line.mend()
    until(lambda: stage.sql("SELECT count(*) FROM scheduled_messages WHERE deleted_at IS NULL")
          == "1", "the planned one on the server", most=60)
    until(lambda: stage.sql("SELECT is_starred FROM chat_choices WHERE conversation_id ="
                            f" {umum}") == "t", "the star")
    paused = "SELECT count(*) FROM member_settings WHERE quiet_until IS NOT NULL"
    until(lambda: stage.sql(paused) == "1", "the pause")
    laptop.press("id:drafts")
    laptop.rest(400)
    laptop.picture("arrived-from-offline")
    rani.settings("notifications")
    rani.press("id:end-quiet")
    until(lambda: stage.sql(paused) == "0", "the end of the pause")
    rani.no_notices()
    laptop.no_notices()


def two_refused(stage, rani, laptop, dewi):
    """Two things that the server does not take are told apart, with the words
    of each."""
    other = stage.new_id()
    stage.tells("Rani", "create_channel", id=other, name="truk", is_private=False)
    rani.until(f"id:conversation-{other}")
    rani.go("truk")
    rani.line.cut()
    rani.until("id:connection-line")
    rani.do("click id:composer")
    rani.write("Rem truk nomor dua sudah diganti")
    rani.go("keuangan")
    rani.do("click id:composer")
    rani.write("Tagihan listrik sudah dibayar, buktinya ada di map biru")
    for chat in (other, stage.chat("keuangan")):
        stage.tells("Rani", "change_channel", conversation=chat,
                    to={"field": "archived", "is_archived": True})
    rani.settings("appearance")
    rani.line.mend()
    until(lambda: rani.tell("find id:copy-refused").get("count") == 2, "two refusals", most=60)
    rani.rest(300)
    rani.picture("dua-penolakan")
    rani.small_picture("dua-penolakan")
    rani.press("id:close-refused nth=0")
    until(lambda: rani.tell("find id:copy-refused").get("count") == 1, "one to be left")
    rani.press("id:close-refused")
    rani.until("id:copy-refused", False)


def nobody_else(stage, rani, laptop, dewi):
    """Not one word of what is only Rani's is on the computer of a colleague."""
    for words in ("Setiap hari", "Jarang", "Papan mingguan", "tanpa sambungan",
                  "Rem truk nomor dua"):
        expect(rani.holds(words) or words.startswith("Rem"), f"{words} at Rani")
        expect(not dewi.holds(words), f"{words} at Dewi")
