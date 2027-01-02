//! A second, small workspace, where the current member is a guest: they help a
//! cooperative that rents a part of the warehouse.

use std::sync::Arc;

use super::TODAY;
use crate::{
    Access, AuditEntry, AuditKind, Contact, Conversation, ConversationId, ConversationKind, Due,
    Floor, Hair, Look, Member, MemberId, Message, MessageId, Moment, Presence, Priority, Project,
    ProjectId, TaskDraft, TaskStatus, WorkClock, Workspace, WorkspaceId, Zone, setup::Setup,
    shelves::Arrangement,
};

const ID: WorkspaceId = WorkspaceId(1);
const FIRST: u64 = ID.first();
const ME: MemberId = MemberId(FIRST + 1);
const RATNA: MemberId = MemberId(FIRST + 2);
const JOKO: MemberId = MemberId(FIRST + 3);
const MELATI: MemberId = MemberId(FIRST + 4);
const RENT: ProjectId = ProjectId(FIRST + 1);
const MEETING: ProjectId = ProjectId(FIRST + 2);

type Person = (
    MemberId,
    &'static str,
    &'static str,
    Access,
    Presence,
    (u8, Hair, u8, u8, bool),
);

#[rustfmt::skip]
const PEOPLE: [Person; 4] = [
    (ME, "Bima Saputra", "Konsultan gudang", Access::Guest, Presence::Open, (2, Hair::Swept, 0, 0, false)),
    (RATNA, "Ratna Dewanti", "Ketua", Access::Owner, Presence::Open, (1, Hair::Headscarf, 3, 2, true)),
    (JOKO, "Joko Susilo", "Kepala gudang", Access::Admin, Presence::Focusing, (3, Hair::Short, 0, 5, false)),
    (MELATI, "Melati Ayuningtyas", "Bendahara", Access::Member, Presence::Away, (0, Hair::Bun, 1, 6, false)),
];

/// Title, status, priority, owner, and due day relative to today.
#[rustfmt::skip]
const TASKS: [(&str, TaskStatus, Priority, MemberId, Option<u32>); 5] = [
    ("Ukur ulang area sewa blok D", TaskStatus::InProgress, Priority::High, ME, Some(3)),
    ("Kirim denah rak ke pengurus", TaskStatus::NotStarted, Priority::Normal, ME, Some(5)),
    ("Cek kelembapan area pupuk", TaskStatus::InProgress, Priority::Normal, JOKO, Some(1)),
    ("Perpanjang asuransi barang titipan", TaskStatus::InReview, Priority::High, MELATI, Some(6)),
    ("Pasang papan nama di pintu 6", TaskStatus::Done, Priority::Normal, JOKO, None),
];

pub(super) fn workspace(clock: WorkClock) -> Workspace {
    let mut data = Workspace {
        members: PEOPLE.map(member).to_vec(),
        projects: vec![
            Project::new(RENT, "Sewa gudang", "SG"),
            Project::new(MEETING, "Rapat anggota", "RA"),
        ],
        floor: Arc::new(Floor::small(&[ME, RATNA, JOKO, MELATI])),
        ..Workspace::empty(ID, "Koperasi Sinar Tani", ME, clock)
    };
    data.index_members();
    data.setup = Setup::new(&data.projects);
    data.conversations = conversations(&mut data.next_message);
    data.arrangement = Arrangement::of(&data.conversations);
    // A guest could not make them.
    let access = data.members.iter_mut().find(|it| it.id == ME);
    let access = access.map(|it| std::mem::replace(&mut it.access, Access::Member));
    for (title, status, priority, owner, due) in TASKS.into_iter().rev() {
        let draft = TaskDraft {
            title: title.into(),
            status,
            priority,
            due: due.map(|days| Due::on(TODAY + days)),
            ..TaskDraft::blank(RENT, owner)
        };
        if let Some(id) = data.create_task(&draft)
            && let Some(task) = data.tasks.get_mut(id)
        {
            for change in &mut task.history {
                (change.by, change.at) = (RATNA, Moment::new(TODAY - 4, 10, 0));
            }
        }
    }
    if let Some((member, access)) = data.member_mut(ME).zip(access) {
        member.access = access;
    }
    // Nobody waits for an answer yet.
    _ = data.take_cue();
    let at = Moment::new(TODAY - 60, 9, 0);
    data.audit
        .push(AuditEntry::new(RATNA, at, AuditKind::Created));
    data
}

fn member((id, name, role, access, presence, look): Person) -> Member {
    let first = name.split_whitespace().next().unwrap_or(name);
    Member {
        id,
        name: name.into(),
        role: role.into(),
        access,
        presence,
        status: None,
        quiet_until: None,
        is_quiet: false,
        away: Vec::new(),
        sees_sales: false,
        leave_quota: None,
        look: Look {
            skin: look.0,
            hair: look.1,
            hair_color: look.2,
            outfit: look.3,
            glasses: look.4,
        },
        photo: None,
        contact: Contact {
            team: "".into(),
            phone: "".into(),
            email: format!("{}@sinartani.example", first.to_lowercase()).into(),
            zone: Zone::Western,
        },
    }
}

fn conversations(next: &mut u64) -> Vec<Conversation> {
    let mut say = |author, days: u32, hour, minute, body: &str| {
        *next += 1;
        let at = Moment::new(TODAY - days, hour, minute);
        Message::new(MessageId(*next - 1), author, at, body)
    };
    let shared = vec![
        say(
            RATNA,
            2,
            9,
            15,
            "Pak Bima, selamat bergabung. Semua soal sewa gudang kita bahas di kanal ini.",
        ),
        say(
            ME,
            2,
            9,
            22,
            "Terima kasih, Bu Ratna. Denah blok D saya kirim setelah diukur ulang.",
        ),
        say(
            JOKO,
            1,
            14,
            40,
            "Area pupuk sudah kami kosongkan, jadi besok pagi bisa diukur.",
        ),
        say(JOKO, 0, 8, 50, "@Bima, kuncinya saya titip di pos depan."),
    ];
    let board = vec![say(
        RATNA,
        3,
        16,
        0,
        "Bahan rapat anggota tolong dilengkapi minggu ini.",
    )];
    let direct = vec![
        say(
            MELATI,
            1,
            10,
            5,
            "Pak, nomor polis asuransinya saya perlu sebelum Kamis.",
        ),
        say(ME, 1, 10, 30, "Siap, Bu. Sore ini saya kirim."),
    ];
    let new = shared.last().map(|message| message.id);
    let channel = |id, name: &str, purpose: &str, members: &[MemberId], messages| Conversation {
        description: purpose.into(),
        managers: vec![RATNA],
        messages,
        ..Conversation::new(
            ConversationId(FIRST + id),
            ConversationKind::Channel,
            name,
            members.to_vec(),
        )
    };
    vec![
        Conversation {
            project: Some(RENT),
            first_unread: new,
            ..channel(
                1,
                "gudang-bersama",
                "Sewa blok D untuk pupuk dan hasil panen.",
                &[RATNA, JOKO, MELATI, ME],
                shared,
            )
        },
        channel(
            2,
            "pengurus",
            "Urusan pengurus koperasi.",
            &[RATNA, JOKO, MELATI],
            board,
        ),
        Conversation {
            messages: direct,
            ..Conversation::new(
                ConversationId(FIRST + 101),
                ConversationKind::Direct(MELATI),
                "Melati Ayuningtyas",
                vec![ME, MELATI],
            )
        },
    ]
}
