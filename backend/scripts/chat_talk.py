"""Channels, direct chats, threads, reactions, and who sees what."""

import json
import re
import time

from chat_stage import tell, until
from two_apps import expect, find


def talk(stage):
    rani = stage.person("Rani", "id", "light")
    dewi = stage.person("Dewi", "en", "dark")
    budi = stage.person("Budi", "id", "light")
    for scene in (channels, browsing, first_message, groups, threads, reactions, keeping,
                  passing_on, company, changing, unread, losing):
        tell(stage, scene)
        scene(stage, rani, dewi, budi)
        stage.agree(rani, dewi, budi)


def channels(stage, rani, dewi, budi):
    """Rani makes an open channel with Dewi, and a private one."""
    rani.do("key cmd-shift-l")
    rani.rest()
    rani.press("id:create-channel")
    rani.do("type Umum")
    rani.rest()
    rani.picture("nama-kanal-terpakai")
    rani.fill("channel.name", "Rilis Musim Semi")
    rani.fill("channel.description", "Semua tentang rilis berikutnya")
    rani.fill("channel.add_people_hint", "Dewi")
    rani.do("key enter")
    rani.rest()
    rani.picture("kanal-baru")
    rani.press("id:confirm-form")
    rani.until("role:button label:rilis-musim-semi")
    rani.write("Kita rilis hari *Jumat*. Siapa yang bisa bantu tes?")
    dewi.until("role:button label:\"rilis-musim-semi, Unread\"")
    dewi.picture("channel-appears")
    rani.do("key cmd-shift-l")
    rani.rest()
    rani.press("id:create-channel")
    rani.fill("channel.name", "gaji")
    rani.fill("channel.add_people_hint", "Dewi")
    rani.do("key enter")
    rani.press("id:channel-private")
    rani.press("id:confirm-form")
    rani.until("role:button label:gaji")
    rani.write("Angka gaji tahun depan ada di sini")
    expect(stage.chat("gaji"), "a private channel")


def browsing(stage, rani, dewi, budi):
    """Budi finds the open one, reads, and joins. Of the private one he hears
    nothing."""
    rilis = stage.chat("rilis-musim-semi")
    budi.do("key cmd-shift-l")
    budi.until(f"id:join-channel-{rilis}")
    expect(not budi.has("role:listboxoption label:gaji"), "he does not see the private one")
    expect("gaji" not in json.dumps(budi.copy()["base"]), "and does not hold it")
    budi.small_picture("telusuri-kanal")
    budi.press(f"id:channel-{rilis}")
    budi.until("id:closed-bar")
    budi.until(f"id:message-{stage.message('Kita rilis hari *Jumat*. Siapa yang bisa bantu tes?')}")
    budi.small_picture("membaca-tanpa-ikut")
    budi.press("id:open-to-write")
    budi.until("id:closed-bar", False)
    budi.write("Saya bisa bantu")
    stage.message("Saya bisa bantu")
    budi.rest(500)
    budi.small_picture("sudah-gabung")


def first_message(stage, rani, dewi, budi):
    """Rani starts a direct chat with Dewi, who sees it at once."""
    rani.press("id:new-chat")
    rani.do("type Dewi")
    rani.do("key enter")
    rani.rest()
    rani.picture("obrolan-baru")
    rani.press("id:confirm-form")
    rani.rest(400)
    rani.picture("obrolan-kosong")
    rani.write("Dewi, ada waktu sebentar?")
    chat = stage.sql("SELECT id FROM conversations WHERE kind = 'direct'")
    dewi.until(f"id:conversation-{chat}")
    dewi.press(f"id:conversation-{chat}")
    dewi.write("Ada, silakan")
    rani.until(f"id:message-{stage.message('Ada, silakan')}")
    dewi.picture("direct-chat")
    expect(chat not in json.dumps(budi.copy()["base"]), "nobody else sees it")


def groups(stage, rani, dewi, budi):
    """Rani asks Budi into the chat with Dewi, which makes a new group."""
    rani.press("id:chat-details")
    rani.rest(400)
    rani.picture("detail-pesan-langsung")
    rani.press(f"role:button {rani.say_word('channel.add_people')}")
    rani.rest()
    rani.do("type Budi")
    rani.do("key enter")
    rani.rest()
    rani.picture("grup-baru")
    rani.press("id:confirm-form")
    rani.rest(400)
    rani.write("Kita bertiga di sini ya")
    group = until(lambda: stage.sql("SELECT id FROM conversations WHERE kind = 'group'"), "a group")
    budi.until(f"id:conversation-{group}")
    budi.press(f"id:conversation-{group}")
    budi.write("Siap")
    stage.message("Siap")
    rani.rest(400)
    rani.picture("grup")
    expect("Dewi, ada waktu" not in json.dumps(budi.copy()), "the direct chat stays between two")


