//! Calls of the open workspace: asks the server for a seat, holds the media of
//! that seat, and puts what they tell on the screen. See
//! `backend/docs/ARCHITECTURE.md`, sections 73 and 78.
//!
//! The rule for the session is the seat in the workspace: whatever takes that
//! away (leaving, another workspace, the server) ends the session with the next
//! change that is noticed.

use std::{collections::HashMap, pin::Pin, time::Duration};

use gpui_kit::{ActivityGuard, Context, Result, Task};
use inupm_domain::{
    Call, CallEnd, CallId, CallState, CallerFacts, ConversationId, Delivery, MeetingId, MemberId,
    MessageId, ReactionKind, Workspace, sync::Replica,
};
use inupm_media::{
    DeviceChoice, Devices, End, Fact, Facts, Frames, Line, Media, Person, Reaction, Session,
    Source, Tile, TileKind, Trouble,
};
use inupm_protocol::{
    self as wire, CallAnswer, CallPass, CallSeat, DeclineCall, Done, JoinCall, LeaveCall, Secret,
    StartCall, calls,
};
use inupm_ui::Preferences;
use serde::Serialize;

use super::{Failure, Remote, RemoteEvent, line::dice, pause::Pauses};
use crate::APP_NAME;

/// How long a reaction stays above someone.
pub const REACTION: Duration = Duration::from_secs(4);
/// A conversation that the server does not have by then is not called.
const LONGEST: Duration = Duration::from_secs(20);
/// How often a seat is given back before the server has to notice by itself.
const TRIES: u32 = 5;
/// LiveKit can say that a stay is over before the server says why.
const HEARS_WHY: Duration = Duration::from_millis(1500);
/// How long the page says that what someone chose to share is gone.
pub const GONE: Duration = Duration::from_secs(8);

/// What the window says about a call that did not begin or that ended without
/// the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallNews {
    Full,
    /// The one that someone wanted to join.
    Gone,
    NotHere,
    /// The same two for a planned meeting.
    MeetingFull,
    MeetingShut,
    TooMany,
    Failing,
    /// The media gave up. The call may go on, and can be joined again.
    Lost(CallPlace),
    Elsewhere,
    NoAccess,
    Over,
    Unanswered,
    Declined,
}

/// Where people talk: in a conversation, or at a meeting that was planned there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallPlace {
    pub chat: ConversationId,
    pub meeting: Option<MeetingId>,
}

#[derive(Default)]
pub struct Calls {
    /// Made for the first call.
    media: Option<Media>,
    asking: Option<Asking>,
    stay: Option<Stay>,
    count: u64,
    /// Whether the page of the call is in sight.
    is_seen: bool,
}

impl Calls {
    /// What was called or is called in goes on under another ID.
    pub(super) fn follow_move(&mut self, from: ConversationId, to: ConversationId) {
        let asking = self.asking.iter_mut().map(|it| &mut it.place.chat);
        let stay = self.stay.iter_mut().map(|it| &mut it.place.chat);
        for chat in asking.chain(stay).filter(|it| **it == from) {
            *chat = to;
        }
    }
}

/// What the server was asked for, or will be once it has the conversation and the
/// meeting.
struct Asking {
    number: u64,
    place: CallPlace,
    /// A known call is joined, and never started anew by mistake.
    call: Option<CallId>,
    office: wire::WorkspaceId,
    is_sent: bool,
    _limit: Task<()>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Asked {
    Start(StartCall),
    Join(JoinCall),
}

/// What the person does with their own part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Own {
    is_muted: bool,
    has_camera: bool,
    has_hand_up: bool,
}

/// What of it the media did not confirm yet. Until then a fact from before does
/// not take it back.
#[derive(Clone, Copy, Debug, Default)]
struct Wished {
    is_muted: Option<bool>,
    has_camera: Option<bool>,
    has_hand_up: Option<bool>,
}

