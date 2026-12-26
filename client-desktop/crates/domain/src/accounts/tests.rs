use super::*;
use crate::{InviteDraft, StaffChange, mock::Example};

const INVITED: &str = "sekar@studiokemasan.example";
const DESIGN: crate::ConversationId = crate::ConversationId(3);

fn prove(data: &Workspace, email: &str) -> Verified {
    let mut code = data
        .request_code(email, None, Instant::now())
        .expect("a code");
    data.check_code(&mut code, "123456").expect("a proof")
}

fn sekar() -> Profile {
    let look = mock::workspace().members[2].look;
    Profile {
        name: " Sekar  ".into(),
        look,
        photo: None,
    }
}

fn draft(name: &str) -> WorkspaceDraft {
    WorkspaceDraft {
        name: name.into(),
        emails: String::new(),
        channel: "umum".into(),
        project: "Satu".into(),
    }
}

/// Accepts the newest invitation of an address.
fn join(data: &mut Workspace, email: &str, name: &str) -> WorkspaceId {
    let who = prove(data, email);
    let id = data.found_by(&who).invitations[0].id;
    let profile = Profile {
        name: name.into(),
        ..sekar()
    };
    data.accept_invitation(&who, id, Some(&profile), "umum")
        .expect("a workspace")
}

fn names(data: &Workspace) -> Vec<String> {
    let all = data.workspaces().into_iter();
    all.map(|it| it.name.to_string()).collect()
}

#[test]
fn a_code_goes_only_to_an_address_and_not_twice_at_once() {
    let data = mock::workspace();
    let start = Instant::now();
    let refused = data.request_code("bima", None, start);
    assert_eq!(refused.err(), Some(SignInProblem::NotAnAddress));

    let mut code = data
        .request_code(" Bima@Contoh.example ", None, start)
        .expect("a code");
    assert_eq!(&**code.email(), "bima@contoh.example");
    assert_eq!(code.wait(start), 30);
    assert!(data.check_code(&mut code, "000000").is_err());

    // Going back and forth does not make the mistake go away.
    let soon = start + Duration::from_millis(29_500);
    let again = data.request_code("bima@contoh.example", Some(&code), soon);
    let again = again.expect("the same code");
    assert_eq!((again.wait(soon), again.mistakes), (1, 1));

    let late = start + Duration::from_secs(30);
    assert_eq!(code.wait(late), 0);
    let new = data.request_code("bima@contoh.example", Some(&code), late);
    let new = new.expect("a new code");
    assert_eq!((new.wait(late), new.mistakes), (30, 0));

    // Another address waits for nothing.
    let other = data.request_code("ani@contoh.example", Some(&new), late);
    assert_eq!(&**other.expect("a code").email(), "ani@contoh.example");
}

#[test]
fn five_wrong_codes_void_the_code() {
    let data = mock::workspace();
    let now = Instant::now();
    let mut code = data
        .request_code("ani@contoh.example", None, now)
        .expect("it");
    for typed in ["", "12345", "1234567", "12a456"] {
        let short = data.check_code(&mut code, typed);
        assert_eq!(short, Err(SignInProblem::Short));
    }
    // An expired code says nothing about guessing.
    let expired = data.check_code(&mut code, "111111");
    assert_eq!(expired, Err(SignInProblem::Expired));
    for left in (1..CHANCES).rev() {
        let wrong = data.check_code(&mut code, "000000");
        assert_eq!(wrong, Err(SignInProblem::Wrong { left }));
    }
    let void = Err(SignInProblem::Void);
    assert_eq!(data.check_code(&mut code, "000000"), void);
    assert_eq!(data.check_code(&mut code, "123456"), void);

    let later = now + RESEND_WAIT;
    let mut code = data
        .request_code("ani@contoh.example", Some(&code), later)
        .expect("it");
    let who = data.check_code(&mut code, "123456").expect("a proof");
    assert_eq!(&**who.email(), "ani@contoh.example");
}

