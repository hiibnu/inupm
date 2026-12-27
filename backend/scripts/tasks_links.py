"""Tasks and chat, what is private, moving, and working without a line."""

import json

from chat_stage import picture, tell, until
from tasks_panel import comment
from two_apps import expect, find

GOODS = "Gudang"


def links(stage):
    rani = stage.person("Rani", "id", "light")
    dewi = stage.person("Dewi", "en", "dark")
    # Budi is a guest, who sees the channel and no project.
    stage.server.command("Rani", {"command": "set_access", "member": stage.member("Budi"),
                                  "to": "guest"})
    budi = stage.person("Budi", "id", "light")
    for scene in (from_a_message, attaching, sharing, private, into_private, moving, copying,
                  without_a_line, refused, killed):
        tell(stage, scene)
        scene(stage, rani, dewi, budi)
        stage.agree(rani, dewi, budi)


def record(stage, who, **about):
    return find(stage.server, who, "task", **about)


def from_a_message(stage, rani, dewi, budi):
    """Dewi makes a task of what Rani said. The message says so to those who may
    see the task."""
    rani.say("umum", "Atap gudang bocor di sisi utara")
    message = stage.message("Atap gudang bocor di sisi utara")
    dewi.go("umum")
    dewi.act(message, "chat.make_task")
    dewi.press("id:new-task-project")
    dewi.pick(GOODS)
    dewi.rest(200)
    dewi.picture("task-from-a-message")
    dewi.press("id:create-task")
    until(lambda: stage.sql(f"SELECT task_id FROM messages WHERE id = {message}")
          == str(stage.task("Atap gudang bocor di sisi utara")), "the link")
    dewi.rest(500)
    dewi.picture("message-with-its-task")
    rani.rest(400)
    rani.picture("pesan-dengan-tugas")
    budi.go("umum")
    budi.rest(400)
    budi.picture("pesan-tanpa-tugas-bagi-tamu")
    task = stage.task("Atap gudang bocor di sisi utara")
    expect(not budi.holds(str(task)), "Budi hears nothing of the task")
    expect(str(task) in json.dumps(find(stage.server, "Rani", "message", id=message)), "Rani does")
    rani.go(GOODS)
    rani.panel("Atap gudang bocor")
    rani.until(f"id:talk-{message}")
    rani.bring(f"id:talk-{message}")
    rani.rest(300)
    rani.picture("di-obrolan")


def attaching(stage, rani, dewi, budi):
    """A second message goes to the same task, off it, and on it again."""
    budi.say("umum", "Fotonya menyusul siang ini")
    message = stage.message("Fotonya menyusul siang ini")
    dewi.until(f"id:message-{message}")
    dewi.act(message, "attach.action")
    dewi.do("type atap")
    dewi.rest(300)
    dewi.picture("attach-to-a-task")
    dewi.do("key enter")
    rani.until(f"id:talk-{message}")
    dewi.undo("undo-attach")
    rani.until(f"id:talk-{message}", False)
    expect(stage.sql(f"SELECT task_id IS NULL FROM messages WHERE id = {message}") == "t", "off")


def sharing(stage, rani, dewi, budi):
    """Rani shares the task in the channel. Budi sees that there is one, and
    nothing of it."""
    rani.press_in("id:share-task")
    rani.rest(200)
    rani.do("type umum")
    rani.rest(200)
    rani.do("key enter")
    rani.rest(200)
    rani.do("type Tolong lihat yang ini")
    rani.rest(200)
    rani.picture("bagikan-tugas")
    rani.press("id:confirm-form")
    message = stage.message("Tolong lihat yang ini")
    for person in (dewi, budi):
        person.until(f"id:message-{message}")
        person.rest(500)
    dewi.picture("shared-task")
    budi.picture("tugas-dibagikan-bagi-tamu")
    seen = json.dumps(find(stage.server, "Budi", "message", id=message))
    task = stage.task("Atap gudang bocor di sisi utara")
    expect(str(task) not in seen and "GD-" not in seen, "the server names it to nobody else")
    # Its state follows in the chat.
    rani.press_in("id:task-status")
    rani.item("status.in_progress")
    until(lambda: dewi.has(f"id:message-{message}"), "the message")
    dewi.press("id:tab-tasks")
    dewi.rest(600)
    dewi.picture("tasks-of-the-channel")
    dewi.press("id:tab-messages")


