"""The panel of a task: steps, comments, files, relations, tags, repeating."""

import json

from chat_files import bytes_of, file_id
from chat_stage import noise, picture, tell, until
from two_apps import expect, find

GOODS = "Gudang"


def panel(stage):
    rani = stage.person("Rani", "id", "light")
    dewi = stage.person("Dewi", "en", "dark")
    stage.desk = stage.folder / "desk"
    stage.desk.mkdir()
    for person in (rani, dewi):
        person.go(GOODS)
    for title in ("Pindah gudang", "Pesan rak baru", "Cat lantai", "Ukur ruangan",
                  "Laporan stok"):
        rani.make(title)
    for scene in (steps, describing, commenting, comment_files, task_files, helping, relating,
                  parts, tags, managing_tags, repeating, history, finding):
        tell(stage, scene)
        scene(stage, rani, dewi)
        stage.agree(rani, dewi)
        same_comments(stage, rani, dewi)


def record(stage, title):
    return find(stage.server, "Rani", "task", title=title).get("details", {})


def same_comments(stage, *people):
    """The open panels show the comments that the server has, in its order."""
    task = stage.task("Pindah gudang")
    there = stage.sql(f"SELECT id FROM comments WHERE task_id = {task} AND deleted_at IS NULL"
                      " ORDER BY position").split()

    def shown(person):
        buttons = person.tell("find role:button")["elements"]
        names = [it["path"][-1] for it in buttons]
        return [it.removeprefix("comment-more-") for it in names if it.startswith("comment-more-")]
    for person in people:
        if person.on == "Pindah gudang":
            until(lambda who=person: shown(who) == there, f"the comments of {person.name}")


def step_id(stage, words):
    return until(lambda: stage.sql(f"SELECT id FROM task_steps WHERE text = '{words}'"
                                   " AND deleted_at IS NULL"), words)


def open_both(stage, title, *people):
    for person in people:
        person.panel(title)
        person.on = title
        person.until("id:task-details")


def steps(stage, rani, dewi):
    """Both add steps to the same task, tick, give away, reorder, and delete."""
    open_both(stage, "Pindah gudang", rani, dewi)
    rani.add_in("task.add_step", "Minta tiga penawaran", "Setujui biaya", "Pesan truk")
    dewi.add_in("task.add_step", "Label semua rak")
    for words in ("Minta tiga penawaran", "Label semua rak"):
        for person in (rani, dewi):
            person.until(f"id:step-row-{step_id(stage, words)}")
    first, cost = step_id(stage, "Minta tiga penawaran"), step_id(stage, "Setujui biaya")
    # One ticks while the other one gives another step to somebody.
    dewi.press_in(f"id:step-{first}")
    rani.bring(f"id:step-row-{cost}")
    rani.press(f"id:step-more-{cost}")
    rani.do(f"move role:menuitem {rani.say_word('step.owner')}")
    rani.rest(500)
    rani.picture("langkah-dipegang")
    rani.pick("Dewi")
    rani.press_in(f"id:step-more-{cost}")
    rani.do(f"move role:menuitem {rani.say_word('task.due')}")
    rani.rest(500)
    rani.item("date.tomorrow")
    until(lambda: stage.sql(f"SELECT owner_id = {stage.member('Dewi')} AND due_on IS NOT NULL"
                            f" FROM task_steps WHERE id = {cost}") == "t", "owner and day")
    until(lambda: stage.sql(f"SELECT is_done FROM task_steps WHERE id = {first}") == "t", "done")
    rani.press_in(f"id:step-row-{first}")
    until(lambda: stage.sql(f"SELECT is_done FROM task_steps WHERE id = {first}") == "f", "open")
    dewi.press_in(f"id:step-{first}")
    until(lambda: stage.sql(f"SELECT is_done FROM task_steps WHERE id = {first}") == "t", "done")
    truck = step_id(stage, "Pesan truk")
    rani.press_in(f"id:step-more-{truck}")
    rani.item("task.delete_step")
    dewi.until(f"id:step-row-{truck}", False)
    rani.undo("undo-delete-step")
    dewi.until(f"id:step-row-{truck}")
    order = [it["text"] for it in record(stage, "Pindah gudang")["steps"]]
    expect(order == ["Minta tiga penawaran", "Setujui biaya", "Pesan truk", "Label semua rak"],
           f"at its old place: {order}")
    rani.rest(400)
    rani.picture("langkah")
    dewi.bring(f"id:step-row-{truck}")
    dewi.picture("steps-of-the-other")


