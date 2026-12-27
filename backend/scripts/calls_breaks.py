"""What happens to a call when a program is killed in the middle: the server, an
application, and LiveKit."""

import time

from calls_stage import measured, now
from chat_stage import tell, until
from two_apps import expect


def breaks(stage):
    rani = stage.person("Rani", "id", "light")
    dewi = stage.person("Dewi", "en", "dark")
    people = (rani, dewi)
    for person in people:
        person.go("umum")
    rani.call()
    dewi.until("id:chat-call " + dewi.say_word("call.join_label", count=1))
    dewi.press("id:chat-call")
    for one, other in ((rani, dewi), (dewi, rani)):
        one.press("id:call-camera")
        other.pictures_of(one)
    for scene in (server_killed, livekit_killed, app_killed, livekit_away):
        tell(stage, scene)
        scene(stage, *people)
        stage.agree(*people, most=60)
    stage.nothing_secret()


def both_ways(rani, dewi, most=40):
    """Sound and pictures, both of them new."""
    since = now()
    for one, other in ((rani, dewi), (dewi, rani)):
        one.hears_from(other, since, most)
        one.pictures_of(other, most=most)


def server_killed(stage, rani, dewi):
    """Nobody notices in the call when our server dies and comes back."""
    stage.server.child.kill()
    stage.server.child.wait(timeout=10)
    time.sleep(12)
    both_ways(rani, dewi, most=5)
    # What is done meanwhile reaches the other one without the server.
    rani.press("id:call-hand")
    dewi.tile_says(rani, "call.hand_is_up")
    rani.picture("tanpa-server")
    stage.server.start()
    for person in (rani, dewi):
        person.until("id:connection-line", False, most=60)
    # Longer than a sweep and the patience with whoever is missing.
    time.sleep(45)
    stage.until_seated(rani, dewi, most=1)
    both_ways(rani, dewi, most=5)
    rani.press("id:call-hand")


def livekit_killed(stage, rani, dewi):
    """LiveKit dies and comes back after three seconds, and so do both."""
    stage.server.livekit.kill()
    since = time.monotonic()
    time.sleep(3)
    stage.server.livekit.start()
    both_ways(rani, dewi)
    measured(stage, f"LiveKit away for 3 s: all of it back {time.monotonic() - since:.1f} s"
                    " after the kill")
    time.sleep(45)
    stage.until_seated(rani, dewi, most=1)
    both_ways(rani, dewi, most=5)
    for person in (rani, dewi):
        person.sees(rani, dewi)


def app_killed(stage, rani, dewi):
    """An application that is killed leaves the call within about a minute, and
    joins again after its start."""
    dewi.kill()
    since = time.monotonic()
    stage.until_seated(rani, most=80)
    measured(stage, f"an application killed: its seat over after"
                    f" {time.monotonic() - since:.0f} s")
    rani.sees(rani)
    rani.picture("sendirian")
    dewi.begin()
    dewi.go("umum")
    expect(not dewi.has("id:call-page"), "nobody is in a call after a start")
    dewi.press("id:chat-call")
    dewi.press("id:call-camera")
    both_ways(rani, dewi)


def livekit_away(stage, rani, dewi):
    """LiveKit stays away. Both are told, the call ends, and they can call again once
    it is back."""
    stage.server.livekit.kill()
    since = time.monotonic()
    reconnecting = rani.words["call.reconnecting"]
    until(lambda: reconnecting in (rani.one("id:call-state")["label"] or ""),
          "the page to say that it reconnects", most=30)
    measured(stage, f"told of the lost connection after {time.monotonic() - since:.0f} s")
    rani.picture("menyambungkan-lagi")
    until(lambda: not stage.seats(), "every seat to be over", most=80)
    measured(stage, f"LiveKit gone for good: the call over after"
                    f" {time.monotonic() - since:.0f} s")
    for person in (rani, dewi):
        person.says_word("call.over")
        person.until("id:call-page", False)
    rani.picture("livekit-mati")
    dewi.picture("livekit-off")
    stage.server.livekit.start()
    for person in (rani, dewi):
        person.no_notices()
    rani.call()
    rani.until(f"id:caller-{rani.member}", most=20)
    dewi.press("id:chat-call")
    both = now()
    rani.hears_from(dewi, both)
    dewi.hears_from(rani, both)
    dewi.press("id:call-leave")
    rani.press("id:call-leave")
    stage.ends("talked")