def private(stage, rani, dewi, budi):
    """Rani has a task of her own, with a tag and a step nobody hears of."""
    rani.close_panel()
    rani.go("Pribadi")
    rani.make("Cari kado untuk Dewi")
    rani.panel("Cari kado untuk Dewi")
    rani.add_in("task.add_step", "Tanya Budi soal hobinya")
    rani.press_in("id:task-tags")
    rani.do("type kejutan")
    rani.rest(150)
    rani.do("key enter")
    rani.do("key escape")
    rani.comment("Mungkin buku masak")
    comment(stage, "Mungkin buku masak")
    until(lambda: stage.sql("SELECT count(*) FROM tags WHERE keeper_id IS NOT NULL") == "1",
          "a private tag")
    rani.rest(400)
    rani.picture("tugas-pribadi")
    rani.small_picture("tugas-pribadi")
    expect(not rani.has("id:share-task"), "it cannot be shared")
    stage.agree(rani, dewi)
    for words in ("kado", "hobinya", "kejutan", "buku masak"):
        for person in (dewi, budi):
            expect(not person.holds(words), f"{person.name} hears nothing of {words}")
            expect(words not in json.dumps(list(stage.server.records(person.name).values())),
                   f"nor from the server of {words}")
    expect(not dewi.holds("kejutan"), "nor of its tag")


def into_private(stage, rani, dewi, budi):
    """Rani's own task becomes private while Dewi reads it, and comes back."""
    rani.go(GOODS)
    rani.make("Rencana cuti")
    dewi.go(GOODS)
    dewi.panel("Rencana cuti")
    rani.panel("Rencana cuti")
    dewi.rest(300)
    task = stage.task("Rencana cuti")
    rani.press_in("id:task-project")
    rani.pick("Pribadi")
    until(lambda: not dewi.holds("Rencana cuti"), "Dewi to lose it")
    dewi.until_row("Rencana cuti", False)
    dewi.rest(400)
    dewi.picture("a-task-became-private")
    expect(not dewi.has("id:task-details"), "and its panel closed")
    rani.rest(300)
    rani.picture("menjadi-pribadi")
    rani.undo("undo-place")
    dewi.until_row("Rencana cuti")
    expect(stage.task("Rencana cuti") == task, "the same task")


def moving(stage, rani, dewi, budi):
    """A whole goes to another project with its parts. The old key still finds
    it."""
    rani.close_panel()
    rani.press("id:projects-menu")
    rani.item("project.create")
    rani.do("type Perawatan")
    rani.do("key enter")
    rani.rest(500)
    rani.go(GOODS)
    rani.panel("Atap gudang bocor")
    rani.add_in("task.add_subtask", "Sewa tangga")
    old = record(stage, "Rani", title="Atap gudang bocor di sisi utara")
    rani.press_in("id:task-project")
    rani.rest(200)
    rani.picture("pindah-proyek")
    rani.pick("Perawatan")
    there = find(stage.server, "Rani", "project", name="Perawatan")["id"]
    until(lambda: record(stage, "Dewi", id=old["id"])["project"] == there, "it to move")
    until(lambda: record(stage, "Dewi", title="Sewa tangga")["project"] == there, "its part too")
    rani.rest(400)
    rani.picture("sudah-pindah")
    dewi.do("key cmd-k")
    dewi.rest(200)
    dewi.do(f"type GD-{old['number']}")
    dewi.rest(400)
    dewi.picture("the-old-key-finds-it")
    dewi.do("key enter")
    dewi.until("id:task-details")
    expect(dewi.has("id:go-to-parent") is False, "the whole itself")
    dewi.close_panel()


def copying(stage, rani, dewi, budi):
    """A copy with its parts is one decision."""
    rani.press_in("id:duplicate-task")
    rani.item("task.duplicate_whole")
    rani.rest(500)
    rani.picture("duplikat")
    until(lambda: stage.sql("SELECT count(*) FROM tasks WHERE title = 'Sewa tangga'"
                            " AND deleted_at IS NULL") == "2", "the part twice")
    rani.undo("undo-duplicate")
    until(lambda: stage.sql("SELECT count(*) FROM tasks WHERE title = 'Sewa tangga'"
                            " AND deleted_at IS NULL") == "1", "and once")