#[test]
fn nothing_works_without_a_connection() {
    let mut data = mock::workspace();
    let now = Instant::now();
    let mut code = data
        .request_code("ani@contoh.example", None, now)
        .expect("it");
    for (connection, problem) in [
        (Connection::Offline, SignInProblem::Offline),
        (Connection::Failing, SignInProblem::Failing),
    ] {
        data.set_connection(connection);
        let sent = data.request_code("budi@contoh.example", None, now);
        assert_eq!(sent.err(), Some(problem));
        assert_eq!(data.check_code(&mut code, "000000"), Err(problem));
    }
    data.set_connection(Connection::Online);
    let wrong = data.check_code(&mut code, "000000");
    assert_eq!(wrong, Err(SignInProblem::Wrong { left: 4 }));
}

#[test]
fn an_address_finds_its_workspaces_with_the_last_one_first() {
    let mut data = mock::workspace();
    data.switch_workspace(WorkspaceId(1));
    data.switch_workspace(WorkspaceId(0));
    let bima = prove(&data, mock::ACCOUNT);
    let ids = |data: &Workspace| {
        let found = data.found_by(&bima).workspaces;
        found.into_iter().map(|it| it.id.0).collect::<Vec<_>>()
    };
    assert_eq!(ids(&data), [0, 1]);
    data.switch_workspace(WorkspaceId(1));
    data.sign_out();
    assert_eq!(ids(&data), [1, 0]);
    assert!(data.sign_in(&bima, WorkspaceId(1)));
    assert_eq!((data.is_signed_in(), data.id()), (true, WorkspaceId(1)));

    let nobody = prove(&data, "baru@contoh.example");
    assert_eq!(data.found_by(&nobody), Found::default());
    assert!(!data.sign_in(&nobody, WorkspaceId(0)));
    assert_eq!(&**data.account_email(), mock::ACCOUNT);
}

#[test]
fn a_guest_joins_the_channel_of_the_invitation() {
    let mut data = mock::workspace();
    let people = data.members().len();
    data.sign_out();
    let who = prove(&data, INVITED);
    let found = data.found_by(&who);
    assert_eq!(found.workspaces, []);
    let [invitation] = &found.invitations[..] else {
        panic!("{found:?}");
    };
    assert_eq!(&*invitation.by, "Bima Saputra");
    assert_eq!(invitation.access, Access::Guest);
    assert_eq!(invitation.channel.as_deref(), Some("desain"));
    assert_eq!(invitation.people, people);

    // Nobody without a name.
    assert!(
        data.accept_invitation(&who, invitation.id, None, "umum")
            .is_none()
    );
    assert_eq!(data.found_by(&who), found);

    let id = join(&mut data, INVITED, " Sekar  Ayu ");
    assert_eq!((data.id(), data.is_signed_in()), (id, true));
    assert_eq!(&**data.account_email(), INVITED);
    let me = data.member(data.me()).expect("me");
    assert_eq!((&*me.name, me.access), ("Sekar Ayu", Access::Guest));
    assert_eq!(&*me.contact.email, INVITED);
    assert_eq!(data.members().len(), people + 1);
    let [chat] = data.conversations() else {
        panic!("one channel");
    };
    assert_eq!(&*chat.name, "desain");
    assert!(chat.members.contains(&data.me()));
    assert_eq!(chat.messages.len(), 0);
    assert_eq!(names(&data).len(), 1);
    assert_eq!(data.found_by(&who).invitations, []);

    // What the one who asked finds.
    assert!(mock::sign_in(&mut data, mock::ACCOUNT));
    let new = data
        .members()
        .iter()
        .find(|it| &*it.contact.email == INVITED);
    let new = new.expect("a member").clone();
    assert_eq!((&*new.name, new.access), ("Sekar Ayu", Access::Guest));
    let design = data.conversation(DESIGN).expect("a channel");
    assert!(design.members.contains(&new.id));
    assert!(data.invites().all(|it| &*it.email != INVITED));
    let entry = data.audit().next().expect("an entry");
    assert_eq!(entry.what, AuditKind::Joined(new.id, Access::Guest));
    assert_eq!(entry.by, new.id);
}

