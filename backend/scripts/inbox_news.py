"""What reaches a person: every kind of news, notices, reading on two devices,
putting off, and being left alone."""

from chat_stage import tell, until
from inbox_stage import LAPTOP
from two_apps import expect

MEETING = "Rapat stok pindah ke jam tiga"


def news(stage):
    before_anyone_looks(stage)
    rani = stage.person("Rani", "id", "light")
    laptop = stage.start_laptop("en", "dark")
    dewi = stage.person("Dewi", "id", "dark")
    people = (rani, laptop, dewi)
    for scene in (every_kind, one_notice, on_both, filtering, putting_off, clearing, many_at_once,
                  muting, by_keyword, left_alone, by_the_week, losing_sight, nothing_left):
        tell(stage, scene)
        scene(stage, *people)
        stage.agree(*people)


def before_anyone_looks(stage):
    """The server was off for three mornings: what became late meanwhile is told
    once, and what is due only for today."""
    day = stage.today()
    stage.gives("Budi", "Rani", "Bayar sewa gudang", day)
    stage.gives("Budi", "Rani", "Kirim laporan pajak", day - 2)
    stage.gives("Budi", "Rani", "Sudah lama lewat", day - 9)
    stage.server.stop()
    stage.sql("DELETE FROM inbox_items")
    stage.sql("UPDATE workspaces SET dates_told_on = dates_told_on - 3")
    stage.server.start()
    until(lambda: stage.sql("SELECT string_agg(reason, ' ' ORDER BY reason) FROM inbox_items")
          == "due overdue", "one item for each date")


def every_kind(stage, rani, laptop, dewi):
    """Mentions, replies, tasks, comments, reactions, and dates come together,
    and what is about the same thing is one row."""
    rani.say("umum", MEETING)
    meeting = stage.message(MEETING)
    rani.go("Gudang")
    # It would lie over the button.
    rani.no_notices()
    rani.make("Hitung palet kayu")
    rani.settings("appearance")
    dewi.go("umum")
    dewi.act(meeting, "chat.reply_in_thread")
    dewi.until("id:thread")
    dewi.write("Siap, saya kabari sopirnya")
    stage.message("Siap, saya kabari sopirnya")
    dewi.press("id:close-panel")
    stage.says("Budi", "umum", "Saya ikut juga", thread=meeting)
    dewi.say("umum", "@Rani tolong cek kunci gudang, ya")
    stage.message("@Rani tolong cek kunci gudang, ya")
    stage.says("Budi", "umum", "@kanal besok listrik padam sampai jam sepuluh")
    stage.tells("Budi", "react", message=meeting, emoji={"kind": "drawn", "name": "agree"},
                is_on=True)
    stage.gives("Budi", "Rani", "Pesan lampu cadangan")
    stage.comments("Budi", "Hitung palet kayu", "Yang di rak belakang ikut dihitung?")
    for person in (rani, laptop):
        person.inbox()
        for words in ("cek kunci gudang", "listrik padam", "Pesan lampu", "rak belakang",
                      "Bayar sewa", "laporan pajak", "ikut juga"):
            person.row(words)
        person.no_notices()
    expect(not rani.has_row("Sudah lama"), "nothing older floods anyone")
    others = rani.say_word("inbox.others", count=2)[7:-1]
    expect(others in rani.row("ikut juga")["label"], "two replies and a reaction are one row")
    rani.picture("inbox-semua-jenis")
    laptop.picture("inbox-with-every-kind")
    rani.small_picture("inbox")


def one_notice(stage, rani, laptop, dewi):
    """Something new is said aloud once, and leads to where it was said."""
    rani.settings("appearance")
    laptop.go("Gudang")
    dewi.write("@Rani kuncinya ada di meja saya")
    said = stage.message("@Rani kuncinya ada di meja saya")
    for person in (rani, laptop):
        person.until("id:open-news")
    rani.rest(300)
    rani.picture("satu-pemberitahuan")
    laptop.picture("one-notice")
    expect(rani.titles()[0].startswith("("), f"the window says how much waits: {rani.titles()}")
    rani.press("id:open-news")
    rani.until(f"id:message-{said}")
    rani.rest(300)
    rani.picture("dari-pemberitahuan-ke-pesan")
    laptop.no_notices()
    # Neither a new line nor a new start says it again.
    laptop.go("keuangan")
    laptop.line.cut()
    laptop.until("id:connection-line")
    laptop.line.mend()
    laptop.until("id:connection-line", False, most=60)
    laptop.kill()
    laptop.begin()
    laptop.rest(1500)
    expect(not laptop.has("id:open-news"), "nothing is said twice")