def without_a_line(stage, rani, dewi, budi):
    """Rani works on without a connection, on a new project too, and the
    application is killed. All of it arrives once."""
    photo = picture(stage.folder / "Tangga.png", 400, 300, (30, 30, 60))
    rani.line.cut()
    rani.go("umum")
    rani.until("id:connection-line")
    rani.press("id:projects-menu")
    rani.item("project.create")
    rani.do("type Kantor cabang")
    rani.do("key enter")
    rani.rest(500)
    rani.press("id:first-task")
    rani.do("type Cari lokasi")
    rani.do("key enter")
    rani.rest(300)
    rani.panel("Cari lokasi")
    rani.add_in("task.add_step", "Survei tiga tempat", "Tanya harga sewa")
    rani.press_in("id:task-tags")
    rani.do("type cabang")
    rani.rest(150)
    rani.do("key enter")
    rani.do("key escape")
    rani.comment("Saya mulai dari Depok")
    rani.do("click id:composer")
    rani.attach(photo)
    rani.write("Ini salah satunya")
    rani.rest(500)
    rani.do("scroll id:task-details 0 -2000")
    rani.rest(300)
    rani.picture("tanpa-koneksi")
    rani.press_in("id:toggle-history")
    rani.rest(400)
    rani.do("scroll id:task-details 0 -2000")
    rani.rest(200)
    rani.picture("riwayat-tanpa-koneksi")
    rani.kill()
    rani.start()
    rani.until("role:button label:umum")
    rani.go("Kantor cabang")
    rani.panel("Cari lokasi")
    rani.rest(300)
    rani.picture("mulai-lagi-tanpa-koneksi")
    rani.line.mend()
    stage.agree(rani, dewi, budi, most=60)
    for table, column, words in (("projects", "name", "Kantor cabang"),
                                 ("tasks", "title", "Cari lokasi"),
                                 ("task_steps", "text", "Survei tiga tempat"),
                                 ("tags", "name", "cabang"),
                                 ("comments", "body", "Saya mulai dari Depok"),
                                 ("comments", "body", "Ini salah satunya")):
        count = stage.sql(f"SELECT count(*) FROM {table} WHERE {column} = '{words}'")
        expect(count == "1", f"{words!r} once, not {count}")
    dewi.go("Kantor cabang")
    dewi.panel("Cari lokasi")
    last = f"id:comment-{comment(stage, 'Ini salah satunya')}"
    dewi.until(last)
    dewi.rest(600)
    dewi.bring(last)
    dewi.picture("arrived-from-offline")


def refused(stage, rani, dewi, budi):
    """Dewi writes on a task that Rani deletes meanwhile, and gets her words
    back."""
    dewi.line.cut()
    dewi.comment("Harga di Depok naik bulan depan")
    dewi.add_in("task.add_step", "Bandingkan dengan Bogor")
    dewi.rest(300)
    rani.press_in("id:delete-task")
    until(lambda: stage.sql("SELECT deleted_at IS NOT NULL FROM tasks"
                            " WHERE title = 'Cari lokasi'") == "t", "it to go")
    dewi.line.mend()
    dewi.until("id:copy-refused", most=60)
    dewi.rest(500)
    dewi.picture("refused")

    def kept():
        words = json.dumps(dewi.copy()["unsent"])
        return "Harga di Depok" in words and "Bogor" in words

    # The copy is saved a moment after the notice.
    until(kept, "her words to be kept")
    dewi.small_picture("refused")
    # A notice for each of the two.
    for left in (1, 0):
        dewi.press("id:copy-refused nth=0")
        until(lambda count=left: len(dewi.copy()["unsent"]) == count, "words to be let go")
        dewi.rest(600)


def killed(stage, rani, dewi, budi, times=5):
    """The application dies at another moment each time, while tasks go out."""
    rani.go(GOODS)
    for number in range(times):
        rani.press("id:new-task-button")
        rani.do(f"type Mati {number}")
        rani.do("key enter")
        rani.rest(number * 30)
        rani.kill()
        rani.start()
        rani.until("role:button label:umum")
        rani.go(GOODS)
    stage.agree(rani, dewi, budi)
    most = stage.sql("SELECT coalesce(max(n), 0) FROM (SELECT count(*) n FROM tasks"
                     " WHERE title LIKE 'Mati %' GROUP BY title) counts")
    expect(int(most) <= 1, "no task twice")
    numbers = stage.sql("SELECT count(*) - count(DISTINCT (project_id, number)) FROM task_keys")
    expect(numbers == "0", "no number twice")
