"""Files, photos, and emoji."""

import json
import urllib.error
import urllib.request

from chat_stage import label, noise, picture, tell, until
from two_apps import bodies, expect, find


def files(stage):
    rani = stage.person("Rani", "id", "light")
    dewi = stage.person("Dewi", "en", "dark")
    stage.desk = stage.folder / "desk"
    stage.desk.mkdir()
    for scene in (sending_files, looking_at_files, cancelling, no_room, waiting_files,
                  dying_while_sending, emoji, photo, taking_files_back):
        tell(stage, scene)
        scene(stage, rani, dewi)
        stage.agree(rani, dewi)


def file_id(stage, name):
    look = f"SELECT id FROM files WHERE name = $q${name}$q$ AND finished_at IS NOT NULL"
    return int(until(lambda: stage.sql(f"{look} ORDER BY id DESC LIMIT 1"), f"{name} up there"))


def bytes_of(stage, who, file):
    """A file as the server gives it to someone, or nothing."""
    person = stage.server.people[who]
    address = f"{stage.server.address}/v1/workspaces/{person['workspace']}/files/{file}"
    request = urllib.request.Request(address, headers={
        "authorization": f"Bearer {person['token']}", "inupm-protocol": "2"})
    try:
        with urllib.request.urlopen(request, timeout=20) as answer:
            return answer.read()
    except urllib.error.HTTPError:
        return None


def upload_line(person, words, most=15):
    """Waits for a line about files on their way, and returns its label."""
    def look():
        found = person.tell(f"find {label(words)}")
        return found["count"] and found["elements"]
    return until(look, f"{words!r} at {person.name}", most)


def sending_files(stage, rani, dewi):
    """Rani sends a picture and a document over a slow line."""
    hills = picture(stage.desk / "Bukit.png", 900, 600, (20, 60, 25))
    report = noise(stage.desk / "Laporan kuartal ketiga.pdf", 12_000_000)
    rani.go("umum")
    rani.attach(hills, report)
    rani.rest(500)
    rani.picture("siap-dikirim")
    rani.line.drag = 0.04
    rani.write("Ini laporan dan foto dari lapangan")
    rani.rest(2500)
    rani.picture("mengunggah")
    rani.small_picture("mengunggah")
    dewi.go("umum")
    expect("lapangan" not in json.dumps(dewi.copy()), "the message goes out after its files")
    rani.line.drag = 0
    message = stage.message("Ini laporan dan foto dari lapangan")
    dewi.until(f"id:message-{message}")
    dewi.until(f"id:picture-{file_id(stage, 'Bukit.png')}")
    dewi.rest(1500)
    dewi.picture("files-arrived")
    rani.rest(400)
    rani.picture("terkirim")
    expect(bytes_of(stage, "Dewi", file_id(stage, report.name)) == report.read_bytes(), "all of it")
    expect(bytes_of(stage, "Sari", file_id(stage, report.name)) is None, "and nobody else")


def looking_at_files(stage, rani, dewi):
    """Dewi looks at the picture, brings the document to her computer, and finds
    both on the side of files."""
    dewi.press(f"id:picture-{file_id(stage, 'Bukit.png')}")
    dewi.until("id:file-viewer")
    dewi.rest(600)
    dewi.picture("viewer")
    dewi.press("id:viewer-close")
    report = file_id(stage, "Laporan kuartal ketiga.pdf")
    to = stage.desk / "turun.pdf"
    (dewi.system / "chosen").write_text(str(to))
    dewi.do(f"move id:file-{report}")
    dewi.press(f"id:file-menu-{report}")
    dewi.picture("file-menu")
    dewi.item("files.download")
    until(to.exists, "the document")
    until(lambda: to.read_bytes() == (stage.desk / "Laporan kuartal ketiga.pdf").read_bytes(),
          "the same bytes")
    dewi.rest(400)
    dewi.picture("downloaded")
    dewi.press("id:tab-files")
    dewi.rest(700)
    dewi.picture("side-of-files")
    dewi.press("id:tab-messages")


def cancelling(stage, rani, dewi):
    """Rani takes a file back while it goes up."""
    rani.attach(noise(stage.desk / "Salah kirim.zip", 9_000_000))
    rani.line.drag = 0.05
    rani.write("Ini salah")
    rani.rest(800)
    rani.press(f"role:button {rani.say_word('chat.upload_cancel')}")
    rani.line.drag = 0
    rani.write("Maaf, tidak jadi")
    stage.message("Maaf, tidak jadi")
    expect("Ini salah" not in bodies(stage.server, "Dewi"), "it did not go out")
    until(lambda: stage.sql("SELECT count(*) FROM files WHERE name = 'Salah kirim.zip'") == "0",
          "the server to forget it")


def no_room(stage, rani, dewi):
    """The workspace is full. Rani keeps her words and files, and it goes once
    there is room."""
    stage.sql("UPDATE file_storage SET used_bytes = used_bytes + 10737418240")
    rani.attach(noise(stage.desk / "Data stok.xlsx", 300_000))
    rani.write("Stok minggu ini")
    again = f"role:button {rani.say_word('chat.resend')}"
    rani.until(again)
    rani.rest()
    rani.picture("tidak-ada-tempat")
    rani.small_picture("tidak-ada-tempat")
    stage.sql("UPDATE file_storage SET used_bytes = used_bytes - 10737418240")
    rani.press(again)
    stage.message("Stok minggu ini")