#[test]
fn a_joined_workspace_holds_nothing_private_of_the_inviter() {
    let mut data = mock::workspace();
    let draft = InviteDraft {
        emails: "coba@contoh.example".into(),
        access: Access::Admin,
        chat: None,
    };
    data.invite(&draft).expect("an invitation");
    data.sign_out();
    let id = join(&mut data, "coba@contoh.example", "Coba");
    assert_eq!(data.id(), id);
    let everyone: Vec<_> = data.members().iter().map(|it| it.id).collect();
    let [chat] = data.conversations() else {
        panic!("one channel");
    };
    assert_eq!((&*chat.name, &chat.members), ("umum", &everyone));
    assert!(chat.messages.is_empty());
    let chat = chat.id;
    assert_eq!(data.access(), Access::Admin);
    assert!(data.tasks.is_empty() && data.projects().is_empty());
    assert!(data.invites().next().is_none());
    assert!(everyone.iter().all(|it| it.0 > id.first()));

    // Nothing leads back to the sample.
    assert_eq!(names(&data), ["Arunika Logistik"]);
    assert_eq!(data.workspaces()[0].id, id);
    assert!(!data.switch_workspace(WorkspaceId(0)));
    assert!(!data.switch_workspace(WorkspaceId(1)));

    // What happens here stays here.
    data.post(chat, "Halo").expect("a message");
    assert!(mock::sign_in(&mut data, mock::ACCOUNT));
    assert_eq!(names(&data).len(), 2);
    assert!(data.conversation(chat).is_none());
}

#[test]
fn a_new_address_makes_a_workspace_of_its_own() {
    let mut data = mock::workspace();
    data.sign_out();
    let before = data.workspaces().len();
    let who = prove(&data, "baru@contoh.example");
    let nameless = data.create_workspace_for(&who, None, &draft("Toko"));
    let missing = WorkspaceProblem::Founder(NameProblem::Missing);
    assert_eq!(nameless, Err(missing));
    assert_eq!(
        (data.is_signed_in(), data.workspaces().len()),
        (false, before)
    );

    // The address of the founder is refused, and that of the sample is not.
    let mut own = draft("Toko");
    own.emails = "baru@contoh.example".into();
    assert!(data.check_first_invites(&own, Some(&who)).is_err());
    own.emails = mock::ACCOUNT.into();
    assert_eq!(data.check_first_invites(&own, Some(&who)), Ok(()));

    let id = data
        .create_workspace_for(&who, Some(&sekar()), &draft("Toko"))
        .expect("a workspace");
    assert_eq!((data.id(), names(&data)), (id, vec!["Toko".to_owned()]));
    let me = data.member(data.me()).expect("me").clone();
    assert_eq!((&*me.name, me.access), ("Sekar", Access::Owner));

    // A later one takes over who they are by then, and the address stays.
    data.set_my_name("Sekar Ayu");
    data.set_my_contact(|contact| contact.email = "lain@contoh.example".into());
    data.create_workspace(&draft("Kedua")).expect("a workspace");
    assert_eq!(&*data.member(data.me()).expect("me").name, "Sekar Ayu");
    assert_eq!(&**data.account_email(), "baru@contoh.example");
    data.sign_out();
    let found = data.found_by(&who).workspaces;
    let found: Vec<_> = found.iter().map(|it| &*it.name).collect();
    assert_eq!(found, ["Kedua", "Toko"]);
}

#[test]
fn a_name_is_one_short_line() {
    assert_eq!(Member::check_name(" a \n b "), Ok("a b".to_owned()));
    assert_eq!(Member::check_name("  "), Err(NameProblem::Missing));
    let long = "a".repeat(LONGEST_PERSON + 1);
    assert_eq!(Member::check_name(&long), Err(NameProblem::TooLong));
    assert!(!mock::workspace().set_my_name(&long));
}