def threads(stage, rani, dewi, budi):
    """Budi and Rani talk below a message, once also in the channel. Dewi follows
    with the bell and reads all of it on the page of threads."""
    root = stage.message("Kita rilis hari *Jumat*. Siapa yang bisa bantu tes?")
    budi.go("rilis-musim-semi")
    budi.act(root, "chat.reply_in_thread")
    budi.until("id:thread")
    budi.write("Saya tes di Android")
    budi.press("id:also-in-chat")
    budi.write("Sudah mulai, hasilnya sore ini")
    stage.message("Sudah mulai, hasilnya sore ini")
    budi.rest(500)
    budi.picture("utas")
    budi.small_picture("utas")
    dewi.go("rilis-musim-semi")
    dewi.until(f"id:replies-{root}")
    dewi.picture("thread-from-the-channel")
    dewi.press(f"id:replies-{root}")
    dewi.until("id:follow-thread")
    dewi.press("id:follow-thread")
    dewi.press("id:close-panel")
    dewi.go("umum")
    rani.go("rilis-musim-semi")
    rani.press(f"id:replies-{root}")
    rani.write("Terima kasih, saya bantu di iOS")
    stage.message("Terima kasih, saya bantu di iOS")
    dewi.until(f"role:button {dewi.say_word('thread.title')}", False)
    dewi.press("id:threads")
    dewi.until(f"id:thread-{root}")
    dewi.rest(500)
    dewi.picture("threads")
    rani.press("id:close-panel")


def reactions(stage, rani, dewi, budi):
    """The same reaction from two people is one with a count, and goes again."""
    message = stage.message("Saya bisa bantu")
    for person in (dewi, rani):
        person.go("rilis-musim-semi")
        person.until(f"id:message-{message}")
    dewi.do(f"move id:message-{message}")
    dewi.press(f"id:add-reaction-{message}")
    dewi.picture("reactions-to-choose")
    dewi.press("id:react-Agree")
    chip = f"id:reaction-{message}-Agree"
    rani.until(chip)
    rani.press(chip)
    until(lambda: agreeing(stage, message) == 2, "both reactions")
    rani.rest(400)
    rani.picture("reaksi")
    rani.press(chip)
    until(lambda: agreeing(stage, message) == 1, "one of them to go")
    dewi.do(f"move id:message-{message}")
    dewi.press(f"id:add-reaction-{message}")
    dewi.press("id:react-more")
    dewi.rest(400)
    dewi.do("type rocket")
    dewi.rest(300)
    dewi.picture("any-emoji")
    dewi.do("key enter")
    until(lambda: "\U0001f680" in json.dumps(
        find(stage.server, "Budi", "message", id=message), ensure_ascii=False), "a rocket")


def agreeing(stage, message):
    """How many agree, as Budi sees it."""
    found = find(stage.server, "Budi", "message", id=message).get("reactions", [])
    return sum(len(it["by"]) for it in found if it["emoji"].get("name") == "agree")


def keeping(stage, rani, dewi, budi):
    """Rani pins for everyone, and saves for herself."""
    rilis, message = stage.chat("rilis-musim-semi"), stage.message("Saya bisa bantu")
    root = stage.message("Kita rilis hari *Jumat*. Siapa yang bisa bantu tes?")
    rani.act(root, "keep.pin")
    rani.act(message, "keep.save")
    budi.until("id:chat-pins")
    budi.press("id:chat-pins")
    budi.rest(400)
    budi.picture("disematkan")
    budi.press("id:close-panel")
    rani.press("id:saved")
    rani.until(f"id:saved-item-{message}")
    rani.picture("disimpan")
    kinds = {key for key, _ in stage.server.records("Budi")}
    expect("pin" in kinds and "saved" not in kinds, "only the pin is for everyone")
    rani.go("rilis-musim-semi")


def passing_on(stage, rani, dewi, budi):
    """Dewi passes something on out of the private channel. Where it is from
    shows only to whoever sees that channel."""
    message = stage.message("Angka gaji tahun depan ada di sini")
    dewi.go("gaji")
    dewi.act(message, "forward.action")
    dewi.rest()
    dewi.do("type rilis")
    dewi.rest()
    dewi.do("key enter")
    dewi.rest()
    dewi.do("type Ini yang tadi saya maksud")
    dewi.rest()
    dewi.picture("forwarding")
    dewi.press("id:confirm-form")
    passed = stage.message("Ini yang tadi saya maksud")
    for person in (rani, budi):
        person.go("rilis-musim-semi")
        person.until(f"id:message-{passed}")
        person.rest(400)
    rani.picture("diteruskan")
    budi.picture("diteruskan-tanpa-asal")
    expect(rani.has(f"id:quote-{passed}") or rani.has(f"id:open-quote-{passed}"), "a way back")
    seen = json.dumps(find(stage.server, "Budi", "message", id=passed))
    expect(str(stage.chat("gaji")) not in seen, "the server does not tell Budi from where")


