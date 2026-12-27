"""Messages that wait for their time, and reminders."""

from chat_stage import picture, tell, until
from two_apps import expect


def later(stage):
    rani = stage.person("Rani", "id", "dark")
    laptop = stage.start_laptop("en", "light")
    dewi = stage.person("Dewi", "id", "light")
    people = (rani, laptop, dewi)
    for scene in (planning, on_both, sending_now, while_away, thread_and_file, refused, reminder):
        tell(stage, scene)
        scene(stage, *people)
        stage.agree(*people)


def waiting(stage, words, most=15):
    """The message that waits with these words, on the server."""
    return int(until(lambda: stage.sql(
        f"SELECT id FROM scheduled_messages WHERE body = $q${words}$q$ AND deleted_at IS NULL"),
        f"{words!r} to wait", most=most))


def planning(stage, rani, laptop, dewi):
    """One for tomorrow morning from the menu, and one with a chosen time."""
    rani.go("umum")
    rani.do("click id:composer")
    rani.later("Selamat pagi, gudang buka jam delapan")
    rani.picture("kirim-nanti")
    first = rani.tell("find role:menuitem")["elements"][0]
    rani.pick(first["label"])
    waiting(stage, "Selamat pagi, gudang buka jam delapan")
    rani.rest(300)
    rani.picture("satu-terjadwal")
    rani.do("click id:composer")
    rani.later("Laporan minggu ini menyusul")
    rani.item("later.pick")
    rani.until("id:schedule")
    rani.do("click id:due-time")
    rani.do("key secondary-a")
    rani.do("type 16:30")
    rani.rest(200)
    rani.picture("pilih-waktu-kirim")
    rani.press("id:schedule")
    waiting(stage, "Laporan minggu ini menyusul")
    rani.press("id:drafts")
    rani.no_notices()
    rani.picture("daftar-terjadwal")
    rani.small_picture("daftar-terjadwal")


def on_both(stage, rani, laptop, dewi):
    """The other device has the same list, and changes the words and the time."""
    laptop.press("id:drafts")
    laptop.rest(300)
    laptop.picture("planned-on-both")
    one = waiting(stage, "Laporan minggu ini menyusul")
    laptop.press(f"id:waiting-{one}")
    laptop.rest(300)
    laptop.do("key secondary-a")
    laptop.do("type Laporan minggu ini menyusul besok")
    laptop.rest(200)
    laptop.picture("changing-one")
    laptop.do("key enter")
    expect(waiting(stage, "Laporan minggu ini menyusul besok") == one, "the same message")
    was = stage.sql(f"SELECT send_at FROM scheduled_messages WHERE id = {one}")
    laptop.do(f"move id:waiting-{one}")
    laptop.press(f"id:move-waiting-{one}")
    laptop.until("id:schedule")
    laptop.do("click id:due-time")
    laptop.do("key secondary-a")
    laptop.do("type 17:45")
    laptop.press("id:schedule")
    until(lambda: stage.sql(f"SELECT send_at FROM scheduled_messages WHERE id = {one}") != was,
          "the other time")
    until(lambda: "17.45" in str(rani.tell(f"find id:waiting-{one}")) or
          "17.45" in rani.seen(), "the other time on the first device")


def sending_now(stage, rani, laptop, dewi):
    """Sent now, deleted, and brought back."""
    first = waiting(stage, "Selamat pagi, gudang buka jam delapan")
    rani.do(f"move id:waiting-{first}")
    rani.press(f"id:cancel-waiting-{first}")
    until(lambda: stage.sql(f"SELECT deleted_at FROM scheduled_messages WHERE id = {first}"),
          "it to be deleted")
    laptop.until(f"id:waiting-{first}", False)
    rani.undo("undo-discard")
    laptop.until(f"id:waiting-{first}")
    rani.do(f"move id:waiting-{first}")
    rani.press(f"id:send-now-{first}")
    sent = stage.message("Selamat pagi, gudang buka jam delapan")
    expect(sent == first, "it keeps its ID")
    rani.rest(300)
    rani.picture("kirim-sekarang")
    laptop.until(f"id:waiting-{first}", False)
    dewi.go("umum")
    dewi.until(f"id:message-{first}")
    expect(not dewi.holds("menyusul besok"), "nobody hears of what waits")