/// This device in a call.
pub struct Stay {
    /// Only without one in unit tests, which play the media themselves.
    session: Option<Session>,
    seat: CallSeat,
    call: CallId,
    id: wire::MessageId,
    place: CallPlace,
    /// Of the workspace, also after another one was opened.
    office: wire::WorkspaceId,
    token: Option<Secret>,
    line: Line,
    people: Vec<Person>,
    speaking: Vec<MemberId>,
    tiles: Vec<Tile>,
    devices: Devices,
    troubles: Vec<Trouble>,
    /// Takes [`Trouble::ScreenGone`] away, which is about one choice only.
    forgets_gone: Task<()>,
    shown: Own,
    wished: Wished,
    /// Each takes a reaction away again.
    reactions: HashMap<MemberId, Task<()>>,
    _facts: Task<()>,
    /// While it is there, the computer does not fall asleep by itself. `None` on
    /// macOS, where the media keep it awake in a way that also prevents App Nap.
    _awake: Option<Task<Result<ActivityGuard>>>,
}

/// Settles one part of what the person wished with what the media say.
fn settle(wished: &mut Option<bool>, heard: bool) -> bool {
    match *wished {
        Some(wish) if wish != heard => wish,
        _ => {
            *wished = None;
            heard
        }
    }
}

fn wish(wished: &mut Option<bool>, before: bool, now: bool) -> bool {
    if before != now {
        *wished = Some(now);
    }
    before != now
}

impl Stay {
    pub fn seat(&self) -> CallSeat {
        self.seat
    }

    pub fn line(&self) -> Line {
        self.line
    }

    pub fn devices(&self) -> &Devices {
        &self.devices
    }

    /// What the call goes on without.
    pub fn troubles(&self) -> &[Trouble] {
        &self.troubles
    }

    /// Someone who is connected.
    pub fn person(&self, member: MemberId) -> Option<&Person> {
        let mut people = self.people.iter();
        people.find(|it| MemberId::from(it.seat.member) == member)
    }

    pub fn tile(&self, member: MemberId, kind: TileKind) -> Option<Tile> {
        let seat = self.person(member)?.seat;
        let tile = Tile { seat, kind };
        self.tiles.contains(&tile).then_some(tile)
    }

    pub fn is_sharing(&self) -> bool {
        let mut people = self.people.iter();
        people.any(|it| it.seat == self.seat && it.is_sharing)
    }

    fn hear_people(&mut self, mut people: Vec<Person>) {
        // One seat of someone can still be there when the next one comes.
        let latest = people.clone();
        people.retain(|it| {
            let mut others = latest.iter();
            !others
                .any(|other| other.seat.member == it.seat.member && other.seat.stay > it.seat.stay)
        });
        let was_sharing = self.is_sharing();
        let before = std::mem::replace(&mut self.people, people);
        let is_taken_over = self.people.iter().any(|it| {
            let known = before.iter().find(|old| old.seat == it.seat);
            it.seat != self.seat && it.is_sharing && !known.is_some_and(|old| old.is_sharing)
        });
        if was_sharing && is_taken_over {
            self.share(false);
        }
        let mine = self.people.iter().find(|it| it.seat == self.seat).copied();
        if let Some(mine) = mine {
            self.shown = Own {
                is_muted: settle(&mut self.wished.is_muted, mine.is_muted),
                has_camera: settle(&mut self.wished.has_camera, mine.has_camera),
                has_hand_up: settle(&mut self.wished.has_hand_up, mine.has_hand_up),
            };
            self.troubles.retain(|it| match it {
                Trouble::MicrophoneRefused | Trouble::NoMicrophone | Trouble::MicrophoneFailed => {
                    mine.is_muted
                }
                Trouble::CameraRefused | Trouble::NoCamera | Trouble::CameraFailed => {
                    !mine.has_camera
                }
                Trouble::ScreenRefused | Trouble::ScreenGone | Trouble::NoSharing => {
                    !mine.is_sharing
                }
                Trouble::NoSpeaker => true,
            });
        }
    }

    /// What the screen shows of everyone. The own part is what the person wished.
    fn facts(&self) -> Vec<CallerFacts> {
        let mut facts: Vec<_> = self
            .people
            .iter()
            .map(|it| CallerFacts {
                member: it.seat.member.into(),
                is_muted: it.is_muted,
                has_camera: it.has_camera,
                has_hand_up: it.has_hand_up,
                is_sharing: it.is_sharing,
            })
            .collect();
        let me = MemberId::from(self.seat.member);
        facts.retain(|it| it.member != me);
        facts.push(CallerFacts {
            member: me,
            is_muted: self.shown.is_muted,
            has_camera: self.shown.has_camera,
            has_hand_up: self.shown.has_hand_up,
            is_sharing: self.is_sharing(),
        });
        facts
    }

