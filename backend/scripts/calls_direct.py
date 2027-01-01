"""Two people, one of them with two devices: ringing and every way that it ends,
and all that arrives on the other side."""

from calls_stage import measured, now
from chat_stage import tell, until
from two_apps import expect


def direct(stage):
    rani = stage.person("Rani", "id", "light")
    laptop = stage.start_laptop("en", "dark")
    dewi = stage.person("Dewi", "id", "dark", picks=True)
    people = (rani, laptop, dewi)
    for scene in (answering, muting, camera, sharing, hand_and_reactions, moving, hanging_up,
                  idle_again, declining, giving_up, ringing_out):
        tell(stage, scene)
        scene(stage, *people)
        stage.agree(*people)
    stage.nothing_secret()


def answering(stage, rani, laptop, dewi):
    """Dewi calls Rani in a new chat. It rings on both devices, and stops on the
    laptop when Rani answers. Both hear each other."""
    dewi.press("id:new-chat")
    dewi.do("type Rani")
    dewi.do("key enter")
    dewi.rest()
    dewi.press("id:confirm-form")
    dewi.rest(400)
    asked = dewi.call("call.person", name="Rani")
    for person in (rani, laptop):
        person.until("id:answer-call", most=5)
    measured(stage, f"rang on both devices {now() - asked} ms after the click")
    dewi.until("id:call-waiting")
    dewi.picture("memanggil")
    rani.picture("panggilan-masuk")
    laptop.picture("someone-calls")
    answered = now()
    rani.do("click id:answer-call")
    heard = dewi.hears_from(rani, asked), rani.hears_from(dewi, asked)
    measured(stage, f"first sound after the click on answer: caller {heard[0] - answered} ms,"
                    f" callee {heard[1] - answered} ms")
    laptop.until("id:answer-call", False, most=5)
    for person in (rani, dewi):
        person.sees(rani, dewi)
        person.tile_says(rani if person is dewi else dewi, "office.speaking_now")
    stage.until_seated(rani, dewi)
    rani.picture("berbicara")
    dewi.picture("berbicara")
    rani.small_picture("berbicara")


def muting(stage, rani, laptop, dewi):
    """Whoever is muted is not heard, and it shows. A call in silence paints
    nothing."""
    for person, other in ((rani, dewi), (dewi, rani)):
        person.press("id:call-mute")
        other.hears_nothing_from(person)
        other.tile_says(person, "call.is_muted")
        person.until(f"id:call-mute {person.say_word('call.unmute')}")
    rani.picture("dibisukan")
    rani.rest(6000)
    painted, _, _ = rani.frames(5)
    load, memory = rani.cost(5)
    measured(stage, f"silent call without a picture: {painted} frames in 5 s,"
                    f" {load} % processor, {memory} MB")
    expect(painted <= 2, f"a silent call paints {painted} frames")
    for person, other in ((rani, dewi), (dewi, rani)):
        since = now()
        person.press("id:call-mute")
        other.hears_from(person, since)
        other.tile_says(person, "call.is_muted", False)


def camera(stage, rani, laptop, dewi):
    """The camera of Dewi is seen by Rani, and moves on the screen of both."""
    dewi.press("id:call-camera")
    count, size = rani.pictures_of(dewi, least=20, size="1280x720")
    rani.tile_says(dewi, "call.has_camera")
    rani.moves(f"id:caller-{dewi.member}")
    dewi.moves(f"id:caller-{dewi.member}")
    rani.picture("kamera")
    dewi.picture("kamera-sendiri")
    painted, _, _ = rani.frames(5)
    load, memory = rani.cost(5)
    _, mean, longest = rani.frames(0, forced=60)
    measured(stage, f"one picture, {size}, {count} arrive a second: {painted / 5:.0f} frames a"
                    f" second painted (0 if the window lies behind others), a frame costs"
                    f" {mean / 1000:.1f} ms, at most {longest / 1000:.1f} ms, {load} % processor, {memory} MB")
    dewi.press("id:call-camera")
    rani.no_pictures_of(dewi)
    rani.tile_says(dewi, "call.has_camera", False)


def sharing(stage, rani, laptop, dewi):
    """A shared window arrives in full size, next to the camera. Dewi picks it in the
    application, and nothing is shared before that."""
    dewi.press("id:call-share")
    dewi.until("id:share-window-0")
    dewi.picture("pilih-yang-dibagikan")
    expect(not dewi.has("id:shared-screen"), "nothing is shared yet")
    dewi.press("id:share-window-0")
    rani.pictures_of(dewi, "Screen", least=8, size="1920x1080")
    rani.until("id:shared-screen role:image")
    rani.moves("id:shared-screen")
    dewi.until("id:shared-screen")
    rani.press("id:call-camera")
    dewi.pictures_of(rani)
    rani.picture("layar-dibagikan")
    dewi.picture("membagikan-layar")
    rani.small_picture("layar-dibagikan")
    rani.press("id:call-camera")
    dewi.press("id:call-share")
    rani.until("id:shared-screen", False)
    rani.no_pictures_of(dewi, "Screen")