def company(stage, rani, dewi, budi):
    """Dewi writes and stops. Budi chooses how to be reached, goes away, and
    comes back."""
    direct = stage.sql("SELECT id FROM conversations WHERE kind = 'direct'")
    for person in (rani, dewi):
        person.press(f"id:conversation-{direct}")
    typing = rani.say_word("person.typing", name="Dewi")
    dewi.do("type Sebentar, saya cek")
    begun = rani.until(typing)
    rani.picture("sedang-mengetik")
    rani.until(typing, False)
    expect(4 < time.monotonic() - begun < 8, "it ends by itself")
    dewi.do("key enter")
    rani.until(f"id:message-{stage.message('Sebentar, saya cek')}")
    rani.until(typing, False, most=0.5)

    budi.press("id:my-status")
    budi.rest(400)
    budi.picture("status-saya")
    budi.do("key escape")
    budi.press("id:settings")
    budi.press("id:settings-status")
    budi.press("id:presence-focusing")
    budi.rest(400)
    budi.picture("status-dipilih")
    rani.press("id:new-chat")
    rani.do("type Budi")
    rani.do("key enter")
    rani.press("id:confirm-form")
    focusing = f'"label:Budi, {rani.words["presence.focusing"]}"'
    rani.until(f"role:button {focusing}")
    rani.press("id:chat-details")
    rani.rest(400)
    rani.picture("sedang-fokus")
    budi.quit()
    begun = time.monotonic()
    offline = f'"label:Budi, {rani.words["presence.offline"]}"'
    rani.until(f"role:button {offline}", most=45)
    expect(time.monotonic() - begun > 20, "a short break is none")
    rani.picture("offline")
    rani.press("id:close-panel")
    budi.begin()
    rani.until(f"role:button {focusing}")
    names = stage.sql("SELECT string_agg(table_name || '.' || column_name, ' ') FROM"
                      " information_schema.columns WHERE table_schema = 'public'")
    expect(not re.search("online|last_seen|active_at|typing", names), "nothing keeps it")


def changing(stage, rani, dewi, budi):
    """Budi edits, deletes, and takes it back. A deleted message with replies
    leaves its place."""
    message = stage.message("Saya bisa bantu")
    budi.go("rilis-musim-semi")
    budi.act(message, "chat.edit")
    budi.do("key secondary-a")
    budi.write("Saya bisa bantu mulai besok")
    changed = stage.message("Saya bisa bantu mulai besok")
    expect(changed == message, "the same message")
    budi.act(message, "chat.delete")
    budi.until("id:undo-delete")
    rani.go("rilis-musim-semi")
    rani.until(f"id:message-{message}", False)
    budi.picture("dihapus")
    budi.press("id:undo-delete")
    rani.until(f"id:message-{message}")
    root = stage.message("Kita rilis hari *Jumat*. Siapa yang bisa bantu tes?")
    rani.act(root, "chat.delete")
    dewi.go("rilis-musim-semi")
    until(lambda: find(stage.server, "Dewi", "message", id=root)["content"]["type"] != "text",
          "the words to go")
    dewi.rest(500)
    dewi.picture("deleted-with-replies")
    expect("Jumat" not in json.dumps(dewi.copy()["base"]), "the words are gone from the copy")
    rani.press("id:undo-delete")
    until(lambda: "Jumat" in json.dumps(dewi.copy()["base"]), "the words to be back")


def unread(stage, rani, dewi, budi):
    """Dewi marks from a message on as unread, and it stays so after a start."""
    message = stage.message("Ini yang tadi saya maksud")
    budi.go("rilis-musim-semi")
    budi.act(message, "chat.unread_from")
    budi.rest(400)
    budi.picture("belum-dibaca")
    budi.go("umum")
    row = json.dumps(f"label:rilis-musim-semi, {budi.words['nav.unread']}")
    budi.until(f"role:button {row}")
    stage.agree(budi)
    budi.quit()
    budi.begin()
    budi.until(f"role:button {row}")
    budi.go("rilis-musim-semi")
    budi.go("umum")
    budi.until(f"role:button {row}", False)


def losing(stage, rani, dewi, budi):
    """Rani takes Dewi out of the private channel while Dewi reads it, and
    archives the other one."""
    dewi.go("gaji")
    gaji, message = stage.chat("gaji"), stage.message("Angka gaji tahun depan ada di sini")
    dewi.act(message, "keep.save")
    dewi.until(f"id:message-{message}")
    stage.agree(dewi)
    rani.go("gaji")
    rani.press("id:chat-details")
    rani.press(f"id:member-menu-{stage.member('Dewi')}")
    rani.picture("keluarkan")
    rani.item("channel.remove_person")
    dewi.until(f"id:message-{message}", False)
    dewi.rest(500)
    dewi.picture("lost-the-channel")
    expect(not dewi.has("role:button label:gaji"), "the channel is gone")
    # What she passed on herself stays, as a copy.
    until(lambda: not any(it.get("conversation") == gaji for it in dewi.copy()["base"]),
          "the copy to forget it")
    dewi.press("id:saved")
    dewi.rest(400)
    expect(not dewi.has(f"id:saved-item-{message}"), "nothing of it stays saved")
    dewi.picture("nothing-saved")
    dewi.go("rilis-musim-semi")
    rani.go("rilis-musim-semi")
    rani.press("id:chat-details")
    rani.press("id:archive-channel")
    dewi.until("id:closed-bar")
    dewi.rest(400)
    dewi.picture("archived")
    rani.press("id:open-to-write")
    dewi.until("id:closed-bar", False)