#[test]
fn withdrawn_and_declined_invitations_lead_nowhere() {
    let mut data = mock::workspace();
    let who = prove(&data, INVITED);
    let id = data.found_by(&who).invitations[0].id;
    assert!(data.set_invite_withdrawn(id, true));
    assert_eq!(data.found_by(&who).invitations, []);
    assert!(data.set_invite_withdrawn(id, false));

    // Nobody else can answer it.
    let other = prove(&data, "baru@contoh.example");
    data.decline_invitations(&other, &[id]);
    assert_eq!(data.found_by(&who).invitations.len(), 1);

    data.decline_invitations(&who, &[id]);
    assert_eq!(data.found_by(&who).invitations, []);
    let declined = AuditKind::InviteDeclined(INVITED.into());
    assert_eq!(data.audit().next().map(|it| &it.what), Some(&declined));
    // It is answered for good, but another one may follow.
    assert!(!data.set_invite_withdrawn(id, false) && !data.send_invite_again(id));
    let again = InviteDraft {
        emails: INVITED.into(),
        access: Access::Member,
        chat: None,
    };
    assert!(data.invite(&again).is_ok());
    assert_eq!(data.found_by(&who).invitations.len(), 1);
}

#[test]
fn whoever_was_deactivated_does_not_find_the_workspace() {
    let mut data = mock::workspace();
    let id = join(&mut data, INVITED, "Sekar");
    let who = prove(&data, INVITED);
    mock::sign_in(&mut data, mock::ACCOUNT);
    let member = data.members().last().expect("a member").id;
    let change: StaffChange = data.deactivate(member).expect("a change");
    data.sign_out();
    assert_eq!(data.found_by(&who), Found::default());
    assert!(!data.sign_in(&who, id) && !data.is_signed_in());

    mock::sign_in(&mut data, mock::ACCOUNT);
    assert!(data.undo_staff_change(&change));
    assert_eq!(data.found_by(&who).workspaces.len(), 1);
}

#[test]
fn google_finds_what_the_address_was_invited_to_and_no_more() {
    let mut data = mock::workspace();
    data.sign_out();
    let shouted = INVITED.to_uppercase();
    let who = google_says(&data, known_as(&shouted, "Sekar Ayu")).expect("a proof");
    let found = data.found_by(&who);
    assert_eq!((found.workspaces.len(), found.invitations.len()), (0, 1));
    let id = data
        .accept_invitation(&who, found.invitations[0].id, Some(&sekar()), "umum")
        .expect("a workspace");
    assert_eq!(&**data.account_email(), INVITED);

    mock::sign_in(&mut data, mock::ACCOUNT);
    let member = data.members().last().expect("a member").id;
    let _: StaffChange = data.deactivate(member).expect("a change");
    data.sign_out();
    let who = google_says(&data, known_as(&shouted, "Sekar Ayu")).expect("a proof");
    assert_eq!(data.found_by(&who), Found::default());
    assert!(!data.sign_in(&who, id) && !data.is_signed_in());
}

#[test]
fn an_account_can_be_asked_to_come_along_too() {
    let mut data = mock::workspace();
    join(&mut data, INVITED, "Sekar");
    mock::sign_in(&mut data, mock::ACCOUNT);
    data.create_workspace(&draft("Toko")).expect("a workspace");
    let invite = InviteDraft {
        emails: INVITED.into(),
        access: Access::Member,
        chat: None,
    };
    data.invite(&invite).expect("an invitation");
    let who = prove(&data, INVITED);
    let found = data.found_by(&who);
    assert_eq!((found.workspaces.len(), found.invitations.len()), (1, 1));
    // Who they are is known already.
    let id = found.invitations[0].id;
    data.accept_invitation(&who, id, None, "umum").expect("it");
    let me = data.member(data.me()).expect("me");
    assert_eq!((&*me.name, me.access), ("Sekar", Access::Member));
    assert_eq!(names(&data), ["Arunika Logistik", "Toko"]);
}