    /// The call goes on without something, so the wish for it is over.
    fn hear_trouble(&mut self, trouble: Trouble) {
        match trouble {
            Trouble::MicrophoneRefused | Trouble::NoMicrophone | Trouble::MicrophoneFailed => {
                self.wished.is_muted = None;
                self.shown.is_muted = true;
            }
            Trouble::CameraRefused | Trouble::NoCamera | Trouble::CameraFailed => {
                self.wished.has_camera = None;
                self.shown.has_camera = false;
            }
            Trouble::ScreenRefused
            | Trouble::ScreenGone
            | Trouble::NoSharing
            | Trouble::NoSpeaker => {}
        }
        if !self.troubles.contains(&trouble) {
            self.troubles.push(trouble);
        }
    }

    fn left(&self) -> LeaveCall {
        LeaveCall {
            call: self.id,
            seat: self.seat,
        }
    }

    /// What to say after the record took the seat away. Whoever left by
    /// themselves knows.
    fn over(&self, data: &Workspace) -> Option<CallNews> {
        if !data.can_write(self.place.chat) {
            return Some(CallNews::NoAccess);
        }
        let call = data.call(self.call);
        call.is_none_or(Call::is_over).then(|| ended(call))
    }

    /// Hands on what the person changed.
    fn follow_own(&mut self, now: Own) {
        let before = std::mem::replace(&mut self.shown, now);
        let wished = &mut self.wished;
        let is_muted = wish(&mut wished.is_muted, before.is_muted, now.is_muted);
        let has_camera = wish(&mut wished.has_camera, before.has_camera, now.has_camera);
        let has_hand_up = wish(&mut wished.has_hand_up, before.has_hand_up, now.has_hand_up);
        let Some(session) = &self.session else {
            return;
        };
        if is_muted {
            session.set_muted(now.is_muted);
        }
        if has_camera {
            session.set_camera(now.has_camera);
        }
        if has_hand_up {
            session.set_hand(now.has_hand_up);
        }
    }

    fn share(&self, is_on: bool) {
        if let Some(session) = &self.session {
            // Whoever chose nothing the last time is asked again.
            session.set_sharing(false);
            session.set_sharing(is_on);
        }
    }
}

fn kind_of(reaction: Reaction) -> ReactionKind {
    match reaction {
        Reaction::Agree => ReactionKind::Agree,
        Reaction::Love => ReactionKind::Love,
        Reaction::Done => ReactionKind::Done,
        Reaction::Seen => ReactionKind::Seen,
        Reaction::Celebrate => ReactionKind::Celebrate,
        Reaction::Funny => ReactionKind::Funny,
    }
}

fn reaction_of(kind: &ReactionKind) -> Option<Reaction> {
    Some(match kind {
        ReactionKind::Agree => Reaction::Agree,
        ReactionKind::Love => Reaction::Love,
        ReactionKind::Done => Reaction::Done,
        ReactionKind::Seen => Reaction::Seen,
        ReactionKind::Celebrate => Reaction::Celebrate,
        ReactionKind::Funny => Reaction::Funny,
        ReactionKind::Emoji(_) => return None,
    })
}

fn choice(cx: &gpui_kit::App) -> DeviceChoice {
    let chosen = Preferences::get(cx);
    DeviceChoice {
        microphone: chosen.microphone.clone(),
        speaker: chosen.speaker.clone(),
        camera: chosen.camera.clone(),
    }
}

impl Remote {
    /// Where someone calls, until the server answers.
    pub fn called_place(&self) -> Option<CallPlace> {
        self.calls.asking.as_ref().map(|it| it.place)
    }

    /// Whether this ringing call is being answered.
    pub fn is_answering(&self, id: CallId) -> bool {
        let asking = self.calls.asking.as_ref();
        asking.is_some_and(|it| it.call == Some(id))
    }

    pub fn stay(&self) -> Option<&Stay> {
        self.calls.stay.as_ref()
    }

