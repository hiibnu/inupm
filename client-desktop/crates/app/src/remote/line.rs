//! What goes over the wire and onto the disk, and in which order. See
//! `backend/docs/ARCHITECTURE.md`, sections 6 to 10.

use std::time::Duration;

use gpui_kit::Context;
use inupm_domain::{
    Connection, Workspace,
    sync::{Mismatch, Replica, Step, Upload},
};
use inupm_protocol::{Answer, CommandId, GoodbyeReason, Hello, ServerFrame, SessionInfo, Snapshot};

use super::{
    Failure, Phase, Remote, RemoteEvent, Sending, Stop,
    calls::leave_out,
    network::{News, Request},
    random,
};
use crate::store;

/// After a save that did not work.
const SAVE_AGAIN: Duration = Duration::from_secs(5);

impl Remote {
    // The screen

    /// Takes in what the person changed. Runs after every change of the
    /// workspace, also after those that come from here.
    pub(super) fn notice(&mut self, cx: &mut Context<Self>) {
        self.follow_replacement(cx);
        self.rest_drafts(cx);
        // An error is not possible, because nothing comes from the server.
        _ = self.step(cx, |replica, data| Ok(replica.notice(data)));
        self.follow_call(cx);
    }

    /// Import and sample data can bring an older workspace of this server. It
    /// must not be compared, and nobody may go on in it as it is.
    fn follow_replacement(&mut self, cx: &mut Context<Self>) {
        let Some(replica) = &mut self.replica else {
            return;
        };
        self.workspace.update(cx, |data, cx| {
            if replica.has_content()
                && !replica.is_attached(data)
                && data.holds_workspace(replica.workspace())
                && let Some(random) = random()
                && replica.attach(data, random)
            {
                cx.notify();
            }
        });
    }