def on_both(stage, rani, laptop, dewi):
    """What is read on one device is read on the other, also from the place
    itself, and the badge goes with it."""
    for person in (rani, laptop):
        person.inbox()
    unread = laptop.say_word("nav.unread")[7:-1]
    expect(laptop.row("Pesan lampu")["label"].startswith(unread), "it is unread")
    rani.press(f"id:{rani.row_id('Pesan lampu')}")
    rani.until("id:task-details")
    until(lambda: not laptop.row("Pesan lampu")["label"].startswith(unread), "read on both")
    rani.rest(300)
    rani.picture("kabar-dibuka-di-samping")
    rani.small_picture("kabar-dibuka")
    rani.press("id:close-panel")
    rani.go("umum")
    rani.rest(500)
    rani.press("id:drafts")
    until(lambda: stage.sql("SELECT count(*) FROM inbox_items WHERE reason = 'mention'"
                            " AND NOT is_read") in ("0", "1"), "the mentions to be read")
    laptop.rest(400)
    laptop.picture("read-on-the-other-device")
    laptop.act_on("Pesan lampu", "inbox-read")
    rani.inbox()
    until(lambda: rani.row("Pesan lampu")["label"].startswith("Belum"), "unread on both")


def filtering(stage, rani, laptop, dewi):
    """Only mentions, and only what is about tasks."""
    rani.inbox("mentions")
    rani.row("listrik padam")
    expect(not rani.has_row("Pesan lampu"), "no task among the mentions")
    rani.picture("hanya-sebutan")
    rani.inbox("tasks")
    rani.row("Pesan lampu")
    expect(not rani.has_row("listrik padam"), "no message among the tasks")
    rani.picture("hanya-tugas")


def putting_off(stage, rani, laptop, dewi):
    """A row waits for its time on both devices, and the server brings it back."""
    rani.inbox()
    laptop.inbox("later")
    rani.act_on("Pesan lampu", "inbox-later")
    rani.rest(200)
    rani.picture("ingatkan-nanti")
    rani.item("inbox.in_an_hour")
    rani.gone("Pesan lampu")
    laptop.row("Pesan lampu")
    laptop.picture("put-off")
    rani.inbox("later")
    rani.row("Pesan lampu")
    rani.rest(200)
    rani.picture("ditunda")
    rani.settings("appearance")
    laptop.no_notices()
    # The time passes sooner than an hour, as if a third device said so.
    waiting = stage.item("Rani", "assigned")
    stage.tells("Rani", "put_off", items=[waiting["id"]], until=stage.soon(2),
                up_to=stage.cursor())
    laptop.gone("Pesan lampu")
    rani.until("id:open-news")
    rani.rest(300)
    rani.picture("kabar-kembali")
    laptop.inbox()
    laptop.row("Pesan lampu")
    rani.no_notices()


def clearing(stage, rani, laptop, dewi):
    """Cleared on one device, gone on both, and taken back."""
    rani.inbox()
    laptop.inbox()
    laptop.act_on("rak belakang", "inbox-clear")
    rani.gone("rak belakang")
    laptop.rest(300)
    laptop.picture("cleared-with-a-way-back")
    laptop.do("key cmd-z")
    rani.row("rak belakang")
    rani.press("id:clear-read")
    rani.rest(400)
    rani.picture("yang-dibaca-dibersihkan")
    rani.do("key cmd-z")
    rani.rest(200)


def many_at_once(stage, rani, laptop, dewi):
    """A device that was away says how much came, in one notice."""
    rani.go("keuangan")
    rani.no_notices()
    rani.line.cut()
    rani.until("id:connection-line")
    for number in range(1, 6):
        stage.says("Budi", "umum", f"@Rani palet nomor {number} rusak")
    stage.message("@Rani palet nomor 5 rusak")
    rani.line.mend()
    rani.until("id:open-inbox", most=60)
    rani.rest(300)
    expect(not rani.has("id:open-news"), "one summary and not many")
    rani.picture("beberapa-sekaligus")
    rani.press("id:open-inbox")
    rani.row("palet nomor 5")
    rani.no_notices()
    laptop.no_notices()


def muting(stage, rani, laptop, dewi):
    """A muted conversation says nothing aloud on any device. The news is there."""
    umum = stage.chat("umum")
    rani.settings("appearance")
    rani.menu_of(f"id:conversation-{umum}")
    rani.into("notify.title")
    rani.picture("menu-notifikasi")
    rani.item("notify.nothing")
    until(lambda: stage.sql(f"SELECT attention FROM chat_choices WHERE conversation_id = {umum}")
          == "nothing", "the choice on the server")
    stage.agree(rani, laptop)
    stage.says("Budi", "umum", "@Rani ini tidak usah dibunyikan")
    laptop.inbox()
    laptop.row("tidak usah dibunyikan")
    for person in (rani, laptop):
        person.rest(800)
        expect(not person.has("id:open-news"), f"{person.name} says nothing aloud")
    rani.picture("obrolan-dibisukan")
    laptop.press("id:chat")
    laptop.rest(200)
    laptop.picture("muted-on-the-other-device")
    rani.settings("notifications")
    rani.rest(300)
    rani.picture("pengaturan-notifikasi")
    rani.do(f"scroll {rani.say_word('settings.news_all')} 0 -600")
    rani.rest(300)
    rani.picture("pengaturan-notifikasi-lanjutan")
    laptop.settings("notifications")
    laptop.small_picture("notification-settings")
    rani.menu_of(f"id:conversation-{umum}")
    rani.into("notify.title")
    rani.item("notify.all")
    until(lambda: stage.sql("SELECT count(*) FROM chat_choices WHERE attention <> 'all'") == "0",
          "everything to be heard again")
    stage.agree(rani, laptop)