    /// Joins a call, or calls in a conversation or at a meeting. The answer comes as a change of
    /// the workspace or as [`RemoteEvent::Call`].
    pub fn call(&mut self, place: CallPlace, call: Option<CallId>, cx: &mut Context<Self>) {
        let Some(office) = self.replica.as_ref().map(Replica::id_on_server) else {
            return;
        };
        if self.called_place() == Some(place) {
            return;
        }
        self.calls.count += 1;
        let number = self.calls.count;
        let limit = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LONGEST).await;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                let asking = this.calls.asking.as_ref();
                if asking.is_some_and(|it| it.number == number && !it.is_sent) {
                    this.refuse_call(CallNews::Failing, cx);
                }
            });
        });
        self.calls.asking = Some(Asking {
            number,
            place,
            call,
            office,
            is_sent: false,
            _limit: limit,
        });
        cx.notify();
        self.send_call(cx);
    }

    /// Nobody waits for the answer any more. A seat that still comes with it is
    /// given back.
    pub fn stop_calling(&mut self, cx: &mut Context<Self>) -> bool {
        let is_asking = self.calls.asking.take().is_some();
        if is_asking {
            cx.notify();
        }
        is_asking
    }

    /// Gives a seat back, also one that nobody ever sat on. Tried a few times, and
    /// after that the server notices by itself.
    fn give_back(
        &mut self,
        office: wire::WorkspaceId,
        token: Option<Secret>,
        left: LeaveCall,
        cx: &mut Context<Self>,
    ) {
        self.run_errand(cx, async move |this, cx| {
            let mut pauses = Pauses::default();
            for _ in 0..TRIES {
                let asked = this.update(cx, |this, _| {
                    let path = calls::leave(office);
                    this.asker.post::<Done, _>(&path, token, &left)
                });
                // An error means that the application ends.
                let Ok(asked) = asked else {
                    return;
                };
                match asked.await {
                    Err(Failure::Failing | Failure::Unreachable | Failure::TooMany(_)) => {}
                    _ => return,
                }
                cx.background_executor().timer(pauses.next(dice())).await;
            }
        });
    }

    fn let_go_of(&mut self, stay: Stay, cx: &mut Context<Self>) {
        let left = stay.left();
        let (office, token) = (stay.office, stay.token);
        // This ends sound and picture before anything waits for the server.
        drop(stay);
        self.give_back(office, token, left, cx);
        cx.notify();
    }

    /// Nothing of the session that ends goes on.
    pub(super) fn end_calls(&mut self, cx: &mut Context<Self>) {
        self.calls.asking = None;
        if let Some(stay) = self.calls.stay.take() {
            self.let_go_of(stay, cx);
        }
    }

    /// The application ends. What the server does not hear in this moment it
    /// notices by itself.
    pub(super) fn leave_at_the_end(&mut self) -> impl Future<Output = ()> + use<> {
        let asked = self.calls.stay.take().map(|stay| {
            let path = calls::leave(stay.office);
            self.asker.post::<Done, _>(&path, stay.token, &stay.left())
        });
        async move {
            if let Some(asked) = asked {
                _ = asked.await;
            }
        }
    }

    pub fn decline_call(&mut self, id: CallId, cx: &mut Context<Self>) {
        let office = self.replica.as_ref().map(Replica::id_on_server);
        let Some((office, call)) = office.zip(wire::MessageId::new(id.0)) else {
            return;
        };
        let path = calls::decline(office);
        let asked = self
            .asker
            .post::<Done, _>(&path, self.session, &DeclineCall { call });
        // One that does not arrive only rings on elsewhere until it is over.
        self.run_errand(cx, async move |_, _| _ = asked.await);
    }

    fn refuse_call(&mut self, why: CallNews, cx: &mut Context<Self>) {
        self.calls.asking = None;
        cx.emit(RemoteEvent::Call(why));
        cx.notify();
    }

    /// Asks the server, once it can know the conversation. Never asked again
    /// without the person.
    fn send_call(&mut self, cx: &mut Context<Self>) {
        let (Some(asking), Some(replica)) = (&mut self.calls.asking, &self.replica) else {
            return;
        };
        if asking.is_sent {
            return;
        }
        let office = replica.id_on_server();
        let (path, body) = if let Some(call) = asking.call {
            let Some(call) = wire::MessageId::new(call.0) else {
                return;
            };
            (calls::join(office), Asked::Join(JoinCall { call }))
        } else {
            let CallPlace { chat, meeting } = asking.place;
            let is_known = replica.has_conversation(chat)
                && meeting.is_none_or(|it| !is_waiting(self.workspace.read(cx), chat, it));
            let Some(conversation) = chat.on_wire().filter(|_| is_known) else {
                return;
            };
            let start = StartCall {
                conversation,
                meeting: meeting.and_then(|it| wire::MessageId::new(it.0)),
            };
            (calls::start(office), Asked::Start(start))
        };
        asking.is_sent = true;
        let number = asking.number;
        let token = self.session;
        let asked = self.asker.post::<CallAnswer, _>(&path, token, &body);
        self.run_errand(cx, async move |this, cx| {
            let answer = asked.await;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                this.hear_call(number, (office, token), answer, cx);
            });
        });
    }

    fn hear_call(
        &mut self,
        number: u64,
        (office, token): (wire::WorkspaceId, Option<Secret>),
        answer: Result<CallAnswer, Failure>,
        cx: &mut Context<Self>,
    ) {
        let asking = self.calls.asking.as_ref();
        let asking = asking.filter(|it| it.number == number);
        let is_known = asking.map(|it| it.call.is_some());
        let is_meeting = asking.is_some_and(|it| it.place.meeting.is_some());
        let why = match answer {
            Ok(CallAnswer::In(pass)) => {
                if is_known.is_some() && self.sit_down(&pass, office, token, cx) {
                    return;
                }
                let left = LeaveCall {
                    call: pass.call.id,
                    seat: pass.seat,
                };
                self.give_back(office, token, left, cx);
                CallNews::Failing
            }
            Ok(CallAnswer::Full) if is_meeting => CallNews::MeetingFull,
            Ok(CallAnswer::Full) => CallNews::Full,
            Err(Failure::Unavailable) if is_known == Some(true) => CallNews::Gone,
            Err(Failure::Unavailable) if is_meeting => CallNews::MeetingShut,
            Err(Failure::Unavailable) => CallNews::NotHere,
            Err(Failure::TooMany(_)) => CallNews::TooMany,
            Ok(CallAnswer::Unknown) | Err(_) => CallNews::Failing,
        };
        // Whoever gave up waiting does not want to hear of it.
        if is_known.is_some() {
            self.refuse_call(why, cx);
        }
    }

    /// Takes the seat that the server gave, and connects.
    fn sit_down(
        &mut self,
        pass: &CallPass,
        office: wire::WorkspaceId,
        token: Option<Secret>,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_seated = self.workspace.update(cx, |data, cx| {
            let is_seated = data.joined_call(pass);
            if is_seated {
                cx.notify();
            }
            is_seated
        });
        if !is_seated {
            return false;
        }
        let (session, facts) = self.connect_media(pass, cx).unzip();
        if session.is_none() && !cfg!(test) {
            self.workspace.update(cx, |data, cx| {
                data.leave_call();
                cx.notify();
            });
            return false;
        }
        let seat = pass.seat;
        let hearing = cx.spawn(async move |this, cx| {
            let Some(mut facts) = facts else {
                return;
            };
            while let Some(fact) = facts.next().await {
                if this
                    .update(cx, |this, cx| this.hear_fact(seat, fact, cx))
                    .is_err()
                {
                    return;
                }
            }
        });
        self.calls.asking = None;
        let stay = Stay {
            session,
            seat,
            call: CallId(pass.call.id.get()),
            id: pass.call.id,
            place: CallPlace {
                chat: pass.call.conversation.into(),
                meeting: pass.call.meeting.map(|it| MeetingId(it.get())),
            },
            office,
            token,
            line: Line::Connecting,
            people: Vec::new(),
            speaking: Vec::new(),
            tiles: Vec::new(),
            devices: Devices::default(),
            troubles: Vec::new(),
            shown: Own::default(),
            wished: Wished::default(),
            forgets_gone: Task::ready(()),
            reactions: HashMap::new(),
            _facts: hearing,
            _awake: (cfg!(test) || !cfg!(target_os = "macos"))
                .then(|| cx.prevent_idle_sleep("A call")),
        };
        if let Some(before) = self.calls.stay.replace(stay) {
            self.let_go_of(before, cx);
        }
        cx.notify();
        true
    }

    fn connect_media(&mut self, pass: &CallPass, cx: &Context<Self>) -> Option<(Session, Facts)> {
        Some(self.media()?.join(pass, &choice(cx)))
    }

    /// Never in a unit test: those play the facts themselves, and no test may
    /// open a microphone.
    fn media(&mut self) -> Option<&Media> {
        if cfg!(test) {
            return None;
        }
        if self.calls.media.is_none() {
            match Media::new() {
                Ok(media) => self.calls.media = Some(media),
                Err(error) => eprintln!("{APP_NAME}: {error}"),
            }
        }
        self.calls.media.as_ref()
    }

    // During a call

    /// Compares the call with the screen. Runs after every change of the
    /// workspace.
    pub(super) fn follow_call(&mut self, cx: &mut Context<Self>) {
        let office = self.replica.as_ref().map(Replica::id_on_server);
        let asking = self.calls.asking.as_ref();
        if asking.is_some_and(|it| Some(it.office) != office) {
            self.calls.asking = None;
            cx.notify();
        }
        let data = self.workspace.read(cx);
        let seat = data.call_seat();
        let me = data.my_call().and_then(|call| call.caller(data.me()));
        let own = me.map(|me| Own {
            is_muted: me.is_muted,
            has_camera: me.has_camera,
            has_hand_up: me.has_hand_up,
        });
        if let Some(stay) = &mut self.calls.stay {
            if seat != Some(stay.seat) {
                let news = (office == Some(stay.office))
                    .then(|| stay.over(data))
                    .flatten();
                if let Some(news) = news {
                    cx.emit(RemoteEvent::Call(news));
                }
                if let Some(stay) = self.calls.stay.take() {
                    self.let_go_of(stay, cx);
                }
            } else if let Some(own) = own {
                stay.follow_own(own);
            }
        }
        self.send_call(cx);
    }

    /// Takes in what the media tell.
    pub(super) fn hear_fact(&mut self, seat: CallSeat, fact: Fact, cx: &mut Context<Self>) {
        let Some(stay) = self.calls.stay.as_mut().filter(|it| it.seat == seat) else {
            return;
        };
        match fact {
            Fact::Line(Line::Ended(end)) => {
                self.hear_end(end, cx);
                return;
            }
            Fact::Line(line) => stay.line = line,
            Fact::People(people) => {
                stay.hear_people(people);
                self.show_callers(cx);
            }
            Fact::Speaking(seats) => {
                stay.speaking = seats.iter().map(|it| it.member.into()).collect();
                self.show_speakers(cx);
                // Only the people changed, and that is in the workspace.
                return;
            }
            Fact::Reacted { seat, reaction } => {
                self.show_reaction(seat.member.into(), reaction, cx);
                return;
            }
            Fact::Tiles(tiles) => stay.tiles = tiles,
            Fact::Devices(devices) => stay.devices = devices,
            Fact::Trouble(trouble) => {
                stay.hear_trouble(trouble);
                if trouble == Trouble::ScreenGone {
                    stay.forgets_gone = cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(GONE).await;
                        // An error means that the application ends.
                        _ = this.update(cx, Self::forget_gone);
                    });
                }
                self.show_callers(cx);
            }
        }
        cx.notify();
    }

    fn hear_end(&mut self, end: End, cx: &mut Context<Self>) {
        let Some(stay) = self.calls.stay.take() else {
            return;
        };
        self.workspace.update(cx, |data, cx| {
            let is_changed = match end {
                End::Removed => data.lose_seat(),
                End::Left | End::Lost => data.leave_call(),
            };
            if is_changed {
                cx.notify();
            }
        });
        let (call, place, office) = (stay.call, stay.place, stay.office);
        self.let_go_of(stay, cx);
        match end {
            End::Left => {}
            End::Lost => cx.emit(RemoteEvent::Call(CallNews::Lost(place))),
            End::Removed => self.run_errand(cx, async move |this, cx| {
                cx.background_executor().timer(HEARS_WHY).await;
                // An error means that the application ends.
                _ = this.update(cx, |this, cx| {
                    let open = this.replica.as_ref().map(Replica::id_on_server);
                    // Whoever is in a call again knows enough.
                    if open == Some(office) && this.calls.stay.is_none() {
                        let news = why_removed(this.workspace.read(cx), call, place);
                        cx.emit(RemoteEvent::Call(news));
                    }
                });
            }),
        }
    }

    fn change_call(&self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Workspace) -> bool) {
        self.workspace.update(cx, |data, cx| {
            if edit(data) {
                cx.notify();
            }
        });
    }

    fn show_callers(&self, cx: &mut Context<Self>) {
        if let Some(stay) = self.stay() {
            let facts = stay.facts();
            self.change_call(cx, |data| data.hear_callers(&facts));
        }
    }

    /// Nobody is drawn as speaking while nobody could see it.
    fn show_speakers(&self, cx: &mut Context<Self>) {
        if let Some(stay) = self.stay() {
            let speaking = if self.calls.is_seen {
                stay.speaking.as_slice()
            } else {
                &[]
            };
            self.change_call(cx, |data| data.hear_speakers(speaking));
        }
    }

    pub fn see_call(&mut self, is_seen: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.calls.is_seen, is_seen) != is_seen {
            self.show_speakers(cx);
        }
    }

    fn show_reaction(&mut self, member: MemberId, reaction: Reaction, cx: &mut Context<Self>) {
        self.change_call(cx, |data| {
            data.show_reaction(member, Some(&kind_of(reaction)))
        });
        let ending = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REACTION).await;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                this.change_call(cx, |data| data.show_reaction(member, None));
            });
        });
        if let Some(stay) = &mut self.calls.stay {
            stay.reactions.insert(member, ending);
        }
    }

    pub fn react_in_call(&self, kind: &ReactionKind) {
        let session = self.stay().and_then(|it| it.session.as_ref());
        if let Some((session, reaction)) = session.zip(reaction_of(kind)) {
            session.react(reaction);
        }
    }

    /// The screen only says so once it is so: the person still has to choose
    /// what to show. Where the system does not ask them, [`Self::share`] begins it.
    pub fn toggle_sharing(&self) {
        if let Some(stay) = self.stay() {
            stay.share(!stay.is_sharing());
        }
    }

    fn forget_gone(&mut self, cx: &mut Context<Self>) {
        if let Some(stay) = &mut self.calls.stay {
            stay.troubles.retain(|it| *it != Trouble::ScreenGone);
            cx.notify();
        }
    }

    /// What [`Self::share`] can share now, for someone who chooses anew.
    pub fn sources(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Pin<Box<dyn Future<Output = Vec<Source>>>> {
        self.forget_gone(cx);
        let looking = self.media().map(Media::sources);
        match looking {
            Some(looking) => Box::pin(looking),
            None => Box::pin(async { Vec::new() }),
        }
    }

    /// Shares what was chosen during the stay on `seat`, and nothing after it.
    pub fn share(&self, seat: CallSeat, source: Source) {
        let stay = self.stay().filter(|it| it.seat == seat);
        if let Some(session) = stay.and_then(|it| it.session.as_ref()) {
            session.share(source);
        }
    }

    /// Uses the devices of the preferences from now on.
    pub fn choose_devices(&self, cx: &Context<Self>) {
        if let Some(session) = self.stay().and_then(|it| it.session.as_ref()) {
            session.choose(choice(cx));
        }
    }

    /// Only these pictures come from now on.
    pub fn look_at(&self, tiles: Vec<Tile>) {
        if let Some(session) = self.stay().and_then(|it| it.session.as_ref()) {
            session.look_at(tiles);
        }
    }

    pub fn frames(&self, tile: Tile) -> Option<Frames> {
        let session = self.stay()?.session.as_ref()?;
        Some(session.frames(tile))
    }
}

/// Whether the server does not have a meeting yet. Its line has the same ID.
fn is_waiting(data: &Workspace, chat: ConversationId, meeting: MeetingId) -> bool {
    let line = data.message(chat, MessageId(meeting.0));
    line.is_some_and(|it| it.delivery == Delivery::Sending)
}

/// What the record says about a call that this device was taken out of.
fn why_removed(data: &Workspace, call: CallId, place: CallPlace) -> CallNews {
    match data.call(call) {
        _ if !data.can_write(place.chat) => CallNews::NoAccess,
        Some(call) if !call.is_over() && call.caller(data.me()).is_some() => CallNews::Elsewhere,
        // The server gave up on a connection that LiveKit still had.
        Some(call) if !call.is_over() => CallNews::Lost(place),
        call => ended(call),
    }
}

fn ended(call: Option<&Call>) -> CallNews {
    match call.map(|it| it.state) {
        Some(CallState::Over(CallEnd::Unanswered)) => CallNews::Unanswered,
        Some(CallState::Over(CallEnd::Declined)) => CallNews::Declined,
        _ => CallNews::Over,
    }
}