#[test]
fn a_fresh_sample_leaves_other_accounts_alone() {
    let mut data = mock::workspace();
    data.create_workspace(&draft("Toko")).expect("a workspace");
    let id = join(&mut data, INVITED, "Sekar");
    let data = data.with_fresh_sample();
    assert_eq!((data.id(), data.is_signed_in()), (id, true));
    assert_eq!(names(&data), ["Arunika Logistik"]);

    let mut data = data;
    mock::sign_in(&mut data, mock::ACCOUNT);
    assert_eq!(names(&data).len(), 2);
    let data = data.with_fresh_sample();
    assert_eq!((data.id(), data.is_signed_in()), (WorkspaceId(0), true));
    assert_eq!(data.found_by(&prove(&data, INVITED)).workspaces.len(), 1);
}

#[test]
fn everyone_keeps_their_own_photo_when_data_is_replaced() {
    let photo = |last| Picture::read(vec![0xFF, 0xD8, 0xFF, last]).expect("a picture");
    let mine = |data: &Workspace| data.member(data.me()).and_then(|me| me.photo.clone());
    let mut data = mock::workspace();
    data.set_my_photo(photo(1));
    join(&mut data, INVITED, "Sekar");
    data.set_my_photo(photo(2));

    // The sample of one account goes, and the other one notices nothing.
    let mut fresh = data.clone().with_fresh_sample();
    assert_eq!(mine(&fresh), Some(photo(2)));
    mock::sign_in(&mut fresh, mock::ACCOUNT);
    assert_eq!(mine(&fresh), None);

    let mut imported = mock::workspace().succeeded_by(data);
    assert_eq!(mine(&imported), Some(photo(1)));
    mock::sign_in(&mut imported, INVITED);
    assert_eq!(mine(&imported), Some(photo(2)));
}

#[test]
fn other_data_lets_the_same_account_go_on() {
    let mut joined = mock::workspace();
    let id = join(&mut joined, INVITED, "Sekar");
    let mut other = joined.clone();
    mock::sign_in(&mut other, mock::ACCOUNT);

    let next = joined.succeeded_by(other.clone());
    assert_eq!((next.id(), next.is_signed_in()), (id, true));
    let next = joined.succeeded_by(mock::workspace());
    assert!(!next.is_signed_in());
    assert_eq!(&**next.account_email(), INVITED);
}

#[test]
fn the_examples_lead_three_ways() {
    let mut data = mock::first_start();
    assert!(!data.is_signed_in() && data.account_email().is_empty());
    let example = |data: &Workspace, kind: Example| {
        let mut all = mock::examples(data).into_iter();
        all.find(|(it, _)| *it == kind).map(|(_, email)| email)
    };
    for (kind, workspaces, invitations) in [
        (Example::Registered, 2, 0),
        (Example::Invited, 0, 1),
        (Example::New, 0, 0),
    ] {
        let email = example(&data, kind).expect("an example");
        let found = data.found_by(&prove(&data, &email));
        let count = (found.workspaces.len(), found.invitations.len());
        assert_eq!(count, (workspaces, invitations));
    }

    join(&mut data, INVITED, "Sekar");
    let next = example(&data, Example::Invited);
    assert_eq!(next.as_deref(), Some("tegar.prakoso@arunika.example"));
    let who = prove(&data, "baru@contoh.example");
    data.create_workspace_for(&who, Some(&sekar()), &draft("Toko"))
        .expect("a workspace");
    let next = example(&data, Example::New);
    assert_eq!(next.as_deref(), Some("baru2@contoh.example"));
}

