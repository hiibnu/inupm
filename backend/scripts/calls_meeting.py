"""Two people plan a meeting, change it, are reminded of it, and talk in it."""

from calls_stage import now
from chat_stage import tell, until
from two_apps import expect


def meeting(stage):
    rani = stage.person("Rani", "id", "dark")
    dewi = stage.person("Dewi", "en", "light")
    for person in (rani, dewi):
        person.go("umum")
    for scene in (planned, changed, cancelled, offline, reminded, joined, waiting, left):
        tell(stage, scene)
        scene(stage, rani, dewi)
        stage.agree(rani, dewi)
    stage.nothing_secret()


def ahead(stage):
    """The number of the last meeting that stands."""
    look = "SELECT id FROM meetings WHERE NOT is_cancelled ORDER BY id DESC LIMIT 1"
    return int(until(lambda: stage.sql(look), "a meeting on the server"))


def plan(person, title):
    person.press("id:chat-call")
    person.item("meeting.plan")
    person.until("id:meeting-form")
    person.do(f"type {title}")
    person.rest(300)


def planned(stage, rani, dewi):
    """Planned from the menu of the phone. The other one sees its line, and no room
    of an office is offered."""
    plan(rani, "Stok gudang")
    expect(not rani.has("id:meeting-room"), "there is no office on a server")
    rani.picture("rapat-baru")
    rani.press(f"role:button {rani.say_word('meeting.confirm')}")
    id = ahead(stage)
    dewi.until(f"id:meeting-show-{id}")
    expect(not dewi.has(f"id:meeting-join-{id}"), "it is not open yet")
    dewi.reads(id, "line.meeting")
    dewi.press(f"id:meeting-show-{id}")
    dewi.until("id:meeting-panel")
    expect(not dewi.has("id:edit-meeting"), "only Rani changes it")
    dewi.picture("the-meeting")


def changed(stage, rani, dewi):
    """A new title arrives in the line and in the panel that is open."""
    id = ahead(stage)
    rani.press(f"id:meeting-show-{id}")
    rani.press("id:edit-meeting")
    rani.until("id:meeting-form")
    rani.do("key secondary-a")
    rani.do("type Stok dan kiriman")
    rani.do("key enter")
    until(lambda: any("Stok dan kiriman" in (it["label"] or "") for it in
                      dewi.tell(f"find id:event-{id}")["elements"]), "the new title at Dewi")
    dewi.picture("a-new-title")


def cancelled(stage, rani, dewi):
    """Cancelling takes it away from both, and taking that back returns it."""
    id = ahead(stage)
    rani.press("id:cancel-meeting")
    dewi.until(f"id:meeting-show-{id}", False)
    dewi.picture("cancelled")
    rani.press("id:undo-cancel-meeting")
    dewi.until(f"id:meeting-show-{id}")
    expect(ahead(stage) == id, "it is the same meeting")


def offline(stage, rani, dewi):
    """Without the server a meeting is planned all the same, and goes out later."""
    before = ahead(stage)
    # A notice stays as long as the pointer is on it.
    rani.do("move id:chat-details")
    rani.no_notices()
    stage.server.stop()
    plan(rani, "Rapat tanpa jaringan")
    rani.press(f"role:button {rani.say_word('meeting.confirm')}")
    rani.rest(500)
    rani.picture("tanpa-server")
    stage.server.start()
    id = until(lambda: (it := ahead(stage)) != before and it, "the meeting to arrive", 40)
    dewi.until(f"id:meeting-show-{id}")


def reminded(stage, rani, dewi):
    """Moved to in five minutes, it is open, and both are offered the way in."""
    id = ahead(stage)
    stage.tells("Rani", "change_meeting", meeting=id, title="Rapat pagi",
                at=stage.soon(300) // 60000 * 60000, minutes=30,
                people=[rani.member, dewi.member])
    for person in (rani, dewi):
        person.until("id:join-reminder", most=70)
        person.until(f"id:meeting-join-{id}")
    dewi.picture("a-reminder")


def joined(stage, rani, dewi):
    """From the reminder into the call. It rings nowhere, and both hear and see each
    other."""
    since = now()
    rani.press("id:join-reminder")
    rani.until(f"id:caller-{rani.member}")
    dewi.rest(1000)
    expect(not dewi.has("id:answer-call"), "a meeting does not ring")
    dewi.press("id:join-reminder")
    rani.hears_from(dewi, since)
    dewi.hears_from(rani, since)
    rani.press("id:call-camera")
    dewi.pictures_of(rani)
    dewi.sees(rani, dewi)
    dewi.picture("in-the-meeting")
    linked = stage.sql("SELECT meeting_id FROM calls ORDER BY id DESC LIMIT 1")
    expect(int(linked) == ahead(stage), "the call belongs to the meeting")


def waiting(stage, rani, dewi):
    """Dewi leaves and comes back: the meeting does not end with one who waits."""
    kept = stage.last_call()[0]
    dewi.press("id:call-leave")
    dewi.until("id:call-page", False)
    stage.until_seated(rani)
    calls = "SELECT count(*) FROM calls WHERE ended_at IS NULL"
    expect(stage.sql(calls) == "1", "the meeting goes on with one")
    expect(stage.last_call()[0] == kept, "it is the same call")
    id = ahead(stage)
    since = now()
    dewi.press(f"id:meeting-join-{id}")
    dewi.hears_from(rani, since)
    expect(stage.sql(calls) == "1", "she came back into the same one")


def left(stage, rani, dewi):
    """After the last one the meeting can still be joined until its end."""
    for person in (rani, dewi):
        person.press("id:call-leave")
        person.until("id:call-page", False)
    stage.ends("talked")
    rani.until(f"id:meeting-join-{ahead(stage)}")
    rani.no_notices()
    rani.picture("sesudah-rapat")