    /// Does something with the copy and the screen in one go, and then whatever
    /// follows from it.
    pub(super) fn step(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Replica, &mut Workspace) -> Result<Step, Mismatch>,
    ) -> Result<(), Mismatch> {
        self.step_in(None, cx, act)
    }

    /// The same with one of the others, by its place among them.
    pub(super) fn step_in(
        &mut self,
        other: Option<usize>,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Replica, &mut Workspace) -> Result<Step, Mismatch>,
    ) -> Result<(), Mismatch> {
        let connection = self.connection();
        let replica = match other {
            Some(ix) => self.others.get_mut(ix),
            None => self.replica.as_mut(),
        };
        let Some(replica) = replica else {
            return Ok(());
        };
        let known = replica.unsent().len();
        let mut renamed = Vec::new();
        let step = self.workspace.update(cx, |data, cx| {
            let step = act(replica, data);
            // The simulation keeps its own choice.
            let is_ours = data.id() == replica.workspace();
            let is_other = is_ours && data.set_connection(connection);
            let is_changed = is_other || step.as_ref().is_ok_and(|step| step.is_changed);
            if let Ok(step) = &step
                && is_ours
            {
                // Whoever has it open follows before the screen loses it.
                renamed.extend(step.moved.iter().copied());
            }
            if is_changed && renamed.is_empty() {
                cx.notify();
            }
            step
        })?;
        for (from, to) in renamed {
            self.calls.follow_move(from, to);
            cx.emit(RemoteEvent::Moved { from, to });
            // Observers hear of a change before what was emitted after it.
            self.workspace.update(cx, |_, cx| cx.notify());
        }
        if step.is_too_much {
            cx.emit(RemoteEvent::TooMuch);
        }
        Self::tell_missed(step.missed, cx);
        let mut words = replica.unsent().get(known..).unwrap_or_default().to_vec();
        for refused in step.refused {
            if refused.is_worth_telling() {
                let words = std::mem::take(&mut words);
                cx.emit(RemoteEvent::Refused { refused, words });
            }
        }
        self.keep(cx);
        self.tell_news(cx);
        self.move_files(cx);
        self.send_next();
        self.ask_for_more(cx);
        self.follow_shelf(cx);
        self.look_for(cx);
        Ok(())
    }

    /// Hands on what is new to this device, once the disk knows that it was told.
    fn tell_news(&mut self, cx: &mut Context<Self>) {
        if let Some(replica) = &mut self.replica {
            self.workspace.update(cx, |data, cx| {
                if replica.tell(data) {
                    cx.notify();
                }
            });
        }
    }

    /// What the person sees of the network. Before the first try has ended,
    /// nothing is wrong yet.
    pub fn connection(&self) -> Connection {
        match self.phase {
            Phase::Stopped(_) => Connection::Ended,
            _ if !self.pauses.0.is_first() && !matches!(self.phase, Phase::Live(_)) => {
                Connection::Offline
            }
            _ if !self.pauses.1.is_first() => Connection::Failing,
            _ => Connection::Online,
        }
    }

    // The disk

    /// What has to be saved before the workspace is, if anything. The workspace
    /// file may never hold a change that the copy does not know.
    pub fn copy_to_save(&mut self, cx: &mut Context<Self>) -> Option<Replica> {
        self.notice(cx);
        self.unsaved().cloned()
    }

    fn copies(&self) -> impl Iterator<Item = &Replica> {
        self.replica.iter().chain(&self.others)
    }

    /// What waits to be sent comes first.
    fn unsaved(&self) -> Option<&Replica> {
        let mut urgent = self.copies().filter(|it| it.is_save_urgent());
        urgent
            .next()
            .or_else(|| self.copies().find(|it| !it.is_saved()))
    }

    /// A file with this revision of the copy is on the disk.
    pub fn saved(&mut self, copy: &Replica, cx: &mut Context<Self>) {
        let mut all = self.replica.iter_mut().chain(&mut self.others);
        if let Some(replica) = all.find(|it| is_same(it, copy)) {
            replica.saved(copy.revision());
            self.tell_news(cx);
            self.move_files(cx);
            self.send_next();
        }
    }

    /// Saves at once what waits to be sent, and everything else together with
    /// the workspace.
    pub(super) fn keep(&mut self, cx: &mut Context<Self>) {
        let Some(copy) = self.unsaved() else {
            return;
        };
        if !copy.is_save_urgent() {
            store::note_change(cx);
            return;
        }
        if self.saving.is_some() {
            return;
        }
        let copy = copy.clone();
        let saving = store::save_copy(copy.clone(), cx);
        self.saving = Some(cx.spawn(async move |this, cx| {
            let saved = saving.await;
            let has_failed = saved.is_err();
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| match saved {
                Ok(()) => {
                    this.saving = None;
                    this.saved(&copy, cx);
                    this.keep(cx);
                }
                Err(error) => store::report(&error, cx),
            });
            if has_failed {
                cx.background_executor().timer(SAVE_AGAIN).await;
                _ = this.update(cx, |this, cx| {
                    this.saving = None;
                    this.keep(cx);
                });
            }
        }));
    }

    // The connection

    /// Does whatever is next to get a connection.
    pub(super) fn go_on(&mut self, cx: &mut Context<Self>) {
        if self.is_known && self.account.is_some() && self.replica.is_none() {
            // They have to choose first.
            self.phase = Phase::Idle;
            return;
        }
        let Some(network) = &self.network else {
            return;
        };
        let replica = self.replica.as_ref().filter(|_| self.is_known);
        let start = replica.filter(|_| !self.is_stale).and_then(Replica::start);
        let phase = match (replica, start) {
            (None, _) => network.ask(Request::Session).then_some(Phase::Asking),
            (Some(replica), Some(start)) => {
                let number = network.join(replica.id_on_server(), start);
                number.map(Phase::Joining)
            }
            (Some(_), None) => self.settle().or_else(|| self.ask_for_all()),
        };
        match phase {
            Some(phase) => self.phase = phase,
            None => self.pause(cx),
        }
    }

    /// Asks what became of the batch in doubt. A snapshot could hold it without
    /// saying so.
    fn settle(&mut self) -> Option<Phase> {
        let (network, replica) = (self.network.as_ref()?, self.replica.as_mut()?);
        let batch = replica.in_doubt()?.clone();
        let id = batch.id;
        if !matches!(self.sending, Sending::Batch(sent) if sent == id) {
            let files = replica.files_of(id).iter().map(Upload::announced).collect();
            let ask = Request::Commands(replica.id_on_server(), batch, files);
            if !network.ask(ask) {
                return None;
            }
            self.sending = Sending::Batch(id);
            replica.leaves(id);
        }
        Some(Phase::Settling(id))
    }

    fn ask_for_all(&self) -> Option<Phase> {
        let (network, replica) = self.network.as_ref().zip(self.replica.as_ref())?;
        let snapshot = Request::Snapshot(replica.id_on_server());
        network.ask(snapshot).then_some(Phase::Asking)
    }

    /// Goes on with the snapshot, now that nothing is in doubt.
    fn hear_settled(
        &mut self,
        id: CommandId,
        answer: Result<Answer, Failure>,
        cx: &mut Context<Self>,
    ) {
        self.sending = Sending::Nothing;
        let step = match answer {
            Ok(answer) => self.step(cx, |replica, data| Ok(replica.settle_doubt(data, &answer))),
            Err(Failure::Malformed) => {
                self.step(cx, |replica, data| Ok(replica.answer_unreadable(data, id)))
            }
            Err(failure) => return self.fail(failure, cx),
        };
        match step {
            Ok(()) => self.go_on(cx),
            Err(_) => self.pause(cx),
        }
    }

    /// Tries again later.
    pub(super) fn pause(&mut self, cx: &mut Context<Self>) {
        self.hang_up(cx);
        let wait = self.pauses.0.next(dice());
        self.phase = Phase::Pausing {
            _timer: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                // An error means that the application ends.
                _ = this.update(cx, Self::go_on);
            }),
        };
        cx.notify();
        self.notice(cx);
    }

    /// Goes on with a snapshot. Only the first time at once, or a server that
    /// always asks for one would be asked without end.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.is_stale = true;
        if self.pauses.0.is_first() {
            // It counts as a failure until the copy has caught up.
            self.pauses.0.next(0);
            self.hang_up(cx);
            self.go_on(cx);
        } else {
            self.pause(cx);
        }
    }

    pub(super) fn stop(&mut self, stop: Stop, cx: &mut Context<Self>) {
        // One lost workspace is not the end of the session.
        let is_over = |it| it == stop || it != Stop::Unavailable;
        if self.stopped().is_some_and(is_over) {
            return;
        }
        self.hang_up(cx);
        self.phase = Phase::Stopped(stop);
        if stop == Stop::Unavailable {
            self.clear_shelf(cx);
        }
        self.sending = Sending::Nothing;
        self.notice(cx);
        cx.notify();
        cx.emit(RemoteEvent::Stopped(stop));
    }

    pub(super) fn fail(&mut self, failure: Failure, cx: &mut Context<Self>) {
        match failure {
            Failure::SignedOut => self.stop(Stop::SignedOut, cx),
            Failure::Unavailable => self.stop(Stop::Unavailable, cx),
            Failure::Outdated => self.stop(Stop::Outdated, cx),
            Failure::Malformed
            | Failure::Changed
            | Failure::NoRoom
            | Failure::TooMany(_)
            | Failure::Failing
            | Failure::Unreachable => {
                self.pause(cx);
            }
        }
    }

    /// The timers stood still while the computer slept, and the connection is
    /// most likely gone without anyone having said so.
    pub(super) fn wake(&mut self, cx: &mut Context<Self>) {
        if matches!(self.phase, Phase::Live(_) | Phase::Pausing { .. }) {
            self.hang_up(cx);
            self.go_on(cx);
        }
    }

    pub(super) fn hear(&mut self, news: News, cx: &mut Context<Self>) {
        match self.stopped() {
            None => {}
            // Changes in the other workspaces still go out.
            Some(Stop::Unavailable) if matches!(news, News::Answer(..) | News::NotWhole(..)) => {}
            Some(_) => return,
        }
        match news {
            News::Session(Ok(session)) if self.account.is_some() => {
                self.learn_account(session, cx);
            }
            News::Session(Ok(session)) => self.learn_who(&session, cx),
            News::Session(Err(failure)) => self.fail(failure, cx),
            News::Snapshot(whose, mut all) => {
                if let Ok(all) = &mut all {
                    leave_out(&mut all.capabilities);
                }
                let is_open = |it: &Replica| it.id_on_server() == whose;
                match (self.replica.as_ref().is_some_and(is_open), all) {
                    (true, Ok(all)) => self.load(all, cx),
                    (true, Err(failure)) => self.fail(failure, cx),
                    (false, Ok(all)) => self.load_other(whose, all, cx),
                    // They ask again before the next try to send.
                    (false, Err(_)) => {}
                }
            }
            News::Answer(id, answer) => self.hear_answer(id, answer, cx),
            // So it never arrived.
            News::NotWhole(id, _, state) if matches!(self.phase, Phase::Settling(it) if it == id) =>
            {
                self.sending = Sending::Nothing;
                if let Some(replica) = &mut self.replica {
                    replica.stays(id);
                }
                match (state, self.ask_for_all()) {
                    (Err(failure), _) => self.fail(failure, cx),
                    (Ok(_), Some(phase)) => self.phase = phase,
                    (Ok(_), None) => self.pause(cx),
                }
            }
            News::NotWhole(id, file, state) => {
                if matches!(self.sending, Sending::Batch(sent) if sent == id) {
                    self.sending = Sending::Nothing;
                    self.hear_not_whole(id, file, state, cx);
                }
            }
            News::Frame(number, frame) => self.hear_frame(number, frame, cx),
            News::Closed(number, failure) => {
                if self.is_on(number) {
                    self.fail(failure, cx);
                }
            }
        }
    }

    fn is_on(&self, line: u64) -> bool {
        matches!(self.phase, Phase::Joining(number) | Phase::Live(number) if number == line)
    }

    /// For a session from outside, which nothing on the disk belongs to: the copy
    /// there may be of someone else.
    fn learn_who(&mut self, session: &SessionInfo, cx: &mut Context<Self>) {
        self.memberships.clone_from(&session.memberships);
        let is_ours = |replica: &Replica| {
            let mut all = session.memberships.iter();
            all.any(|it| replica.is_of(it.workspace, it.member))
        };
        if !self.replica.as_ref().is_some_and(is_ours) {
            let Some(first) = session.memberships.first() else {
                self.stop(Stop::Unavailable, cx);
                return;
            };
            let is_left = self.has_content();
            if !self.leave(cx) {
                // The next try asks who this is again.
                self.pause(cx);
                return;
            }
            let server = self.address.server();
            let whose = Some((first.workspace, first.member));
            let known = store::read_copy(server, whose, cx);
            let new = || Replica::new(server.clone(), first.workspace, first.member);
            self.replica = Some(known.unwrap_or_else(new));
            self.is_known = true;
            self.sending = Sending::Nothing;
            if self.has_content() {
                cx.emit(RemoteEvent::Ready);
            } else if is_left {
                cx.emit(RemoteEvent::Left);
            }
        }
        self.is_known = true;
        self.go_on(cx);
    }

    /// Lets go of the copy that is here, once all of it is on the disk. False if
    /// that did not work, and then everything stays.
    fn leave(&mut self, cx: &mut Context<Self>) -> bool {
        self.notice(cx);
        let Some(copy) = &self.replica else {
            return true;
        };
        let unsaved = self.replica.as_ref().filter(|it| !it.is_saved());
        if let Some(Err(error)) = unsaved.map(|it| store::save_left_copy(it, cx)) {
            store::report(&error, cx);
            return false;
        }
        let id = copy.workspace();
        self.workspace.update(cx, |data, _| data.unlink(id));
        self.replica = None;
        true
    }

    /// One that is not open can need a new beginning too, before the server
    /// takes anything from it.
    fn load_other(
        &mut self,
        whose: inupm_protocol::WorkspaceId,
        all: Snapshot,
        cx: &mut Context<Self>,
    ) {
        let ix = self.others.iter().position(|it| it.id_on_server() == whose);
        if ix.is_some() {
            // An error leaves it as it is, for the next try.
            _ = self.step_in(ix, cx, |replica, data| replica.load(data, all));
        }
    }

    fn load(&mut self, all: Snapshot, cx: &mut Context<Self>) {
        let had_content = self.has_content();
        let loaded = self.step(cx, |replica, data| replica.load(data, all));
        if loaded.is_err() {
            self.pause(cx);
            return;
        }
        self.is_stale = false;
        // Whatever was lost meanwhile is not told.
        self.prune_shelf(cx);
        if !had_content {
            cx.emit(RemoteEvent::Ready);
        }
        self.go_on(cx);
    }

    fn hear_frame(&mut self, number: u64, frame: ServerFrame, cx: &mut Context<Self>) {
        if !self.is_on(number) {
            return;
        }
        match frame {
            ServerFrame::Hello(mut hello) => {
                leave_out(&mut hello.capabilities);
                self.greet(number, &hello, cx);
            }
            ServerFrame::Delivery(news) => {
                let to = news.to.0;
                let is_less = !news.lost.is_empty()
                    || !news.removed.is_empty()
                    || self
                        .replica
                        .as_ref()
                        .is_some_and(|it| it.loses_files(self.workspace.read(cx), &news));
                match self.step(cx, |replica, data| replica.deliver(data, news)) {
                    Ok(()) => {
                        if is_less {
                            self.prune_shelf(cx);
                        }
                        self.catch_up(to, cx);
                    }
                    Err(Mismatch::Gap) => self.pause(cx),
                    Err(Mismatch::OtherHistory | Mismatch::Senseless) => self.reload(cx),
                }
            }
            ServerFrame::Goodbye { reason } => match reason {
                GoodbyeReason::SignedOut => self.stop(Stop::SignedOut, cx),
                GoodbyeReason::Removed => self.stop(Stop::Unavailable, cx),
                GoodbyeReason::Outdated => self.stop(Stop::Outdated, cx),
                GoodbyeReason::ComeBack | GoodbyeReason::Unknown => self.pause(cx),
            },
            ServerFrame::Page(page) => self.hear_page(page, cx),
            ServerFrame::Typing { lane, member } => self.hear_typing(lane, member, cx),
            ServerFrame::Presence {
                is_whole,
                came,
                left,
            } => self.hear_presence(is_whole, &came, &left, cx),
            ServerFrame::Unknown => {}
        }
    }

    fn greet(&mut self, number: u64, hello: &Hello, cx: &mut Context<Self>) {
        let Some(replica) = &mut self.replica else {
            return;
        };
        if replica.greet(hello).is_err() {
            self.reload(cx);
            return;
        }
        let cursor = replica.cursor();
        self.phase = Phase::Live(number);
        self.behind = Some(hello.seq.0);
        self.catch_up(cursor.0, cx);
        // What the server can do may be something else now.
        self.notice(cx);
    }

    /// Only a copy that misses nothing shows that all is well.
    fn catch_up(&mut self, cursor: u64, cx: &mut Context<Self>) {
        if self.behind.is_some_and(|behind| cursor >= behind) {
            self.behind = None;
            self.pauses.0.reset();
            self.uploads.wake();
            self.wake_shelf(cx);
            self.workspace.update(cx, |data, cx| {
                if data.find_again() {
                    cx.notify();
                }
            });
            self.notice(cx);
        }
    }

    // Sending

    /// Sends the first batch that waits, once it is on the disk, in the open
    /// workspace before all others. The next one has to wait for its answer.
    pub(super) fn send_next(&mut self) {
        let is_live = matches!(self.phase, Phase::Live(_));
        let is_on = is_live || matches!(self.phase, Phase::Stopped(Stop::Unavailable));
        let is_free = is_on && matches!(self.sending, Sending::Nothing);
        let (Some(network), true) = (&self.network, is_free) else {
            return;
        };
        let is_behind = self.behind.is_some();
        let may_go = |it: &&Replica| is_live && !(is_behind && it.wants_news_first());
        let open = self.replica.iter().filter(may_go);
        let others = self.others.iter().filter(|it| self.is_member(it));
        let mut all = open.chain(others);
        let next = all.find_map(|it| {
            let batch = it.next_batch()?.clone();
            let files = it.files_of(batch.id);
            Some((it.id_on_server(), batch, files))
        });
        let Some((workspace, batch, files)) = next else {
            return;
        };
        let id = batch.id;
        let files = files.iter().map(Upload::announced).collect();
        if network.ask(Request::Commands(workspace, batch, files)) {
            self.sending = Sending::Batch(id);
            let mut all = self.replica.iter_mut().chain(&mut self.others);
            if let Some(copy) = all.find(|it| it.id_on_server() == workspace) {
                copy.leaves(id);
            }
        }
    }

    fn hear_answer(
        &mut self,
        id: CommandId,
        answer: Result<Answer, Failure>,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.sending, Sending::Batch(sent) if sent == id) {
            // From before the session belonged to someone else.
            return;
        }
        if matches!(self.phase, Phase::Settling(it) if it == id) {
            let answer = answer.and_then(|it| (it.id == id).then_some(it).ok_or(Failure::Failing));
            self.hear_settled(id, answer, cx);
            return;
        }
        self.sending = Sending::Nothing;
        let is_its = |it: &Replica| it.next_batch().is_some_and(|batch| batch.id == id);
        let other = self.others.iter().position(is_its);
        match answer {
            Ok(answer) if answer.id == id => {
                self.pauses.1.reset();
                let step = self.step_in(other, cx, |replica, data| replica.answer(data, &answer));
                if step.is_err() {
                    // From another history, and the snapshot will have it.
                    _ = self.step_in(other, cx, |replica, data| {
                        Ok(replica.settle_doubt(data, &answer))
                    });
                }
                match (step, other) {
                    (Ok(()), _) => {}
                    (Err(_), None) => self.reload(cx),
                    (Err(_), Some(ix)) => {
                        let whose = self.others.get(ix).map(Replica::id_on_server);
                        if let Some((network, whose)) = self.network.as_ref().zip(whose) {
                            // If too much waits already, the next try asks again.
                            network.ask(Request::Snapshot(whose));
                        }
                        self.send_later(cx);
                    }
                }
            }
            Err(Failure::Malformed) => {
                self.pauses.1.reset();
                // It cannot fail, because it only takes something out.
                _ = self.step_in(other, cx, |replica, data| {
                    Ok(replica.answer_unreadable(data, id))
                });
            }
            Err(Failure::Unavailable) if other.is_some() => {
                // Until the next session says something else.
                let gone = other.and_then(|ix| self.others.get(ix));
                let gone = gone.map(Replica::id_on_server);
                self.memberships.retain(|it| Some(it.workspace) != gone);
                self.send_next();
            }
            Err(failure @ (Failure::SignedOut | Failure::Unavailable | Failure::Outdated)) => {
                self.fail(failure, cx);
            }
            Ok(_)
            | Err(
                Failure::Changed
                | Failure::NoRoom
                | Failure::TooMany(_)
                | Failure::Failing
                | Failure::Unreachable,
            ) => {
                self.send_later(cx);
            }
        }
    }

    pub(super) fn send_later(&mut self, cx: &mut Context<Self>) {
        let wait = self.pauses.1.next(dice());
        self.sending = Sending::Pausing {
            _timer: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                // An error means that the application ends.
                _ = this.update(cx, |this, _| {
                    this.sending = Sending::Nothing;
                    this.send_next();
                });
            }),
        };
        self.notice(cx);
    }
}

/// Without the system any number will do: it only spreads out the tries.
pub(super) fn dice() -> u32 {
    getrandom::u32().unwrap_or_default()
}

pub(super) fn is_same(one: &Replica, other: &Replica) -> bool {
    (one.server(), one.workspace(), one.me()) == (other.server(), other.workspace(), other.me())
}