#[test]
fn an_older_invitation_does_not_return_for_a_member() {
    let mut data = mock::workspace();
    let who = prove(&data, INVITED);
    let old = data.found_by(&who).invitations[0].id;
    assert!(data.set_invite_withdrawn(old, true));
    let again = InviteDraft {
        emails: INVITED.into(),
        access: Access::Member,
        chat: None,
    };
    data.invite(&again).expect("an invitation");
    join(&mut data, INVITED, "Sekar");
    mock::sign_in(&mut data, mock::ACCOUNT);
    let people = data.members().len();
    // The undo of the first withdrawal may still be on screen.
    assert!(!data.set_invite_withdrawn(old, false));
    assert_eq!(data.found_by(&who).invitations, []);
    assert_eq!(data.members().len(), people);
}

#[test]
fn a_fresh_sample_does_not_turn_the_clock_back_for_others() {
    let mut data = mock::workspace();
    let id = join(&mut data, INVITED, "Sekar");
    let days = Duration::from_hours(5 * 24);
    assert!(data.catch_up(std::time::SystemTime::now() + days));
    let chat = data.conversations()[0].id;
    data.post(chat, "Halo").expect("a message");
    let now = data.now();
    let mut data = data.with_fresh_sample();
    assert_eq!((data.id(), data.now()), (id, now));
    mock::sign_in(&mut data, mock::ACCOUNT);
    assert_eq!(data.now(), now);

    // Alone, the sample begins on its first day again.
    let mut alone = mock::workspace();
    let start = alone.now();
    alone.catch_up(std::time::SystemTime::now() + days);
    assert_eq!(alone.with_fresh_sample().now(), start);
}

#[test]
fn what_waits_for_its_time_waits_for_its_account() {
    let mut data = mock::workspace();
    let chat = crate::ConversationId(1);
    let place = crate::SendPlace {
        chat,
        parent: None,
        is_also_in_chat: false,
    };
    let at = data.now().plus_minutes(5);
    data.set_draft(crate::DraftPlace::Chat(DESIGN), "Setengah jadi");
    let waiting = data.scheduled.len();
    data.schedule(place, "Nanti", at).expect("a time to come");
    let unread = data.workspaces()[0].unread;
    let id = join(&mut data, INVITED, "Sekar");
    let hour = std::time::SystemTime::now() + Duration::from_hours(1);
    assert!(data.catch_up(hour));
    let said = |data: &Workspace| {
        let chat = data.conversation(chat).expect("a channel");
        chat.messages.iter().any(|it| &*it.body == "Nanti")
    };
    let sample = data.all().find(|it| it.id != id && it.id.0 == 0);
    let sample = sample.expect("the sample");
    assert_eq!((said(sample), sample.scheduled.len()), (false, waiting + 1));

    assert!(mock::sign_in(&mut data, mock::ACCOUNT));
    assert!(said(&data));
    assert_eq!(data.workspaces()[0].unread, unread);
    let draft = data.draft(crate::DraftPlace::Chat(DESIGN));
    assert_eq!(draft.map(|it| &*it.text), Some("Setengah jadi"));
}

#[test]
fn a_guest_joins_even_if_the_channel_was_archived() {
    let mut data = mock::workspace();
    data.set_archived(DESIGN, true).expect("a change");
    let id = join(&mut data, INVITED, "Sekar");
    let [chat] = data.conversations() else {
        panic!("one channel");
    };
    assert!(chat.members.contains(&data.me()) && !chat.is_archived);
    let chat = chat.id;
    assert!(data.post(chat, "Halo").is_some());
    mock::sign_in(&mut data, mock::ACCOUNT);
    let member = data.members().last().expect("a member").id;
    let design = data.conversation(DESIGN).expect("a channel");
    assert!(!design.members.contains(&member));

    // Nothing is accepted twice.
    let who = prove(&data, INVITED);
    assert_eq!(data.found_by(&who).workspaces[0].id, id);
}

