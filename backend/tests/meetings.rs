//! Planned meetings: who plans and changes one, who hears of it, and when one can
//! go there. Sections 81 to 83 of `docs/ARCHITECTURE.md`.
#![cfg(debug_assertions)]

mod common;

use common::{calls::*, own::*, work::TAKEN, *};
use inupm_protocol::{
    CallAnswer, CallState, ChannelField, ChatLine, Command, ConversationId, Meeting, MeetingPlan,
    MeetingRoom, MemberId, MessageContent, MessageId, NewMeeting, Outcome, Posting, Record,
    RecordKey, RefusalReason::Full, RoomId, Timestamp, limits,
};
use inupm_server::MIGRATOR;
use sqlx::PgPool;

const MINUTE: i64 = 60 * SECOND;
const STORED: &str = "SELECT count(*) FROM meetings";
const LAST: &str = "SELECT max(seq) FROM workspace_counters";

type Spoil = fn(&mut MeetingPlan);

fn a_plan(at: i64, people: &[MemberId]) -> MeetingPlan {
    MeetingPlan {
        title: "Rapat stok".to_owned(),
        at: ahead(at),
        minutes: 30,
        people: people.to_vec(),
        note: String::new(),
        room: None,
    }
}

fn plans(conversation: ConversationId, plan: &MeetingPlan) -> (MessageId, Command) {
    let id = message_id();
    let plan = plan.clone();
    let new = NewMeeting {
        id,
        conversation,
        plan,
    };
    (id, Command::PlanMeeting(new))
}

fn changes(meeting: MessageId, plan: &MeetingPlan) -> Command {
    let plan = plan.clone();
    Command::ChangeMeeting { meeting, plan }
}

fn cancels(meeting: MessageId) -> Command {
    Command::CancelMeeting { meeting }
}

fn restores(meeting: MessageId) -> Command {
    Command::RestoreMeeting { meeting }
}

fn with(plan: &MeetingPlan, change: impl FnOnce(&mut MeetingPlan)) -> MeetingPlan {
    let mut plan = plan.clone();
    change(&mut plan);
    plan
}

impl Person {
    async fn plans(&self, conversation: ConversationId, plan: &MeetingPlan) -> MessageId {
        let (id, command) = plans(conversation, plan);
        self.act(command).await;
        id
    }

    async fn is_refused(&self, command: Command) {
        self.refused(command, UNAVAILABLE).await;
    }
}

impl Copy {
    fn meeting(&self, id: MessageId) -> Option<&Meeting> {
        match self.records.get(&RecordKey::Meeting { id })? {
            Record::Meeting(it) => Some(it),
            _ => None,
        }
    }

    /// What its line says, which is the same as the record.
    fn told(&self, id: MessageId) -> Option<&Meeting> {
        let MessageContent::Line {
            line: ChatLine::Meeting { meeting },
        } = &self.message(id)?.content
        else {
            return None;
        };
        let record = self.meeting(id);
        assert_eq!(record.is_none(), meeting.is_cancelled);
        assert!(record.is_none_or(|it| it == meeting));
        Some(meeting)
    }
}

