"""Projects: making one, its settings, the ways to look at it, templates."""

import json

from chat_stage import label, tell, until
from two_apps import expect, find

NAME = "Kampanye Lebaran"


def project(stage):
    rani = stage.person("Rani", "id", "light")
    dewi = stage.person("Dewi", "en", "dark")
    for scene in (making, statuses, fields, listing, board, planning, looking_over, templates,
                  archiving):
        tell(stage, scene)
        scene(stage, rani, dewi)
        stage.agree(rani, dewi)


def the_project(stage):
    return find(stage.server, "Rani", "project", name=NAME)["id"]


def stages(stage):
    """The statuses in the order the server has them."""
    project = the_project(stage)
    return stage.sql(f"SELECT coalesce(name, kind) FROM stages WHERE project_id = {project}"
                     " AND deleted_at IS NULL ORDER BY place").splitlines()


def row(stage, table, name):
    """The row of something in the settings."""
    return "id:setup-row-" + until(lambda: stage.sql(
        f"SELECT id FROM {table} WHERE name = '{name}' AND deleted_at IS NULL"), name)


def making(stage, rani, dewi):
    """Rani makes a project, and Dewi has it at once."""
    rani.press("id:projects-menu")
    rani.item("project.create")
    rani.do(f"type {NAME}")
    rani.rest()
    rani.picture("proyek-baru")
    rani.do("key enter")
    rani.rest(500)
    rani.picture("proyek-kosong")
    dewi.until(f"role:button {label(NAME)}")
    expect(find(stage.server, "Dewi", "project", name=NAME)["prefix"] == "KL", "its prefix")


def statuses(stage, rani, dewi):
    """Rani adds, moves, colours, and renames statuses, deletes one, and takes
    that back. Dewi watches in her own window."""
    dewi.go(NAME)
    dewi.press("id:project-settings")
    rani.press("id:project-settings")
    rani.rest(300)
    expect(not rani.has("id:project-rules"), "no automation, which the server has not")
    for name in ("Rancang", "Cek akhir"):
        rani.do("click id:setup-name")
        rani.do(f"type {name}")
        rani.do("key enter")
        rani.rest()
    rani.press(row(stage, "stages", "Rancang"))
    rani.press("id:stage-earlier")
    rani.press(f"role:radiobutton {rani.say_word('tag.color_3')}")
    rani.rest(300)
    rani.picture("status")
    rani.small_picture("status")
    until(lambda: stages(stage)[1] == "Rancang", "the new order")
    dewi.until(row(stage, "stages", "Rancang"))
    dewi.rest(300)
    dewi.picture("statuses-of-the-other")
    rani.press(row(stage, "stages", "Cek akhir"))
    rani.press("id:delete-stage")
    until(lambda: "Cek akhir" not in stages(stage), "it to go")
    rani.rest(300)
    rani.picture("status-dihapus")
    rani.undo("undo-setup")
    until(lambda: "Cek akhir" in stages(stage), "it to be back")


def fields(stage, rani, dewi):
    """Fields of each kind, a choice with options, one of them renamed, and one
    field shown in the lists."""
    rani.press("id:setup-fields")
    rani.rest(300)
    rani.picture("isian-kosong")
    for name, kind in (("Biaya", "number"), ("Tayang", "date"), ("Penyetuju", "person"),
                       ("Lunas", "checkbox"), ("Vendor", "text"), ("Ukuran", "choice")):
        rani.do("click id:setup-name")
        rani.do("key secondary-a")
        rani.do(f"type {name}")
        rani.press("id:new-field-kind")
        rani.item(f"field.{kind}")
        rani.press("id:add-to-setup")
    # One that offers a choice opens by itself, to be filled.
    option = f"role:textinput {rani.say_word('field.option_hint')}"
    rani.do(f"click {option}")
    for name in ("Kecil", "Sedang", "Besar"):
        rani.write(name)
        rani.rest(150)
    rani.press("id:show-field")
    renamed = until(lambda: stage.sql("SELECT id FROM field_options WHERE name = 'Kecil'"), "Kecil")
    rani.press(f"id:rename-option-{renamed}")
    rani.write("Mini")
    until(lambda: stage.sql(f"SELECT name FROM field_options WHERE id = {renamed}") == "Mini",
          "the new name")
    rani.rest(300)
    rani.picture("isian")
    rani.small_picture("isian")
    dewi.press("id:setup-fields")
    dewi.until(row(stage, "fields", "Vendor"))
    dewi.press(row(stage, "fields", "Ukuran"))
    dewi.rest(300)
    dewi.picture("fields-of-the-other")
    for person in (rani, dewi):
        person.press("id:close")
        person.rest(300)


