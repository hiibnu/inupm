//! One stay in one call.

use std::sync::{Arc, Weak};

use inupm_protocol::{CallPass, CallSeat};
use tokio::{
    runtime::Handle,
    sync::{mpsc, watch},
};

use crate::{
    DeviceChoice, End, Fact, Facts, Frames, Line, Person, Quality, Reaction, Source, Tile,
    frames::Pictures, room::stay,
};

/// What the application wants of the call, whatever is so already.
#[derive(Clone, Debug)]
pub(crate) struct Wanted {
    pub me: Person,
    pub choice: DeviceChoice,
    /// What is shared, if the application asked the person and not the system.
    pub source: Option<Source>,
    pub tiles: Vec<Tile>,
}

/// What the room has of its session.
pub(crate) struct Place {
    pub seat: CallSeat,
    pub wants: watch::Receiver<Wanted>,
    pub wanted: Weak<watch::Sender<Wanted>>,
    pub reacted: mpsc::UnboundedReceiver<Reaction>,
    pub pictures: Arc<Pictures>,
    pub tell: mpsc::UnboundedSender<Fact>,
    /// A tone and a pattern in place of the devices.
    pub is_made: bool,
}

/// Holds this device in a call. Dropping it leaves the room at LiveKit, and the
/// application still tells the server with [`LeaveCall`](inupm_protocol::LeaveCall).
/// Setting what is so already does nothing.
pub struct Session {
    seat: CallSeat,
    /// Only this one keeps the room open. The room borrows it to take back what
    /// did not work, so that wanting it again is something new.
    wanted: Arc<watch::Sender<Wanted>>,
    reactions: mpsc::UnboundedSender<Reaction>,
    pictures: Arc<Pictures>,
}

impl Session {
    pub fn seat(&self) -> CallSeat {
        self.seat
    }

    /// Turns the microphone off and on.
    pub fn set_muted(&self, is_muted: bool) {
        self.want(|it| &mut it.me.is_muted, is_muted);
    }

    /// The first time asks for the permission.
    pub fn set_camera(&self, is_on: bool) {
        self.want(|it| &mut it.me.has_camera, is_on);
    }

    /// Opens the picker of the system, where people choose a screen or a window.
    /// [`Person::is_sharing`] says when it began, also that nobody chose. Where
    /// [`Media::picks_source`](crate::Media::picks_source) is true there is no such
    /// picker, and only [`Self::share`] begins it. `false` ends both.
    pub fn set_sharing(&self, is_on: bool) {
        self.want_screen(is_on, None);
    }

    /// Shares one of [`Media::sources`](crate::Media::sources). If it is gone
    /// meanwhile, nothing is shared and [`Trouble::ScreenGone`](crate::Trouble::ScreenGone)
    /// comes.
    pub fn share(&self, source: Source) {
        self.want_screen(true, Some(source));
    }

    pub fn set_hand(&self, is_up: bool) {
        self.want(|it| &mut it.me.has_hand_up, is_up);
    }

    /// At most a few in a second. More of them are dropped.
    pub fn react(&self, reaction: Reaction) {
        // An error means that the call is over.
        _ = self.reactions.send(reaction);
    }

    /// Uses other devices from now on.
    pub fn choose(&self, choice: DeviceChoice) {
        self.want(|it| &mut it.choice, choice);
    }

    /// Receives these pictures and no others: those on the screen, at most
    /// [`CALL_PICTURES`](inupm_protocol::limits::CALL_PICTURES). None while the
    /// window is hidden.
    pub fn look_at(&self, tiles: Vec<Tile>) {
        self.want(|it| &mut it.tiles, tiles);
    }

    /// The pictures of one tile, also of the camera or screen of this device.
    /// They come only while [`Self::look_at`] names it.
    pub fn frames(&self, tile: Tile) -> Frames {
        self.pictures.frames(tile)
    }

    fn want_screen(&self, is_on: bool, source: Option<Source>) {
        self.wanted.send_if_modified(|wanted| {
            let is_new = wanted.me.is_sharing != is_on || wanted.source != source;
            wanted.me.is_sharing = is_on;
            wanted.source = source;
            is_new
        });
    }