def hand_and_reactions(stage, rani, laptop, dewi):
    """A raised hand and a reaction are seen by the other one, and go again."""
    rani.press("id:call-hand")
    dewi.tile_says(rani, "call.hand_is_up")
    rani.press("id:call-react")
    rani.picture("pilih-reaksi")
    rani.press("id:call-react-Celebrate")
    dewi.tile_says(rani, "reaction.celebrate")
    dewi.picture("tangan-dan-reaksi")
    dewi.tile_says(rani, "reaction.celebrate", False)
    rani.press("id:call-hand")
    dewi.tile_says(rani, "call.hand_is_up", False)


def moving(stage, rani, laptop, dewi):
    """Rani goes on with the laptop. The first device says so, and Dewi hears the
    second one."""
    laptop.press(f"id:conversation-{stage.sql(DIRECT)}")
    since = now()
    laptop.press("id:chat-call")
    laptop.hears_from(dewi, since)
    rani.says_word("call.elsewhere")
    rani.until("id:call-page", False)
    rani.picture("di-perangkat-lain")
    dewi.hears_from(rani, now())
    dewi.sees(rani, dewi)
    laptop.sees(rani, dewi)
    laptop.picture("on-the-laptop")
    stage.until_seated(rani, dewi)


DIRECT = "SELECT id FROM conversations WHERE kind = 'direct'"


def hanging_up(stage, rani, laptop, dewi):
    """When Dewi hangs up the call is over for both, and the line says how long it
    was and who was there."""
    dewi.press("id:call-leave")
    laptop.says_word("call.over")
    line = stage.ends("talked")
    rani.press(f"id:conversation-{stage.sql(DIRECT)}")
    for person in (rani, laptop, dewi):
        person.until("id:call-page", False)
        person.until(f"id:call-again-{line}")
        person.reads(line, "line.call_over")
        person.no_notices()
    expect(stage.sql("SELECT count(*) FROM call_people WHERE left_at IS NULL") == "0", "no seat")
    rani.picture("setelah-panggilan")
    laptop.picture("after-the-call")


def idle_again(stage, rani, laptop, dewi):
    """After a call the application rests again."""
    dewi.settings("appearance")
    dewi.rest(12000)
    painted, _, _ = dewi.frames(10)
    load, memory = dewi.cost(10)
    measured(stage, f"after a call: {painted} frames in 10 s, {load} % processor, {memory} MB")
    expect(painted <= 1, f"an idle window paints {painted} frames")
    expect(load < 5, f"an idle application takes {load} % of a processor")


def declining(stage, rani, laptop, dewi):
    """Declining on one device ends it on all, and the caller hears of it."""
    rani.call("call.person", name="Dewi")
    dewi.until("id:decline-call")
    dewi.picture("panggilan-masuk-gelap")
    dewi.press("id:decline-call")
    rani.says_word("call.declined")
    rani.until("id:call-page", False)
    rani.picture("ditolak")
    line = stage.ends("declined")
    dewi.press(f"id:conversation-{stage.sql(DIRECT)}")
    dewi.reads(line, "line.call_declined")
    rani.reads(line, "line.call_refused")
    dewi.no_notices()
    dewi.picture("sudah-menolak")
    rani.no_notices()


def giving_up(stage, rani, laptop, dewi):
    """The caller gives up, and it stops ringing."""
    rani.call("call.person", name="Dewi")
    dewi.until("id:answer-call")
    rani.press("id:call-leave")
    dewi.until("id:answer-call", False, most=5)
    stage.ends("unanswered")
    rani.until("id:call-page", False)


def ringing_out(stage, rani, laptop, dewi):
    """Nobody answers. After half a minute it is a call that was missed, and Rani
    can ask to be called back."""
    since = now()
    rani.call("call.person", name="Dewi")
    dewi.until("id:answer-call")
    line = stage.ends("unanswered", most=40)
    took = now() - since
    expect(29_000 < took < 36_000, f"it rang for {took} ms")
    rani.says_word("call.unanswered")
    dewi.until("id:answer-call", False, most=5)
    rani.no_notices()
    rani.until(f"id:call-back-{line}")
    rani.reads(line, "line.call_unanswered")
    dewi.reads(line, "line.call_missed")
    rani.picture("tidak-dijawab")
    dewi.picture("tak-terjawab")
    rani.press(f"id:call-back-{line}")
    until(lambda: stage.sql("SELECT count(*) FROM messages WHERE body = $q$"
                            + rani.words["call.call_me"] + "$q$") == "1", "the wish")