def listing(stage, rani, dewi):
    """Tasks with people, dates, and values, in the list of both."""
    rani.go(NAME)
    rani.press("id:first-task")
    rani.do("type Pesan spanduk")
    rani.press("id:new-task-due")
    rani.item("date.tomorrow")
    rani.press("id:new-task-priority")
    rani.item("priority.high")
    rani.rest()
    rani.picture("tugas-baru")
    rani.press("id:create-task")
    for title in ("Hubungi percetakan", "Foto produk", "Susun jadwal iklan", "Naskah radio",
                  "Uji halaman promo"):
        rani.make(title)
    dewi.go(NAME)
    for title, status, day in (("Foto produk", "Rancang", "2"),
                               ("Naskah radio", "status.in_review", "0"),
                               ("Uji halaman promo", "status.blocked", None)):
        dewi.panel(title)
        dewi.press_in("id:task-status")
        dewi.pick(dewi.words.get(status, status))
        if day:
            dewi.press_in("id:task-due")
            dewi.press(f"role:menuitem nth={day}")
    project = the_project(stage)
    dewi.panel("Foto produk")
    size = stage.sql("SELECT id FROM fields WHERE name = 'Ukuran'")
    dewi.press_in(f"id:task-field-{size}")
    dewi.pick("Besar")
    cost = stage.sql("SELECT id FROM fields WHERE name = 'Biaya'")
    dewi.press_in(f"id:task-field-{cost}")
    dewi.write("1250000")
    paid = stage.sql("SELECT id FROM fields WHERE name = 'Lunas'")
    dewi.press_in(f"id:task-field-{paid}")
    until(lambda: stage.sql("SELECT count(*) FROM task_values") == "3", "three values")
    dewi.rest(400)
    dewi.picture("list-and-values")
    rani.until_row("Foto produk, Rancang")
    rani.rest(3000)
    rani.picture("daftar")
    rani.small_picture("daftar")
    expect(stage.sql(f"SELECT count(*) FROM tasks WHERE project_id = {project}") == "6", "six")
    dewi.close_panel()


def cards(person, column):
    """The titles in a column of the board, from the top."""
    bounds = person.one(f"id:board-column-{column}")["bounds"]
    rows = person.tell("find role:listboxoption")["elements"]
    found = [it for it in rows
             if bounds["x"] <= it["bounds"]["x"] < bounds["x"] + bounds["width"]]
    return [it["label"] for it in sorted(found, key=lambda it: it["bounds"]["y"])]


def board(stage, rani, dewi):
    """Rani drags a card. Dewi sees it in the other column."""
    for person in (rani, dewi):
        person.layout("board")
        person.do("scroll 800 500 3000 0")
        person.rest(300)
    card = f"id:card-{stage.task('Hubungi percetakan')}"
    rani.picture("papan")
    # Hold it for a picture, and then let it go.
    start = rani.one(card)["bounds"]
    to = rani.one("id:board-column-1")["bounds"]
    x, y = int(start["x"] + 60), int(start["y"] + 20)
    goal_x, goal_y = int(to["x"] + 90), int(to["y"] + 90)
    rani.do(f"down {x} {y}")
    for part in range(1, 9):
        rani.do(f"move {x + (goal_x - x) * part // 8} {y + (goal_y - y) * part // 8}")
    rani.rest(200)
    rani.picture("papan-menyeret")
    rani.do(f"up {goal_x} {goal_y}")
    until(lambda: any("Hubungi" in it for it in cards(dewi, 1)), "the card at Dewi")
    until(lambda: stage.sql("SELECT s.name FROM tasks t JOIN stages s ON s.id = t.stage_id"
                            " WHERE t.title = 'Hubungi percetakan'") == "Rancang", "the status")
    dewi.rest(400)
    dewi.picture("board-after-the-drag")
    first = [[it.split(",")[0] for it in cards(person, 1)] for person in (rani, dewi)]
    expect(first[0] == first[1], f"both have them in one order: {first}")
    rani.small_picture("papan")