    fn want<T: PartialEq>(&self, field: fn(&mut Wanted) -> &mut T, value: T) {
        self.wanted.send_if_modified(|wanted| {
            let field = field(wanted);
            let is_new = *field != value;
            *field = value;
            is_new
        });
    }
}

pub(crate) fn start(
    runtime: Option<&Handle>,
    pass: &CallPass,
    choice: &DeviceChoice,
    is_made: bool,
) -> (Session, Facts) {
    let (tell, facts) = mpsc::unbounded_channel();
    let (reactions, reacted) = mpsc::unbounded_channel();
    let wanted = Wanted {
        me: Person {
            seat: pass.seat,
            is_muted: false,
            has_camera: false,
            has_hand_up: false,
            is_sharing: false,
            quality: Quality::Unknown,
        },
        choice: choice.clone(),
        source: None,
        tiles: Vec::new(),
    };
    let (wanted, wants) = watch::channel(wanted);
    let wanted = Arc::new(wanted);
    let pictures = Arc::new(Pictures::default());
    let seat = pass.seat;
    if let Some(runtime) = runtime {
        let (url, token) = (pass.url.clone(), pass.token.clone());
        let place = Place {
            seat,
            wants,
            wanted: Arc::downgrade(&wanted),
            reacted,
            pictures: Arc::clone(&pictures),
            tell: tell.clone(),
            is_made,
        };
        let staying = async move { stay((&url, &token), place).await };
        tell_end(runtime, staying, tell);
    }
    let session = Session {
        seat,
        wanted,
        reactions,
        pictures,
    };
    (session, Facts(facts))
}

/// Also tells the end of a stay that panicked: nobody may believe that they are
/// heard after that.
fn tell_end(
    runtime: &Handle,
    staying: impl Future<Output = End> + Send + 'static,
    tell: mpsc::UnboundedSender<Fact>,
) {
    let staying = runtime.spawn(staying);
    runtime.spawn(async move {
        let end = staying.await.unwrap_or(End::Lost);
        // An error means that nobody listens any more.
        _ = tell.send(Fact::Line(Line::Ended(end)));
    });
}

#[cfg(test)]
mod tests {
    use inupm_protocol::{Call, CallState, ContentId, MemberId, Timestamp};

    use super::*;
    use crate::Media;

    #[test]
    fn a_stay_that_panics_ends() {
        let media = Media::made().expect("threads");
        let runtime = media.runtime.as_ref().expect("threads").handle();
        let (tell, mut facts) = mpsc::unbounded_channel();
        tell_end(runtime, async { panic!("on purpose") }, tell);
        let end = Fact::Line(Line::Ended(End::Lost));
        assert_eq!(facts.blocking_recv(), Some(end));
        assert_eq!(facts.blocking_recv(), None);
    }

    /// Links WebRTC and connects to nobody.
    #[test]
    fn a_call_that_cannot_be_reached_ends() {
        let member = MemberId::new(1).expect("an ID");
        let pass = CallPass {
            call: Call {
                id: inupm_protocol::MessageId::new(9).expect("an ID"),
                conversation: inupm_protocol::ConversationId::new(5).expect("an ID"),
                by: member,
                meeting: None,
                state: CallState::Running,
                started: Timestamp::from_unix_millis(0),
                ended: None,
                people: vec![member],
                guests: vec![member],
            },
            seat: CallSeat {
                member,
                stay: ContentId::new(7).expect("an ID"),
            },
            // The port that never listens.
            url: "ws://127.0.0.1:1".into(),
            token: "none".into(),
        };
        let media = Media::made().expect("threads");
        let (session, facts) = media.join(&pass, &DeviceChoice::default());
        let mut facts = facts;
        assert_eq!(session.seat(), pass.seat);
        let first = facts.0.blocking_recv();
        assert_eq!(first, Some(Fact::Line(Line::Connecting)));
        let last = facts.0.blocking_recv();
        assert_eq!(last, Some(Fact::Line(Line::Ended(End::Lost))));
        assert_eq!(facts.0.blocking_recv(), None);

        let (session, mut facts) = media.join(&pass, &DeviceChoice::default());
        drop(session);
        while facts.0.blocking_recv().is_some() {}
    }
}