def while_away(stage, rani, laptop, dewi):
    """It goes out once while no application of its writer runs."""
    one = waiting(stage, "Laporan minggu ini menyusul besok")
    rani.quit()
    laptop.quit()
    stage.tells("Rani", "move_scheduled", message=one, at=stage.soon(2))
    dewi.until(f"id:message-{one}")
    dewi.rest(300)
    dewi.picture("terkirim-saat-rani-pergi")
    expect(stage.sql(f"SELECT count(*) FROM messages WHERE id = {one}") == "1", "once")
    for person in (rani, laptop):
        person.begin()
        person.until(f"id:waiting-{one}", False)
    rani.go("umum")
    rani.until(f"id:message-{one}")


def thread_and_file(stage, rani, laptop, dewi):
    """A reply and a file wait as well."""
    parent = stage.message("Selamat pagi, gudang buka jam delapan")
    rani.act(parent, "chat.reply_in_thread")
    rani.until("id:thread")
    rani.do("type Kuncinya di pos satpam")
    rani.press("id:send-later nth=0")
    first = rani.tell("find role:menuitem")["elements"][0]
    rani.pick(first["label"])
    reply = waiting(stage, "Kuncinya di pos satpam")
    rani.rest(300)
    rani.picture("balasan-terjadwal")
    rani.press("id:close-panel")
    photo = stage.folder / "rak-baru.png"
    picture(photo, 640, 400, (30, 60, 110))
    rani.do("click id:composer")
    rani.attach(photo)
    rani.do("click id:composer")
    rani.later("Foto rak yang baru")
    rani.pick(rani.tell("find role:menuitem")["elements"][0]["label"])
    file = waiting(stage, "Foto rak yang baru", most=30)
    laptop.press("id:drafts")
    laptop.until(f"id:waiting-{file}")
    laptop.rest(300)
    laptop.picture("a-reply-and-a-file-wait")
    for it in (reply, file):
        stage.tells("Rani", "move_scheduled", message=it, at=stage.soon(1))
    dewi.until(f"id:message-{file}")
    until(lambda: stage.sql(f"SELECT thread_id FROM messages WHERE id = {reply}") == str(parent),
          "the reply in its thread")
    dewi.rest(1200)
    dewi.picture("foto-terjadwal-tiba")


def refused(stage, rani, laptop, dewi):
    """The place closes before the time. The words come back with the reason."""
    rani.go("keuangan")
    rani.do("click id:composer")
    rani.later("Anggaran sudah disetujui semua")
    rani.pick(rani.tell("find role:menuitem")["elements"][0]["label"])
    one = waiting(stage, "Anggaran sudah disetujui semua")
    rani.no_notices()
    stage.tells("Rani", "change_channel", conversation=stage.chat("keuangan"),
                to={"field": "archived", "is_archived": True})
    stage.tells("Rani", "move_scheduled", message=one, at=stage.soon(1))
    for person in (rani, laptop):
        person.until("id:delete-refused")
        person.rest(300)
    rani.picture("terjadwal-ditolak")
    laptop.picture("a-planned-one-refused")
    rani.small_picture("terjadwal-ditolak")
    rani.press("id:drafts")
    rani.until(f"id:waiting-{one}")
    rani.press("id:close-refused")
    rani.rest(300)
    rani.picture("yang-ditolak-di-daftar")
    expect(stage.sql(f"SELECT count(*) FROM messages WHERE id = {one}") == "0", "never sent")
    laptop.press("id:delete-refused")
    rani.until(f"id:waiting-{one}", False)
    stage.tells("Rani", "change_channel", conversation=stage.chat("keuangan"),
                to={"field": "archived", "is_archived": False})


def reminder(stage, rani, laptop, dewi):
    """/ingatkan asks what, for when, and the server reminds."""
    rani.go("umum")
    rani.do("click id:composer")
    rani.do("type /ingatkan")
    rani.rest(200)
    rani.picture("perintah-ingatkan")
    rani.do("key enter")
    rani.until("id:create-task")
    rani.do("type Telepon pemasok palet")
    rani.rest(200)
    rani.picture("pengingat-baru")
    rani.press("id:create-task")
    task = stage.task("Telepon pemasok palet")
    expect(stage.sql(f"SELECT due_on IS NOT NULL FROM tasks WHERE id = {task}") == "t",
           "it has a day")
    rani.no_notices()
    laptop.settings("appearance")
    rani.settings("appearance")
    # Its morning is this one.
    stage.tells("Rani", "change_task", task=task,
                to={"field": "dates", "value": {"due": {"day": stage.today()}}})
    for person in (rani, laptop):
        person.until("id:open-news")
        person.rest(300)
    rani.picture("pengingat-tiba")
    laptop.picture("the-reminder")
    rani.press("id:open-news")
    rani.until("id:task-details")