def by_keyword(stage, rani, laptop, dewi):
    """A word that Rani chose calls her like her name. Dewi learns nothing."""
    rani.settings("notifications")
    rani.do(f"scroll {rani.say_word('settings.news_all')} 0 -400")
    rani.do(f"click role:textinput {rani.say_word('settings.keywords')}")
    rani.write("forklift")
    until(lambda: stage.sql("SELECT word FROM keywords") == "forklift", "the keyword")
    rani.rest(300)
    rani.picture("kata-kunci")
    rani.go("Gudang")
    dewi.go("umum")
    dewi.write("Forklift sudah selesai diservis")
    laptop.inbox("mentions")
    laptop.row("selesai diservis")
    rani.until("id:open-news")
    expect(not dewi.holds("forklift"), "nobody hears of the keyword")
    rani.no_notices()
    laptop.no_notices()


def left_alone(stage, rani, laptop, dewi):
    """While Rani wants to be left alone, notices are held and Dewi sees a moon.
    At the end there is one notice."""
    rani.settings("notifications")
    rani.press("id:quiet.half_hour")
    until(lambda: stage.sql("SELECT count(*) FROM member_settings WHERE quiet_until IS NOT NULL")
          == "1", "the pause")
    dewi.write("@Rani ada tamu di lobi")
    stage.says("Budi", "umum", "@Rani paket sudah sampai")
    laptop.inbox()
    laptop.row("paket sudah sampai")
    for person in (rani, laptop):
        person.rest(800)
        expect(not person.has("id:open-news"), f"{person.name} stays quiet")
    rani.rest(300)
    rani.picture("jangan-ganggu")
    laptop.picture("held-but-in-the-inbox")
    expect("(" not in rani.titles()[0], f"the title says nothing: {rani.titles()}")
    member = next(it for (kind, _), it in stage.server.records("Dewi").items()
                  if kind == "member" and it["id"] == stage.member("Rani"))
    expect("quiet_until" not in str(member) and "is_quiet" in str(member), "only that it is so")
    dewi.press("id:new-chat")
    dewi.do("type Rani")
    dewi.do("key enter")
    dewi.press("id:confirm-form")
    dewi.rest(400)
    dewi.picture("rekan-tidak-mau-diganggu")
    # It ends sooner than in half an hour.
    stage.tells("Rani", "set_quiet", until=stage.soon(3))
    for person in (rani, laptop):
        person.until("id:open-inbox")
    rani.rest(300)
    rani.picture("setelah-jangan-ganggu")
    until(lambda: "is_quiet" not in str(next(
        it for (kind, _), it in stage.server.records("Dewi").items()
        if kind == "member" and it["id"] == stage.member("Rani"))), "the moon to go")
    dewi.rest(400)
    dewi.picture("rekan-bisa-diganggu-lagi")
    for person in (rani, laptop):
        person.no_notices()


def by_the_week(stage, rani, laptop, dewi):
    """The hours of every week are the same on both devices."""
    rani.settings("notifications")
    laptop.settings("notifications")
    rani.press(f"role:switch {rani.say_word('settings.quiet_week')}")
    laptop.until("id:quiet-from")
    rani.rest(300)
    rani.picture("jam-mingguan")
    laptop.press("id:quiet-day-5")
    until(lambda: stage.sql("SELECT quiet_days & 32 FROM member_settings") == "32", "Saturday")
    laptop.rest(200)
    laptop.picture("weekly-hours")
    rani.press(f"role:switch {rani.say_word('settings.quiet_week')}")
    laptop.until("id:quiet-from", False)


def losing_sight(stage, rani, laptop, dewi):
    """What is about a place that Dewi loses goes from her inbox and her counts."""
    rani.say("keuangan", "@Dewi angka gaji sudah siap")
    dewi.inbox()
    dewi.row("angka gaji")
    stage.agree(dewi)
    dewi.no_notices()
    stage.tells("Rani", "remove_from_channel", conversation=stage.chat("keuangan"),
                member=stage.member("Dewi"))
    dewi.gone("angka gaji")
    stage.agree(dewi)
    expect(not dewi.holds("angka gaji"), "not a word of it stays")


def nothing_left(stage, rani, laptop, dewi):
    """An inbox with nothing in it, and nothing put off."""
    rani.inbox()
    laptop.inbox("later")
    items = [it for it in stage.server.inbox("Rani").values()]
    stage.tells("Rani", "mark_inbox", items=[it["id"] for it in items], is_read=True,
                up_to=stage.cursor())
    rani.until(f"role:button {rani.say_word('nav.inbox')}")
    rani.press("id:clear-read")
    until(lambda: not stage.server.inbox("Rani"), "nothing to be left")
    rani.no_notices()
    rani.picture("inbox-kosong")
    laptop.picture("nothing-put-off")
    rani.small_picture("inbox-kosong")
    expect("(" not in rani.titles()[0], f"nothing waits: {rani.titles()}")
