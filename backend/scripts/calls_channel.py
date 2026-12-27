"""Three people in a channel: joining, pictures side by side, the chat of the call,
losing access, and leaving one after another."""

import time

from calls_stage import measured, now
from chat_stage import tell, until
from two_apps import expect


def channel(stage):
    rani = stage.person("Rani", "id", "dark")
    dewi = stage.person("Dewi", "en", "light")
    budi = stage.person("Budi", "id", "light")
    people = (rani, dewi, budi)
    for person in people:
        person.go("umum")
    for scene in (joining, cameras, beside, away, removed, coming_back, starter_leaves, the_line,
                  nobody_came):
        tell(stage, scene)
        scene(stage, *people)
        stage.agree(*people)
    stage.nothing_secret()


def joining(stage, rani, dewi, budi):
    """A channel does not ring: its header and its line offer to join. A third one
    hears both others."""
    rani.call()
    rani.until(f"id:caller-{rani.member}")
    line = until(lambda: stage.last_call(), "a call")[0]
    dewi.until(f"id:call-join-{line}")
    dewi.rest(1000)
    expect(not dewi.has("id:answer-call"), "a channel does not ring")
    dewi.picture("a-call-runs-here")
    since = now()
    dewi.press("id:chat-call")
    rani.hears_from(dewi, since)
    dewi.hears_from(rani, since)
    since = now()
    budi.press(f"id:call-join-{line}")
    for one in (rani, dewi, budi):
        for other in (rani, dewi, budi):
            if one is not other:
                one.hears_from(other, since)
        one.sees(rani, dewi, budi)
    stage.until_seated(rani, dewi, budi)
    budi.picture("bertiga")


def cameras(stage, rani, dewi, budi):
    """Everybody sees everybody, and a shared screen stands above them."""
    for person in (rani, dewi, budi):
        person.press("id:call-camera")
    for one in (rani, dewi, budi):
        for other in (rani, dewi, budi):
            if one is not other:
                one.pictures_of(other)
            one.moves(f"id:caller-{other.member}")
    rani.picture("tiga-kamera")
    dewi.picture("three-cameras")
    budi.small_picture("tiga-kamera")
    budi.press("id:call-share")
    for person in (rani, dewi):
        person.pictures_of(budi, "Screen", least=8)
        person.moves("id:shared-screen")
    dewi.picture("a-shared-screen")
    # Only one shares: whoever begins takes over.
    dewi.press("id:call-share")
    rani.pictures_of(dewi, "Screen", least=8)
    rani.no_pictures_of(budi, "Screen")
    rani.picture("layar-berganti")
    dewi.press("id:call-share")
    rani.until("id:shared-screen", False)


def beside(stage, rani, dewi, budi):
    """The chat of the call is the thread of its line."""
    dewi.press("id:call-chat")
    dewi.until("id:thread")
    dewi.write("Here is the list for tomorrow")
    stage.message("Here is the list for tomorrow")
    dewi.rest(500)
    dewi.picture("chat-of-the-call")
    counted = rani.say_word("call.chat_count", count=1)
    rani.until(f"id:call-chat {counted}")
    dewi.press("id:close-panel")


def away(stage, rani, dewi, budi):
    """On another page the call goes on in the title bar. Sound still comes, and
    pictures do not."""
    rani.go("umum")
    rani.until("id:call-bar")
    for other in (dewi, budi):
        rani.no_pictures_of(other)
        rani.hears_from(other, now())
    rani.picture("panggilan-di-bilah")
    rani.small_picture("panggilan-di-bilah")
    since = now()
    rani.press("id:call-bar")
    until(lambda: rani.arrived("Camera", dewi, since), "the pictures to come back")
    measured(stage, "pictures again "
                    f"{rani.arrived('Camera', dewi, since)[0][0] - since} ms after coming back")
    rani.pictures_of(budi)


def removed(stage, rani, dewi, budi):
    """Whoever is taken out of the channel is out of the call at once, and says
    why."""
    since = time.monotonic()
    stage.tells("Rani", "remove_from_channel", conversation=stage.chat("umum"),
                member=budi.member)
    budi.until("id:call-page", False, most=5)
    measured(stage, f"out of the call {(time.monotonic() - since) * 1000:.0f} ms after the"
                    " channel")
    budi.says_word("call.no_access")
    budi.picture("dikeluarkan")
    stage.until_seated(rani, dewi)
    for person in (rani, dewi):
        person.sees(rani, dewi)
        person.hears_nothing_from(budi)
        person.no_pictures_of(budi)


def coming_back(stage, rani, dewi, budi):
    """Added again, he can join again."""
    stage.tells("Rani", "add_to_channel", conversation=stage.chat("umum"),
                members=[budi.member])
    budi.until("role:button label:umum")
    budi.no_notices()
    budi.go("umum")
    since = now()
    budi.press("id:chat-call")
    budi.hears_from(dewi, since)
    rani.hears_from(budi, since)
    rani.sees(rani, dewi, budi)


def starter_leaves(stage, rani, dewi, budi):
    """The call goes on for the others when whoever began it leaves."""
    rani.press("id:call-leave")
    rani.until("id:call-page", False)
    stage.until_seated(dewi, budi)
    dewi.sees(dewi, budi)
    dewi.hears_nothing_from(rani)
    dewi.hears_from(budi, now())
    rani.until("id:chat-call")
    rani.picture("sudah-keluar")


def the_line(stage, rani, dewi, budi):
    """After the last one has left, the line says so to everybody."""
    dewi.press("id:call-leave")
    budi.press("id:call-leave")
    line = stage.ends("talked")
    for person in (rani, dewi, budi):
        person.until("id:call-page", False)
        person.until(f"id:call-again-{line}")
        person.until(f"id:replies-{line}")
        person.reads(line, "line.call_over")
    guests = stage.sql(f"SELECT count(*) FROM call_people WHERE call_id = {line}")
    expect(guests == "3", f"{guests} were there")
    rani.no_notices()
    rani.picture("baris-setelah-panggilan")
    dewi.picture("the-line-afterwards")


def nobody_came(stage, rani, dewi, budi):
    """A call to which nobody came leaves no line."""
    rani.call()
    rani.until(f"id:caller-{rani.member}")
    line = stage.last_call()[0]
    dewi.until(f"id:call-join-{line}")
    rani.press("id:call-leave")
    dewi.until(f"id:call-join-{line}", False)
    until(lambda: stage.sql(f"SELECT count(*) FROM messages WHERE id = {line}") == "0",
          "the line to be gone")
    rani.until("id:call-page", False)
    expect(not rani.has(f"id:call-again-{line}"), "nothing to call again")