#[test]
fn a_photo_goes_along_to_whoever_sent_the_invitation() {
    let mut data = mock::workspace();
    let photo = Picture::read(vec![0xFF, 0xD8, 0xFF, 7]).expect("a picture");
    let who = prove(&data, INVITED);
    let invitation = data.found_by(&who).invitations[0].clone();
    let profile = Profile {
        photo: Some(photo.clone()),
        ..sekar()
    };
    data.accept_invitation(&who, invitation.id, Some(&profile), "umum")
        .expect("a workspace");
    let copies = data
        .all()
        .flat_map(|it| &it.members)
        .filter(|it| *it.contact.email == *INVITED);
    let photos: Vec<_> = copies.map(|it| it.photo.as_ref()).collect();
    assert_eq!(photos, [Some(&photo); 2]);
}

fn google_says(data: &Workspace, reply: GoogleReply) -> Result<Verified, GoogleProblem> {
    let request = data.request_google().expect("a request");
    data.check_google(Some(&request), &request.answer(reply))
}

fn known_as(email: &str, name: &str) -> GoogleReply {
    GoogleReply::Account {
        email: email.into(),
        name: name.into(),
    }
}

#[test]
fn google_and_a_code_open_the_same_account() {
    let mut data = mock::workspace();
    data.sign_out();
    let by_google = google_says(
        &data,
        known_as(" Bima.Saputra@Arunika.example", " Bima\n  S. "),
    );
    let by_google = by_google.expect("a proof");
    let by_code = prove(&data, mock::ACCOUNT);
    assert_eq!(by_google.email(), by_code.email());
    assert_eq!(by_google.name().map(|it| &**it), Some("Bima S."));
    assert_eq!(by_code.name(), None);
    let found = data.found_by(&by_google);
    assert_eq!(found, data.found_by(&by_code));
    assert_eq!(found.workspaces.len(), 2);

    assert!(data.sign_in(&by_google, found.workspaces[0].id));
    assert_eq!(&**data.account_email(), mock::ACCOUNT);
    // Google names only those who have no name here.
    let me = data.member(data.me()).expect("me");
    assert_eq!(&*me.name, "Bima Saputra");

    // The other way round, too.
    let new = google_says(&data, known_as("baru@contoh.example", "Raka")).expect("a proof");
    let id = data
        .create_workspace_for(&new, Some(&sekar()), &draft("Toko"))
        .expect("a workspace");
    data.sign_out();
    let found = data.found_by(&prove(&data, "baru@contoh.example"));
    assert_eq!(found.workspaces.first().map(|it| it.id), Some(id));
}

#[test]
fn only_the_question_that_waits_can_be_answered() {
    let data = mock::workspace();
    let first = data.request_google().expect("a request");
    let second = data.request_google().expect("a request");
    let late = first.answer(known_as(mock::ACCOUNT, "Bima"));
    let unasked = Err(GoogleProblem::Unasked);
    assert_eq!(data.check_google(None, &late), unasked);
    assert_eq!(data.check_google(Some(&second), &late), unasked);
    // Nor does a refusal that nobody waits for say anything.
    let refusal = first.answer(GoogleReply::Cancelled);
    assert_eq!(data.check_google(None, &refusal), unasked);
    assert!(data.check_google(Some(&first), &late).is_ok());
}

#[test]
fn google_proves_nothing_when_it_fails() {
    let mut data = mock::workspace();
    for (reply, problem) in [
        (GoogleReply::Cancelled, GoogleProblem::Cancelled),
        (GoogleReply::Failed, GoogleProblem::Failed),
        (known_as("bima", "Bima"), GoogleProblem::Failed),
    ] {
        assert_eq!(google_says(&data, reply), Err(problem));
    }
    let nameless = google_says(&data, known_as("ani@contoh.example", "  "));
    assert_eq!(nameless.expect("a proof").name(), None);

    let request = data.request_google().expect("a request");
    let answer = request.answer(known_as(mock::ACCOUNT, "Bima"));
    for (connection, problem) in [
        (Connection::Offline, GoogleProblem::Offline),
        (Connection::Failing, GoogleProblem::Failing),
    ] {
        data.set_connection(connection);
        assert_eq!(data.request_google(), Err(problem));
        assert_eq!(data.check_google(Some(&request), &answer), Err(problem));
    }
}