/// Lets time pass for one meeting, until it begins after so many seconds.
async fn begins_in(world: &World, meeting: MessageId, seconds: i64) {
    let update = "
        UPDATE meetings SET starts_at = date_trunc('milliseconds', now()) + $2 * interval '1 s',
            ends_at = date_trunc('milliseconds', now()) + $2 * interval '1 s'
                + (ends_at - starts_at)
        WHERE id = $1
    ";
    let query = sqlx::query(update).bind(i64::from(meeting)).bind(seconds);
    query.execute(&world.pool).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_meeting_is_planned_changed_and_cancelled(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;

    // Whoever is not here, is named twice, or plans it, is sorted out.
    let nobody = MemberId::new(4_000).unwrap();
    let people = [budi.id, rani.id, nobody, budi.id, world.sari.id, dewi.id];
    let plan = with(&a_plan(DAY, &people), |it| {
        it.title = "  Rapat \n stok ".to_owned();
        it.note = " Bawa daftar\nyang baru ".to_owned();
    });
    let (id, command) = plans(umum, &plan);
    let sent = batch(vec![command]);
    let answer = rani.send(&sent).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    // The answer was lost.
    assert_eq!(rani.send(&sent).await, answer);
    assert_eq!(world.number(STORED).await, 1);

    copy.follow_to(&mut live, answer.seq).await;
    let meeting = copy.told(id).unwrap().clone();
    let expected = Meeting {
        id,
        conversation: umum,
        by: rani.id,
        plan: MeetingPlan {
            title: "Rapat stok".to_owned(),
            note: "Bawa daftar\nyang baru".to_owned(),
            people: vec![rani.id, budi.id, dewi.id],
            ..plan.clone()
        },
        is_cancelled: false,
    };
    assert_eq!(meeting, expected);
    assert_eq!(copy.message(id).unwrap().author, rani.id);
    let events = "SELECT count(*) FROM events WHERE kind IN ('message', 'meeting')
        AND seq = (SELECT max(seq) FROM events)";
    assert_eq!(world.number(events).await, 2);

    // The same again changes nothing, and nobody hears of it.
    let last = world.number(LAST).await;
    rani.act(changes(id, &plan)).await;
    rani.act(restores(id)).await;
    assert_eq!(world.number(LAST).await, last);

    // Somebody else goes with the next change after they left.
    let later = with(&expected.plan, |it| {
        it.at = ahead(2 * DAY);
        it.minutes = 1_440;
        it.note = String::new();
    });
    budi.act(removes(umum, budi.id)).await;
    let seq = rani.act(changes(id, &later)).await;
    copy.follow_to(&mut live, seq).await;
    let told = copy.told(id).unwrap();
    assert_eq!(told.plan.people, [rani.id, dewi.id]);
    assert_eq!((told.plan.at, told.plan.minutes), (later.at, 1_440));
    assert_eq!(world.number(events).await, 2);
    copy.must_match(dewi).await;

    let seq = rani.act(cancels(id)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.meeting(id).is_none());
    assert!(copy.told(id).unwrap().is_cancelled);
    assert_eq!(world.number(events).await, 2);
    let last = world.number(LAST).await;
    rani.act(cancels(id)).await;
    assert_eq!(world.number(LAST).await, last);
    rani.is_refused(changes(id, &later)).await;
    copy.must_match(dewi).await;

    let seq = rani.act(restores(id)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(!copy.told(id).unwrap().is_cancelled);
    copy.must_match(dewi).await;

    // It is a line: nothing hangs on it.
    for refuses in [
        reacts(id, "👍", true),
        Command::PinMessage { message: id },
        Command::DeleteMessage { message: id },
        Command::SendMessage(passes_on(umum, id)),
        Command::SendMessage(replies(message_id(), umum, id)),
    ] {
        rani.is_refused(refuses).await;
    }

    // Planned and given up without a connection.
    let (gone, command) = plans(umum, &a_plan(DAY, &[]));
    let answer = rani.send(&batch(vec![command, cancels(gone)])).await;
    copy.follow_to(&mut live, answer.seq).await;
    assert!(copy.told(gone).unwrap().is_cancelled);
    copy.must_match(dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn what_makes_no_sense_is_refused(pool: PgPool) {
    let world = World::new(pool).await;
    let rani = &world.rani;
    let umum = rani.channel("umum").await;
    let good = with(&a_plan(DAY, &[]), |it| {
        it.title = "é".repeat(limits::MEETING_TITLE);
        it.note = "é".repeat(limits::MEETING_NOTE);
    });
    let id = rani.plans(umum, &good).await;
    let wrong: [Spoil; 10] = [
        |it| it.title = " \n ".to_owned(),
        |it| it.title.push('a'),
        |it| it.title = "a\0".to_owned(),
        |it| it.note.push('a'),
        |it| it.note = "a\0".to_owned(),
        |it| it.minutes = 0,
        |it| it.minutes = 1_441,
        |it| it.minutes = u32::MAX,
        |it| it.at = ahead(731 * DAY),
        // It is over.
        |it| it.at = ahead(-31 * MINUTE),
    ];
    for spoil in wrong {
        let plan = with(&good, spoil);
        for command in [plans(umum, &plan).1, changes(id, &plan)] {
            assert_eq!(rani.try_to(command).await, refused(INVALID), "{plan:?}");
        }
    }
    for at in [i64::MIN, i64::MAX] {
        let plan = with(&good, |it| it.at = Timestamp::from_unix_millis(at));
        assert_eq!(rani.try_to(changes(id, &plan)).await, refused(INVALID));
    }
    assert_eq!(world.number(STORED).await, 1);

    // One that waited for a connection and began meanwhile.
    let began = rani.plans(umum, &a_plan(-29 * MINUTE, &[])).await;
    let longer = with(&a_plan(-29 * MINUTE, &[]), |it| it.minutes = 60);
    rani.act(changes(began, &longer)).await;
    rani.act(cancels(began)).await;
    rani.act(restores(began)).await;

    // Over is over, but what is so already is no change.
    let cancelled = rani.plans(umum, &good).await;
    rani.act(cancels(cancelled)).await;
    for meeting in [began, cancelled] {
        begins_in(&world, meeting, -2 * 60 * 60).await;
        rani.is_refused(changes(meeting, &good)).await;
    }
    rani.is_refused(cancels(began)).await;
    rani.act(restores(began)).await;
    rani.is_refused(restores(cancelled)).await;
    rani.act(cancels(cancelled)).await;

    // An ID that something has already.
    let said = rani.say(umum, "Halo").await;
    for taken in [said, id] {
        let new = NewMeeting {
            id: taken,
            conversation: umum,
            plan: good.clone(),
        };
        rani.is_refused(Command::PlanMeeting(new)).await;
    }
    for command in [changes(said, &good), cancels(said), restores(message_id())] {
        rani.is_refused(command).await;
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_conversation_has_room_for_so_many(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let plan = a_plan(DAY, &[]);
    let mut all = Vec::new();
    let mut commands = Vec::new();
    for _ in 0..limits::MEETINGS {
        let (id, command) = plans(umum, &plan);
        all.push(id);
        commands.push(command);
    }
    // A batch may only take so long.
    for commands in commands.chunks(20) {
        let answer = rani.send(&batch(commands.to_vec())).await;
        assert_eq!(answer.outcome, Outcome::Accepted);
    }
    assert_eq!(dewi.try_to(plans(umum, &plan).1).await, refused(Full));
    // Changing one needs no room, and another conversation has its own.
    rani.act(changes(all[0], &a_plan(2 * DAY, &[]))).await;
    let keuangan = rani.channel("keuangan").await;
    rani.plans(keuangan, &plan).await;
    // One that is cancelled or over makes room, and it can be taken.
    rani.act(cancels(all[0])).await;
    let one = dewi.plans(umum, &plan).await;
    assert_eq!(rani.try_to(restores(all[0])).await, refused(Full));
    begins_in(&world, one, -60 * 60).await;
    rani.act(restores(all[0])).await;
    assert_eq!(dewi.try_to(plans(umum, &plan).1).await, refused(Full));

    // However many are over, only the latest of them are loaded.
    for meeting in &all {
        begins_in(&world, *meeting, -2 * 60 * 60).await;
    }
    begins_in(&world, all[0], -3 * 60 * 60).await;
    let (ahead, commands): (Vec<_>, Vec<_>) = all.iter().map(|_| plans(umum, &plan)).unzip();
    for commands in commands.chunks(20) {
        let answer = rani.send(&batch(commands.to_vec())).await;
        assert_eq!(answer.outcome, Outcome::Accepted);
    }
    let copy = dewi.copy().await;
    assert!(ahead.iter().all(|it| copy.meeting(*it).is_some()));
    assert!(copy.meeting(one).is_some());
    assert!(copy.meeting(all[0]).is_none());
    let is_here = |it: &&Record| matches!(it, Record::Meeting(it) if it.conversation == umum);
    let loaded = copy.records.values().filter(is_here).count();
    assert_eq!(loaded, 2 * limits::MEETINGS);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn only_whoever_planned_it_changes_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let umum = rani.channel("umum").await;
    let keuangan = rani.channel("keuangan").await;
    let plan = a_plan(DAY, &[rani.id, dewi.id, budi.id]);
    let open = dewi.plans(umum, &plan).await;
    let hidden = dewi.plans(keuangan, &plan).await;
    // Neither the owner of the company, nor anyone else, nor a stranger.
    for (person, meetings) in [
        (rani, vec![open, hidden]),
        (budi, vec![open, hidden]),
        (sari, vec![open, hidden]),
    ] {
        for meeting in meetings {
            for command in [changes(meeting, &plan), cancels(meeting), restores(meeting)] {
                person.is_refused(command).await;
            }
        }
    }
    for person in [budi, sari] {
        person.is_refused(plans(keuangan, &plan).1).await;
        assert!(person.copy().await.meeting(hidden).is_none());
    }
    assert!(sari.copy().await.meeting(open).is_none());
    sari.is_refused(plans(umum, &plan).1).await;

    // Whoever sees a place without being in it sees its meetings, and no more.
    budi.act(removes(umum, budi.id)).await;
    assert!(budi.copy().await.meeting(open).is_some());
    budi.is_refused(plans(umum, &plan).1).await;

    // A guest who is in it can do all of it.
    world
        .sql(
            "UPDATE members SET access = 'guest' WHERE workspace_id = $1 AND id = $2",
            budi.id,
        )
        .await;
    assert!(budi.copy().await.meeting(open).is_none());
    rani.act(adds(umum, budi.id)).await;
    let guests = budi.plans(umum, &plan).await;
    budi.act(changes(guests, &a_plan(2 * DAY, &[]))).await;
    budi.is_refused(cancels(open)).await;
    budi.act(cancels(guests)).await;
    budi.act(restores(guests)).await;

    // Where only managers post, nobody else plans, but one's own stays one's own.
    let posting = ChannelField::Posting {
        value: Posting::Managers,
    };
    rani.act(sets_channel(umum, posting)).await;
    budi.is_refused(plans(umum, &plan).1).await;
    budi.act(changes(guests, &a_plan(3 * DAY, &[]))).await;
    // Whoever left cannot write there any more. Rani leads the channel, and looks
    // after it from then on.
    rani.is_refused(cancels(guests)).await;
    budi.act(removes(umum, budi.id)).await;
    budi.is_refused(cancels(guests)).await;
    rani.act(cancels(guests)).await;

    // Nothing moves in an archived channel.
    let mine = rani.plans(umum, &plan).await;
    let archives = |is_archived| sets_channel(umum, ChannelField::Archived { is_archived });
    rani.act(archives(true)).await;
    for command in [
        plans(umum, &plan).1,
        changes(mine, &a_plan(2 * DAY, &[])),
        cancels(mine),
        restores(mine),
    ] {
        rani.is_refused(command).await;
    }
    assert!(rani.copy().await.meeting(mine).is_some());
    rani.act(archives(false)).await;
    rani.act(cancels(mine)).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_meeting_of_someone_who_left_the_company(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let plan = a_plan(DAY, &[dewi.id, budi.id]);
    let umum = budi.channel("umum").await;
    let gudang = budi.make_channel("gudang", false, &[dewi.id]).await;
    let secret = budi.make_channel("rahasia", true, &[dewi.id]).await;
    let chat = budi.start(&[rani.id]).await;
    let between = budi.start(&[dewi.id]).await;
    let mut meetings = Vec::new();
    for place in [umum, gudang, secret, chat, between] {
        meetings.push(budi.plans(place, &plan).await);
    }
    let [in_umum, in_gudang, in_secret, in_chat, in_between] = meetings[..] else {
        unreachable!()
    };
    rani.is_refused(cancels(in_umum)).await;
    rani.act(Command::DeactivateMember { member: budi.id })
        .await;

    // Dewi leads what Budi made now, and nothing else.
    let to = with(&plan, |it| it.minutes = 45);
    for meeting in [in_gudang, in_secret] {
        dewi.act(changes(meeting, &to)).await;
        // It stays the meeting of Budi, who cannot be asked by name any more.
        let copy = dewi.copy().await;
        let people = &copy.meeting(meeting).unwrap().plan.people;
        assert_eq!(*people, [budi.id, dewi.id]);
    }
    for meeting in [in_umum, in_chat, in_between] {
        dewi.is_refused(cancels(meeting)).await;
    }
    // Rani manages the members, but only where she sees something.
    for meeting in [in_umum, in_gudang, in_chat] {
        rani.act(cancels(meeting)).await;
        rani.act(restores(meeting)).await;
    }
    for meeting in [in_secret, in_between] {
        rani.is_refused(cancels(meeting)).await;
    }
    rani.is_refused(plans(chat, &plan).1).await;
    rani.act(sets_channel(
        umum,
        ChannelField::Archived { is_archived: true },
    ))
    .await;
    rani.is_refused(cancels(in_umum)).await;
    rani.copy().await.must_match(rani).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_meeting_of_someone_who_left_the_channel(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let gudang = dewi.make_channel("gudang", true, &[budi.id]).await;
    let meeting = budi.plans(gudang, &a_plan(DAY, &[dewi.id])).await;
    // Leading the channel is not enough while he is there.
    dewi.is_refused(cancels(meeting)).await;
    dewi.act(Command::RemoveFromChannel {
        conversation: gudang,
        member: budi.id,
    })
    .await;
    budi.is_refused(cancels(meeting)).await;
    rani.is_refused(cancels(meeting)).await;
    dewi.act(cancels(meeting)).await;
    dewi.copy().await.must_match(dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn meetings_come_and_go_with_their_place(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, budi) = (&world.rani, &world.budi);
    let keuangan = rani.channel("keuangan").await;
    let [soon, old, just, gone] = [
        rani.plans(keuangan, &a_plan(DAY, &[])).await,
        rani.plans(keuangan, &a_plan(DAY, &[])).await,
        rani.plans(keuangan, &a_plan(DAY, &[])).await,
        rani.plans(keuangan, &a_plan(DAY, &[])).await,
    ];
    rani.act(cancels(gone)).await;
    let day = 24 * 60 * 60;
    begins_in(&world, old, -61 * day).await;
    begins_in(&world, just, -59 * day).await;

    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;
    let there = |copy: &Copy| [soon, old, just, gone].map(|it| copy.meeting(it).is_some());
    assert_eq!(there(&copy), [false; 4]);
    let seq = rani.act(adds(keuangan, budi.id)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(there(&copy), [true, false, true, false]);
    assert_eq!(there(&rani.copy().await), [true, false, true, false]);
    assert!(copy.message(old).is_some(), "its line tells of it");
    copy.must_match(budi).await;

    // Changed after they lost sight of it: they hear nothing.
    let seq = rani.act(removes(keuangan, budi.id)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(there(&copy), [false; 4]);
    let seq = rani.act(changes(soon, &a_plan(2 * DAY, &[]))).await;
    copy.follow_to(&mut live, seq).await;
    let seq = rani.act(cancels(soon)).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(budi).await;

    // Everything at once after a while without a connection.
    drop(live);
    rani.act(restores(soon)).await;
    rani.act(adds(keuangan, budi.id)).await;
    let seq = rani.act(changes(soon, &a_plan(3 * DAY, &[budi.id]))).await;
    let mut live = budi.follow(&copy).await;
    copy.follow_to(&mut live, seq).await;
    let people = &copy.told(soon).unwrap().plan.people;
    assert_eq!(*people, [rani.id, budi.id]);
    copy.must_match(budi).await;

    // A plan for a chat that was there under another ID.
    let chat = rani.start(&[budi.id]).await;
    let again = conversation_id();
    let (id, command) = plans(again, &a_plan(DAY, &[budi.id]));
    let members = vec![budi.id];
    let start = Command::StartChat { id: again, members };
    let answer = rani.send(&batch(vec![start, command])).await;
    copy.follow_to(&mut live, answer.seq).await;
    assert_eq!(copy.told(id).unwrap().conversation, chat);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_meeting_has_a_call_of_its_own(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi, budi, sari) = (&world.rani, &world.dewi, &world.budi, &world.sari);
    let keuangan = rani.channel("keuangan").await;
    let plan = a_plan(5 * MINUTE, &[]);
    let first = rani.plans(keuangan, &plan).await;
    let second = rani.plans(keuangan, &plan).await;
    let mut copy = dewi.full_copy().await;
    let mut live = dewi.follow(&copy).await;

    // That of the conversation is another one, and each meeting has its own.
    let own = rani.call(keuangan).await;
    assert_eq!(own.call.meeting, None);
    // Dewi was not asked and can come all the same.
    let pass = dewi.meet(keuangan, first).await;
    let call = pass.call.id;
    assert_ne!(call, own.call.id);
    assert_eq!(pass.call.meeting, Some(first));
    assert_eq!(pass.call.state, CallState::Running);
    let other = rani.meet(keuangan, second).await;
    assert_eq!(other.call.meeting, Some(second));
    assert_eq!(other.call.people, [rani.id]);
    // Going there ended the call that she was alone in.
    let seq = rani.say_seq(keuangan).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.message(own.call.id).is_none());
    let own = rani.call(keuangan).await;
    assert_eq!(own.call.meeting, None, "never that of a meeting");

    // The same call by either way.
    assert_eq!(rani.meet(keuangan, first).await.call.id, call);
    assert_eq!(rani.join(call).await.call.id, call);
    for stranger in [budi, sari] {
        assert_eq!(stranger.try_meet(keuangan, first).await, Err(404));
        assert_eq!(stranger.try_join(call).await, Err(404));
    }

    // Cancelling it ends nothing. There is no way in by its name any more.
    rani.act(cancels(first)).await;
    assert_eq!(rani.try_meet(keuangan, first).await, Err(404));
    let seat = rani.join(call).await.seat;
    assert_eq!(rani.leave(call, seat).await, 200);
    assert_eq!(dewi.leave(call, pass.seat).await, 200);
    let seq = rani.say_seq(keuangan).await;
    copy.follow_to(&mut live, seq).await;
    copy.calls_agree();
    let line = copy.told_call(call).unwrap();
    assert_eq!((line.meeting, line.state), (Some(first), CallState::Talked));
    copy.must_match(dewi).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_meeting_of_two_waits_and_never_rings(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let chat = rani.start(&[dewi.id]).await;
    let meeting = rani.plans(chat, &a_plan(0, &[dewi.id])).await;

    // Nobody came: nothing is left of it, unlike of a call that rang.
    let alone = dewi.meet(chat, meeting).await;
    assert_eq!(alone.call.state, CallState::Running);
    let rings = "SELECT count(*) FROM jobs WHERE kind = 'ring'";
    assert_eq!(world.number(rings).await, 0);
    assert_eq!(rani.decline(alone.call.id).await, 200);
    assert_eq!(dewi.leave(alone.call.id, alone.seat).await, 200);
    assert!(rani.full_copy().await.message(alone.call.id).is_none());

    let first = dewi.meet(chat, meeting).await;
    let call = first.call.id;
    let second = rani.meet(chat, meeting).await;
    assert_eq!(second.call.people, [dewi.id, rani.id]);
    assert_eq!(dewi.leave(call, first.seat).await, 200);
    let copy = rani.full_copy().await;
    copy.calls_agree();
    assert_eq!(copy.live_call(call).unwrap().people, [rani.id]);

    // An ordinary call beside it still rings.
    let ringing = dewi.call(chat).await;
    assert_eq!(ringing.call.state, CallState::Ringing);
    assert_ne!(ringing.call.id, call);
    // Answering it is leaving the meeting, which ends without anyone.
    let answered = rani.call(chat).await;
    assert_eq!(answered.call.id, ringing.call.id);
    assert_eq!(answered.call.state, CallState::Running);
    let copy = rani.full_copy().await;
    copy.calls_agree();
    assert_eq!(copy.told_call(call).unwrap().state, CallState::Talked);
    // The other one has no pair without its second person.
    assert_eq!(dewi.leave(ringing.call.id, ringing.seat).await, 200);
    let copy = rani.full_copy().await;
    assert!(copy.live_call(ringing.call.id).is_none());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn one_goes_there_when_it_is_time(pool: PgPool) {
    let _turn = turn().await;
    let world = world(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let umum = rani.channel("umum").await;
    let keuangan = rani.channel("keuangan").await;
    let meeting = rani.plans(umum, &a_plan(DAY, &[])).await;
    // It takes 30 minutes. Some seconds for this test on each side.
    let half_an_hour = 30 * 60;
    for (seconds, is_open) in [
        (11 * 60 + 10, false),
        (11 * 60 - 1, true),
        (-half_an_hour - 40, true),
        (-half_an_hour - 61, false),
    ] {
        begins_in(&world, meeting, seconds).await;
        let answer = rani.try_meet(umum, meeting).await;
        if let Ok(CallAnswer::In(pass)) = &answer {
            assert_eq!(rani.leave(pass.call.id, pass.seat).await, 200);
        }
        assert_eq!(answer.is_ok(), is_open, "{seconds}: {answer:?}");
        assert!(is_open || answer == Err(404));
    }

    // As long as people talk, others come, also long after its end.
    begins_in(&world, meeting, 0).await;
    let pass = rani.meet(umum, meeting).await;
    begins_in(&world, meeting, -3 * 60 * 60).await;
    assert_eq!(dewi.meet(umum, meeting).await.call.id, pass.call.id);

    // Only in its place, and only a meeting.
    begins_in(&world, meeting, 0).await;
    assert_eq!(dewi.try_meet(keuangan, meeting).await, Err(404));
    let said = rani.say(umum, "Halo").await;
    for nothing in [said, message_id(), pass.call.id] {
        assert_eq!(dewi.try_meet(umum, nothing).await, Err(404));
    }
    let cancelled = rani.plans(umum, &a_plan(0, &[])).await;
    rani.act(cancels(cancelled)).await;
    assert_eq!(rani.try_meet(umum, cancelled).await, Err(404));
    rani.act(restores(cancelled)).await;
    dewi.meet(umum, cancelled).await;

    // An archived place ends every call in it, and none begins.
    let archived = ChannelField::Archived { is_archived: true };
    rani.act(sets_channel(umum, archived)).await;
    let live = "SELECT count(*) FROM calls WHERE ended_at IS NULL";
    assert_eq!(world.number(live).await, 0);
    assert_eq!(rani.try_meet(umum, meeting).await, Err(404));
}

fn creates_room(name: &str) -> (RoomId, Command) {
    let (id, name) = (content().into(), name.to_owned());
    (id, Command::CreateRoom { id, name })
}

fn renames_room(room: RoomId, name: &str) -> Command {
    let name = name.to_owned();
    Command::RenameRoom { room, name }
}

fn in_room(room: RoomId, at: i64) -> MeetingPlan {
    with(&a_plan(at, &[]), |it| it.room = Some(room))
}

impl Person {
    async fn adds_room(&self, name: &str) -> RoomId {
        let (id, command) = creates_room(name);
        self.act(command).await;
        id
    }
}

impl Copy {
    fn room(&self, id: RoomId) -> Option<&MeetingRoom> {
        match self.records.get(&RecordKey::MeetingRoom { id })? {
            Record::MeetingRoom(it) => Some(it),
            _ => None,
        }
    }

    /// The meetings in a room that is there.
    fn taken(&self, id: RoomId) -> Vec<MessageId> {
        let room = self.room(id).expect("it is there");
        room.taken.iter().map(|it| it.meeting).collect()
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn admins_set_up_rooms(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi) = (&world.rani, &world.dewi);
    let mut copy = dewi.copy().await;
    let mut live = dewi.follow(&copy).await;
    let room = rani.adds_room("  Ruang   Lantai 2 ").await;
    let seq = rani.act(renames_room(room, "Studio")).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.room(room).unwrap().name, "Studio");

    for command in [
        creates_room("Dapur").1,
        renames_room(room, "Dapur"),
        Command::DeleteRoom { room },
        Command::RestoreRoom { room },
    ] {
        dewi.is_refused(command.clone()).await;
        if !matches!(command, Command::CreateRoom { .. }) {
            world.sari.is_refused(command).await;
        }
    }
    let long = "a".repeat(limits::MEETING_ROOM_NAME + 1);
    for name in ["", " ", &long] {
        rani.refused(creates_room(name).1, INVALID).await;
    }
    rani.refused(creates_room("STUDIO").1, TAKEN).await;
    let again = Command::CreateRoom {
        id: room,
        name: "Aula".to_owned(),
    };
    rani.is_refused(again).await;

    let last = world.number(LAST).await;
    rani.act(renames_room(room, "Studio")).await;
    rani.act(Command::RestoreRoom { room }).await;
    assert_eq!(world.number(LAST).await, last);

    let seq = rani.act(Command::DeleteRoom { room }).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.room(room).is_none());
    copy.must_match(dewi).await;
    rani.is_refused(renames_room(room, "Aula")).await;
    let other = rani.adds_room("studio").await;
    rani.refused(Command::RestoreRoom { room }, TAKEN).await;
    rani.act(Command::DeleteRoom { room: other }).await;
    let seq = rani.act(Command::RestoreRoom { room }).await;
    copy.follow_to(&mut live, seq).await;
    copy.must_match(dewi).await;

    let many = (1..limits::MEETING_ROOMS).map(|n| creates_room(&format!("Ruang {n}")).1);
    let answer = rani.send(&batch(many.collect())).await;
    assert_eq!(answer.outcome, Outcome::Accepted);
    rani.refused(creates_room("Satu lagi").1, Full).await;
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_room_has_one_meeting_at_a_time(pool: PgPool) {
    let world = World::new(pool).await;
    let (rani, dewi, budi) = (&world.rani, &world.dewi, &world.budi);
    let umum = rani.channel("umum").await;
    let hidden = rani.make_channel("rahasia", true, &[]).await;
    let room = rani.adds_room("Aula").await;
    let mut copy = budi.copy().await;
    let mut live = budi.follow(&copy).await;

    // Everyone hears that it is taken, and nothing else of the meeting.
    let first = rani.plans(hidden, &in_room(room, DAY)).await;
    let (_, overlaps) = plans(umum, &in_room(room, DAY + 29 * MINUTE));
    dewi.refused(overlaps, TAKEN).await;
    let next = dewi.plans(umum, &in_room(room, DAY + 31 * MINUTE)).await;
    let into_it = in_room(room, DAY + 20 * MINUTE);
    dewi.refused(changes(next, &into_it), TAKEN).await;
    let seq = dewi
        .act(changes(next, &in_room(room, DAY + 40 * MINUTE)))
        .await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.taken(room), [first, next]);
    assert!(copy.meeting(first).is_none() && copy.message(first).is_none());
    assert_eq!(copy.told(next).unwrap().plan.room, Some(room));
    copy.must_match(budi).await;

    // Somebody takes it while the first one is off.
    rani.act(cancels(first)).await;
    let other = dewi.plans(umum, &in_room(room, DAY)).await;
    let seq = rani.act(restores(first)).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.taken(room), [other, next]);
    copy.must_match(budi).await;
    assert_eq!(rani.copy().await.told(first).unwrap().plan.room, None);

    // One that is no more is left out, and returns with its meetings.
    rani.act(Command::DeleteRoom { room }).await;
    let without = dewi.plans(umum, &in_room(room, DAY)).await;
    let changed = with(&a_plan(2 * DAY, &[]), |it| it.room = Some(room));
    let seq = dewi.act(changes(other, &changed)).await;
    copy.follow_to(&mut live, seq).await;
    assert!(copy.room(room).is_none());
    for id in [without, other] {
        assert_eq!(copy.told(id).unwrap().plan.room, None);
    }
    copy.must_match(budi).await;
    let seq = rani.act(Command::RestoreRoom { room }).await;
    copy.follow_to(&mut live, seq).await;
    assert_eq!(copy.taken(room), [next]);
    copy.must_match(budi).await;

    // A room of another company is none here.
    let theirs = world.sari.adds_room("Aula").await;
    let meeting = rani.plans(umum, &in_room(theirs, 3 * DAY)).await;
    let copy = rani.copy().await;
    assert_eq!(copy.told(meeting).unwrap().plan.room, None);
}