def describing(stage, rani, dewi):
    """Rani writes a description, which Dewi reads."""
    rani.press_in("id:add-description")
    rani.do("type Pindah ke gudang baru di *Bekasi* sebelum akhir bulan.")
    rani.do("key cmd-enter")
    task = stage.task("Pindah gudang")
    until(lambda: "Bekasi" in stage.sql(f"SELECT description FROM tasks WHERE id = {task}"),
          "the description")
    dewi.until("id:edit-description")


def comment(stage, words):
    return until(lambda: stage.sql(
        f"SELECT id FROM comments WHERE body = $q${words}$q$ AND deleted_at IS NULL"), words)


def commenting(stage, rani, dewi):
    """They talk about the task, answer, react, change, and take back."""
    rani.comment("Penawaran pertama sudah masuk, Rp12 juta")
    first = comment(stage, "Penawaran pertama sudah masuk, Rp12 juta")
    dewi.until(f"id:comment-{first}")
    dewi.bring(f"id:comment-{first}")
    dewi.do(f"move id:comment-{first}")
    dewi.press(f"id:answer-comment-{first}")
    dewi.rest(300)
    dewi.picture("answering-a-comment")
    dewi.write("Mahal. Kita tunggu dua lagi")
    answer = comment(stage, "Mahal. Kita tunggu dua lagi")
    expect(stage.sql(f"SELECT answers_id FROM comments WHERE id = {answer}") == first, "an answer")
    rani.until(f"id:answered-by-{answer}")
    rani.bring(f"id:comment-{answer}")
    rani.do(f"move id:comment-{answer}")
    rani.press(f"id:add-reaction-comment-{answer}")
    rani.press("id:react-Agree")
    until(lambda: stage.sql("SELECT count(*) FROM comment_reactions") == "1", "a reaction")
    rani.press_in(f"id:comment-more-{first}")
    rani.item("task.edit_comment")
    rani.do("key secondary-a")
    rani.do("type Penawaran pertama sudah masuk, Rp11 juta")
    rani.do("key enter")
    comment(stage, "Penawaran pertama sudah masuk, Rp11 juta")
    rani.press_in(f"id:comment-more-{first}")
    rani.item("task.delete_comment")
    dewi.until(f"id:comment-{first}", False)
    dewi.rest(500)
    dewi.picture("answered-comment-is-gone")
    rani.undo("undo-delete-comment")
    dewi.until(f"id:comment-{first}")
    rani.bring(f"id:comment-{answer}")
    rani.rest(400)
    rani.picture("komentar")
    dewi.small_picture("comments")
    expect(record(stage, "Pindah gudang")["comments"] == 2, "two are counted")


def comment_files(stage, rani, dewi):
    """A comment with a picture arrives once its file is up there."""
    photo = picture(stage.desk / "Denah.png", 800, 500, (15, 50, 45))
    rani.do("click id:composer")
    rani.attach(photo)
    rani.write("Ini denahnya")
    denah = comment(stage, "Ini denahnya")
    dewi.until(f"id:comment-{denah}")
    dewi.bring(f"id:comment-{denah}")
    dewi.rest(1500)
    dewi.picture("comment-with-a-picture")
    expect(bytes_of(stage, "Dewi", file_id(stage, photo.name)), "she may read it")
    expect(bytes_of(stage, "Sari", file_id(stage, photo.name)) is None, "another company not")


def task_files(stage, rani, dewi):
    """Files at the task itself, one taken off and brought back."""
    offer = noise(stage.desk / "Penawaran.pdf", 400_000)
    (dewi.system / "chosen").write_text(str(offer))
    dewi.press_in("id:add-task-files")
    file = file_id(stage, offer.name)
    rani.until(f"id:file-{file}")
    rani.bring(f"id:file-{file}")
    rani.rest(500)
    rani.picture("file-tugas")
    rani.do(f"move id:file-{file}")
    rani.press(f"id:file-menu-{file}")
    rani.rest(200)
    rani.picture("menu-file-tugas")
    rani.item("files.remove")
    dewi.until(f"id:file-{file}", False)
    rani.undo("undo-remove-file")
    dewi.until(f"id:file-{file}")
    expect(len(record(stage, "Pindah gudang")["files"]) == 1, "one file")