def planning(stage, rani, dewi):
    """The same tasks in the calendar and on the timeline, where a date is
    moved with the keyboard of the panel of the other."""
    rani.layout("calendar")
    rani.rest(300)
    rani.picture("kalender")
    rani.small_picture("kalender")
    dewi.layout("timeline")
    dewi.rest(300)
    dewi.picture("timeline")
    bar = f"id:timeline-bar-{stage.task('Pesan spanduk')}"
    dewi.until(bar)
    due = f"SELECT due_on FROM tasks WHERE id = {stage.task('Pesan spanduk')}"
    before = stage.sql(due)
    box = dewi.one(bar)["bounds"]
    x, y = int(box["x"] + box["width"] / 2), int(box["y"] + box["height"] / 2)
    dewi.do(f"drag {x} {y} {x + 200} {y} duration=400")
    until(lambda: stage.sql(due) != before, "another day")
    rani.rest(400)
    rani.picture("kalender-setelah-digeser")


def looking_over(stage, rani, dewi):
    """The overview shows what needs care, and the latest changes that the
    server tells."""
    for person in (rani, dewi):
        person.layout("overview")
        person.rest(900)
    rani.picture("ringkasan")
    dewi.picture("overview")
    rani.small_picture("ringkasan")


def templates(stage, rani, dewi):
    """A project and a task are kept as templates. Dewi makes several tasks from
    one of them at once."""
    rani.layout("list")
    rani.press("id:project-settings")
    rani.press("id:setup-templates")
    rani.rest(300)
    rani.press("id:save-project-template")
    rani.do("type Kampanye musiman")
    rani.rest(300)
    rani.picture("simpan-templat")
    rani.do("key enter")
    kept = until(lambda: stage.sql("SELECT id FROM templates WHERE name = 'Kampanye musiman'"),
                 "the template")
    rani.rest(400)
    rani.picture("setelah-disimpan")
    dewi.layout("list")
    dewi.press("id:project-settings")
    dewi.press("id:setup-templates")
    dewi.until(f"id:setup-row-{kept}")
    dewi.press(f"id:setup-row-{kept}")
    dewi.rest(300)
    dewi.picture("template-to-use")
    dewi.press("id:use-template")
    until(lambda: stage.sql("SELECT count(*) FROM tasks WHERE deleted_at IS NULL") == "12",
          "all of them")
    dewi.rest(600)
    dewi.picture("made-from-a-template")
    if rani.has("role:dialog"):
        rani.press("id:close")
    rani.panel("Foto produk")
    rani.press_in("id:save-template")
    rani.do("type Sesi foto")
    rani.do("key enter")
    until(lambda: stage.sql("SELECT count(*) FROM templates") == "2", "a second one")
    rani.close_panel()
    rani.press("id:new-task-button")
    rani.press("id:new-task-template")
    rani.pick("Sesi foto")
    rani.rest(300)
    rani.picture("tugas-dari-templat")
    rani.press("id:create-task")
    until(lambda: stage.sql("SELECT count(*) FROM task_changes WHERE"
                            " what->>'what' = 'from_template'") == "7", "seven made from them")


def archiving(stage, rani, dewi):
    """The project closes for everyone, can still be read, and opens again."""
    rani.press("id:project-settings")
    rani.press("id:archive-project")
    dewi.until("id:archived-bar")
    dewi.rest(400)
    dewi.picture("archived")
    expect(not dewi.has("id:new-task-button") or dewi.tell("click id:new-task-button"), "closed")
    rani.rest(400)
    rani.picture("diarsipkan")
    rani.undo("undo-archive-project")
    dewi.until("id:archived-bar", False)
    expect("Pribadi" not in json.dumps(find(stage.server, "Dewi", "project", name=NAME)), "its own")