def waiting_files(stage, rani, dewi):
    """Without a line files wait. One is changed meanwhile, and Rani is asked."""
    plan = stage.desk / "Rencana.docx"
    noise(plan, 200_000)
    rani.line.cut()
    rani.until("id:connection-line")
    rani.attach(plan)
    rani.write("Rencana untuk besok")
    rani.attach(picture(stage.desk / "Gudang.png", 500, 700, (60, 40, 10)))
    rani.write("Dan foto gudangnya")
    rani.write("Tolong dibaca ya")
    rani.rest(700)
    rani.picture("file-menunggu")
    newer = noise(plan, 210_000).read_bytes()
    rani.line.mend()
    choice = f"role:button {rani.say_word('chat.upload_as_it_is')}"
    rani.until(choice, most=60)
    rani.rest()
    rani.picture("file-diubah")
    rani.press(choice)
    stage.message("Rencana untuk besok")
    expect(bytes_of(stage, "Dewi", file_id(stage, "Rencana.docx")) == newer, "the new one")
    dewi.until(f"id:message-{stage.message('Dan foto gudangnya')}")


def dying_while_sending(stage, rani, dewi):
    """The application dies in the middle of a file and goes on afterwards."""
    film = noise(stage.desk / "Rekaman.mp4", 30_000_000)
    rani.line.drag = 0.02
    rani.attach(film)
    rani.write("Rekaman rapat")
    until(lambda: stage.sql("SELECT count(*) FROM file_parts p JOIN files f"
                            " ON f.workspace_id = p.workspace_id AND f.id = p.file_id"
                            " WHERE f.name = 'Rekaman.mp4'") not in ("", "0"), "one part", 40)
    rani.kill()
    rani.line.drag = 0
    rani.begin()
    stage.message("Rekaman rapat")
    expect(bodies(stage.server, "Dewi").count("Rekaman rapat") == 1, "once")
    expect(bytes_of(stage, "Dewi", file_id(stage, film.name)) == film.read_bytes(), "all of it")


def emoji(stage, rani, dewi):
    """Rani adds an emoji of the company, and Dewi reacts with it."""
    rani.press("id:settings")
    rani.press("id:settings-emoji")
    rani.picture("emoji-kosong")
    (rani.system / "chosen").write_text(str(picture(stage.desk / "hore.png", 96, 96, (25, 10, 60))))
    rani.press("id:choose-picture")
    rani.until("id:add-emoji")
    rani.rest()
    rani.picture("emoji-baru")
    rani.press("id:add-emoji")
    until(lambda: stage.sql("SELECT count(*) FROM emoji") == "1", "the emoji")
    rani.rest(400)
    rani.picture("emoji-ditambah")
    message = stage.message("Tolong dibaca ya")
    dewi.until(f"id:message-{message}")
    dewi.do(f"move id:message-{message}")
    dewi.press(f"id:add-reaction-{message}")
    dewi.press("id:react-more")
    dewi.rest(400)
    dewi.do("type hore")
    dewi.rest(600)
    dewi.picture("emoji-of-the-company")
    dewi.do("key enter")
    until(lambda: find(stage.server, "Dewi", "message", id=message).get("reactions"), "a reaction")
    rani.go("umum")
    rani.rest(800)
    rani.picture("reaksi-emoji-sendiri")


def photo(stage, rani, dewi):
    """Rani chooses a photo. What the camera wrote does not leave her computer."""
    portrait = picture(stage.desk / "Saya.png", 800, 1000, (50, 20, 30))
    expect(b"GPS" in portrait.read_bytes(), "the file says where it was taken")
    rani.press("id:settings")
    rani.press("id:settings-profile")
    (rani.system / "chosen").write_text(str(portrait))
    rani.press("id:change-photo")
    rani.until("id:use-photo")
    rani.rest(500)
    rani.picture("atur-foto")
    rani.small_picture("atur-foto")
    rani.press("id:use-photo")
    until(lambda: stage.sql("SELECT count(*) FROM files WHERE purpose = 'photo'"
                            " AND finished_at IS NOT NULL") == "1", "the photo")
    rani.rest(800)
    rani.picture("foto-profil")
    dewi.rest(1500)
    dewi.picture("photo-in-the-chat")
    kept = [it for it in stage.server.files.rglob("*") if it.is_file()]
    photo = int(stage.sql("SELECT id FROM files WHERE purpose = 'photo'"))
    expect(kept and b"GPS" not in bytes_of(stage, "Dewi", photo), "no place in it")


def taking_files_back(stage, rani, dewi):
    """Rani deletes the message, and its picture leaves Dewi's computer."""
    def cached():
        return {it.name: it.stat().st_size for it in (dewi.data / "cache").rglob("*")
                if it.is_file()}
    rani.go("umum")
    hills = file_id(stage, "Bukit.png")
    before = cached()
    size = (stage.desk / "Bukit.png").stat().st_size
    expect(size in before.values(), f"she has a copy: {before}")
    message = stage.message("Ini laporan dan foto dari lapangan")
    rani.do(f"scroll id:message-{stage.message('Tolong dibaca ya')} 0 3000")
    rani.until(f"id:message-{message}")
    rani.act(message, "chat.delete")
    until(lambda: size not in cached().values(), "her copy to go")
    expect(bytes_of(stage, "Dewi", hills) is None, "the server gives it no more")
    rani.press("id:undo-delete")
    until(lambda: bytes_of(stage, "Dewi", hills) is not None, "it to be back")