def helping(stage, rani, dewi):
    """Rani asks Dewi and Budi to help."""
    rani.press_in("id:task-helpers")
    rani.press(f"id:person-{stage.member('Dewi')}")
    rani.press(f"id:person-{stage.member('Budi')}")
    rani.rest(200)
    rani.picture("dibantu")
    rani.press("id:confirm-form")
    until(lambda: len(record(stage, "Pindah gudang").get("helpers", [])) == 2, "two helpers")
    dewi.until("role:button \"label:Helped by: Dewi, Budi\"")
    dewi.press("id:my-tasks")
    dewi.until_row("Pindah gudang")
    dewi.rest(400)
    dewi.picture("my-tasks-with-one-i-help")
    dewi.go(GOODS)


def block(person, title, by):
    open_both(person.stage, title, person)
    person.press_in("id:relate-task")
    person.press("id:relate-as-blocked")
    person.do(f"type {by}")
    person.rest(300)


def relating(stage, rani, dewi):
    """One waits for another, which waits for a third. A circle is refused in
    words."""
    block(rani, "Pindah gudang", "Pesan rak")
    rani.picture("tautkan")
    rani.do("key enter")
    until(lambda: record(stage, "Pindah gudang").get("relations"), "a relation")
    block(dewi, "Pesan rak baru", "Ukur ruangan")
    dewi.do("key enter")
    until(lambda: len(record(stage, "Pesan rak baru").get("relations", [])) == 2, "the next one")
    stage.agree(rani, dewi)
    block(dewi, "Ukur ruangan", "Pindah gudang")
    dewi.do("key enter")
    dewi.until("id:relation-problem")
    dewi.rest(300)
    dewi.picture("a-circle-is-refused")
    expect(len(record(stage, "Ukur ruangan")["relations"]) == 1, "no second one")
    dewi.press("id:close")
    rani.bring(f"id:relation-{stage.task('Pesan rak baru')}")
    rani.rest(300)
    rani.picture("tugas-terkait")


def parts(stage, rani, dewi):
    """Subtasks: new ones, one made of a step, and a task that joins."""
    open_both(stage, "Pindah gudang", dewi)
    rani.add_in("task.add_subtask", "Sewa truk", "Asuransi barang")
    truck = step_id(stage, "Pesan truk")
    rani.press_in(f"id:step-more-{truck}")
    rani.item("step.to_subtask")
    rani.rest(400)
    whole = stage.task("Pindah gudang")
    until(lambda: stage.sql(f"SELECT count(*) FROM tasks WHERE whole_id = {whole}"
                            " AND deleted_at IS NULL") == "3", "three parts")
    dewi.until(f"id:subtask-{stage.task('Sewa truk')}")
    rani.panel("Cat lantai")
    rani.on = "Cat lantai"
    rani.press_in("id:join-task")
    rani.rest(300)
    rani.picture("jadikan-subtugas")
    rani.do("type Pindah gudang")
    rani.rest(200)
    rani.do("key enter")
    until(lambda: stage.sql(f"SELECT count(*) FROM tasks WHERE whole_id = {whole}") >= "4", "four")
    rani.rest(400)
    rani.picture("menjadi-subtugas")
    rani.press_in("id:leave-parent")
    until(lambda: not record(stage, "Cat lantai").get("whole"), "it to leave")
    dewi.bring(f"id:subtask-{stage.task('Sewa truk')}")
    dewi.rest(300)
    dewi.picture("subtasks")
    open_both(stage, "Pindah gudang", rani)


def tags(stage, rani, dewi):
    """Both make the same tag at the same moment, and it is one."""
    open_both(stage, "Laporan stok", rani, dewi)
    for person, word in ((rani, "Mendesak"), (dewi, "mendesak")):
        person.line.hold()
        person.press_in("id:task-tags")
        person.do(f"type {word}")
        person.rest(200)
        person.do("key enter")
        person.rest(200)
    rani.picture("pilih-tag")
    for person in (rani, dewi):
        person.line.release()
        person.do("key escape")
    stage.agree(rani, dewi)
    expect(stage.sql("SELECT count(*) FROM tags WHERE merged_into IS NULL"
                     " AND deleted_at IS NULL") == "1", "one tag")
    expect(len(record(stage, "Laporan stok")["tags"]) == 1, "once on the task")
    open_both(stage, "Pindah gudang", rani, dewi)
    rani.press_in("id:task-tags")
    for word in ("logistik", "logistic", "mendesak"):
        rani.do(f"type {word}")
        rani.rest(150)
        rani.do("key enter")
        rani.rest(150)
    rani.do("key escape")
    until(lambda: len(record(stage, "Pindah gudang")["tags"]) == 3, "three tags")


def managing_tags(stage, rani, dewi):
    """Rani merges two, and renames and colours what is left."""
    rani.press_in("id:task-tags")
    rani.press("id:manage-tags-0")
    rani.rest(400)
    rani.picture("kelola-tag")
    wrong = stage.sql("SELECT id FROM tags WHERE name = 'logistic'")
    right = stage.sql("SELECT id FROM tags WHERE name = 'logistik'")
    rani.press(f"id:tag-row-{wrong}")
    rani.rest(200)
    rani.picture("ubah-tag")
    rani.press("id:merge-tag")
    rani.pick("logistik")
    until(lambda: stage.sql(f"SELECT merged_into FROM tags WHERE id = {wrong}") == right, "merged")
    rani.rest(300)
    rani.press(f"id:tag-row-{right}")
    # The first colour comes from the ID, and choosing it again changes nothing.
    other = (int(stage.sql(f"SELECT color FROM tags WHERE id = {right}")) + 1) % 6
    rani.press(f"role:radiobutton {rani.say_word(f'tag.color_{other}')}")
    until(lambda: stage.sql(f"SELECT color FROM tags WHERE id = {right}") == str(other), "colour")
    rani.rest(300)
    rani.small_picture("kelola-tag")
    rani.press("id:close")
    # The task keeps what was put on it, so that a merge can be undone.
    expect(len(record(stage, "Pindah gudang")["tags"]) == 3, "the three are kept")
    dewi.rest(400)
    dewi.bring("id:task-tags")
    dewi.picture("tags-after-the-merge")


def repeating(stage, rani, dewi):
    """Both finish a repeating task at once. The server makes one next task,
    which goes again when it is opened."""
    open_both(stage, "Laporan stok", rani, dewi)
    rani.press_in("id:task-due")
    rani.item("date.today")
    rani.press_in("id:task-due")
    rani.item("repeat.menu")
    rani.rest(400)
    rani.picture("ulangi")
    rani.item("repeat.weekly")
    dewi.until("id:task-repeat")
    stage.agree(rani, dewi)
    for person in (rani, dewi):
        person.line.hold()
        person.press_in("id:task-status")
        person.item("status.done")
        person.rest(300)
    rani.picture("selesai-menunggu-server")
    for person in (rani, dewi):
        person.line.release()
    rani.until("id:go-to-next")
    dewi.until("id:go-to-next")
    look = "SELECT count(*) FROM tasks WHERE title = 'Laporan stok' AND deleted_at IS NULL"
    expect(stage.sql(look) == "2", "one next task")
    rani.bring("id:go-to-next")
    rani.rest(300)
    rani.picture("dilanjutkan-di")
    dewi.press_in("id:task-status")
    dewi.item("status.in_progress")
    until(lambda: stage.sql(look) == "1", "the next one to go")
    rani.until("id:task-repeat")
    rani.press_in("id:task-status")
    rani.item("status.done")
    rani.until("id:go-to-next")
    expect(stage.sql(look) == "2", "it is made again")
    rani.press_in("id:go-to-next")
    rani.rest(400)
    rani.picture("tugas-berikutnya")


def history(stage, rani, dewi):
    """Who did what, as the server wrote it."""
    open_both(stage, "Pindah gudang", rani, dewi)
    for person in (rani, dewi):
        person.press_in("id:toggle-history")
        person.rest(700)
        person.do("scroll id:task-details 0 -350")
        person.rest(200)
    rani.picture("riwayat")
    dewi.picture("history")
    rani.press_in("id:task-priority")
    rani.item("priority.urgent")
    until(lambda: stage.sql("SELECT count(*) FROM task_changes WHERE what->>'what' = 'priority'")
          == "1", "an entry")
    told = json.dumps(stage.sql("SELECT string_agg(what::text, ' ') FROM task_changes"))
    expect("Bekasi" not in told, "the words of a description are in no history")


def finding(stage, rani, dewi):
    """Dewi looks for words in comments, which her computer has not loaded."""
    dewi.quit()
    dewi.begin()
    # Only those that her inbox is about are. This one was before she took part.
    expect(not dewi.holds("Penawaran pertama"), "other comments are not in the copy")
    dewi.do("key cmd-shift-f")
    dewi.rest(400)
    dewi.press("id:find-comments")
    dewi.do("type penawaran pertama")
    dewi.rest(900)
    dewi.picture("search-in-comments")
    # From here to a comment that is not on this computer.
    dewi.press("role:listboxoption")
    dewi.until(f"id:comment-{comment(stage, 'Penawaran pertama sudah masuk, Rp11 juta')}")
    dewi.rest(500)
    dewi.picture("found-comment-opened")
