//! Believable sample data: uneven lengths, long titles, late work, and one
//! conversation large enough to test scrolling.

mod approvals;
mod calls;
mod channels;
mod docs;
mod files;
mod goals;
mod news;
mod robots;
mod second;
mod signing;
mod staff;
mod talk;

use std::sync::Arc;

use crate::{
    Access, Amount, Change, ChangeKind, Comment, CommentId, Contact, Conversation, ConversationId,
    ConversationKind, Decor, DecorKind, Delivery, Desk, DeskId, Due, DueFilter, FieldId, FieldKind,
    FieldValue, Filter, Floor, GoalStatus, Grouping, Hair, InboxId, InboxItem, InboxReason,
    InboxSource, KeyIn, Look, Member, MemberId, Message, MessageId, MessagePath, Moment,
    NameProblem, Picture, Presence, Priority, Project, ProjectFacts, ProjectId, Reaction,
    ReactionKind, Rect, Relation, Repeat, Room, RoomId, RoomKind, Scope, SharedTask, Sort, Status,
    StatusFilter, Step, StepId, Tag, TagId, Task, TaskDraft, TaskId, TaskStatus, Vec2, ViewSetup,
    WorkClock, Workspace, WorkspaceId, Zone, messages::react, setup::Setup, shelves::Arrangement,
    stages::standard_stage, task::FormerKey,
};

pub const TODAY: u32 = 99;
pub const LARGE_CONVERSATION_LEN: usize = 10_000;

pub use signing::{Example, examples, first_start, google_account, sign_in};

/// The account that the sample belongs to.
pub const ACCOUNT: &str = "bima.saputra@arunika.example";

const ME: MemberId = MemberId(1);
/// Above every ID in the sample tasks.
const FIRST_NEW_TASK: u64 = 10_000;

const PEOPLE: [(&str, &str, Presence); 16] = [
    ("Bima Saputra", "Product Manager", Presence::Open),
    ("Rani Anggraini", "Operasional", Presence::Open),
    ("Dewi Kartika", "Desain", Presence::Focusing),
    (
        "Yohanes Situmorang",
        "Engineering",
        Presence::InConversation,
    ),
    ("Siti Nurhaliza Ramadhani", "Keuangan", Presence::Away),
    ("Agus Wijaya", "Gudang", Presence::Open),
    ("Maya Kusuma", "Konten", Presence::Focusing),
    ("Farhan Hakim", "Engineering", Presence::InConversation),
    ("Lestari Putri", "HR", Presence::Open),
    ("Tio Pranata", "Penjualan", Presence::Offline),
    ("Nadia Rahma", "Dukungan pelanggan", Presence::Open),
    ("Kevin Tanuwijaya", "Data", Presence::Focusing),
    ("Ayu Maharani", "Legal", Presence::Away),
    ("Agus Firmansyah", "Engineering", Presence::Open),
    ("Clara Wibowo", "Pemasaran", Presence::InConversation),
    ("Hendra Gunawan", "Direktur Operasional", Presence::Offline),
];

/// Skin, hair, hair colour, outfit, and glasses, in the order of `PEOPLE`.
const LOOKS: [(u8, Hair, u8, u8, bool); 16] = [
    (2, Hair::Swept, 0, 0, false),
    (1, Hair::Long, 1, 1, false),
    (0, Hair::Bob, 0, 2, true),
    (3, Hair::Curly, 0, 3, false),
    (1, Hair::Headscarf, 2, 4, false),
    (3, Hair::Short, 0, 5, false),
    (0, Hair::Bun, 2, 6, false),
    (2, Hair::Short, 1, 7, true),
    (1, Hair::Headscarf, 4, 3, true),
    (1, Hair::Swept, 1, 2, false),
    (2, Hair::Curly, 1, 0, false),
    (0, Hair::Short, 0, 6, true),
    (0, Hair::Long, 0, 5, false),
    (2, Hair::Curly, 0, 1, true),
    (0, Hair::Bob, 3, 7, false),
    (1, Hair::Swept, 5, 4, true),
];

const SMALL_TALK: [&str; 24] = [
    "Truk dari Cikarang sudah sampai, bongkar muat mulai jam 9.",
    "Oke.",
    "Stok kardus ukuran M tinggal dua hari lagi. Saya sudah kirim permintaan ke pengadaan, tapi belum ada balasan sejak Selasa.",
    "Tolong cek lagi nomor resi untuk pesanan Surabaya ya, ada yang tertukar.",
    "Siap, saya cek setelah makan siang.",
    "Scanner di pintu 3 error lagi. Sementara kami catat manual dulu.",
    "Sudah normal.",
    "Untuk minggu depan, jadwal sif malam mundur satu jam karena ada perawatan listrik di blok B. Mohon semua koordinator meneruskan ke timnya masing-masing.",
    "Terima kasih infonya.",
    "Ada tiga retur hari ini, semuanya karena alamat tidak lengkap.",
    "Boleh minta foto barangnya?",
    "Fotonya saya kirim lewat email saja, ukurannya besar.",
    "Laporan harian sudah saya unggah ke folder biasa.",
    "Angkanya beda dengan yang di dashboard, selisih 14 paket.",
    "Selisihnya dari pesanan yang dibatalkan kemarin sore, belum ikut terhitung.",
    "Baik, nanti saya sesuaikan.",
    "Forklift nomor 2 masuk servis sampai Kamis.",
    "Kalau begitu area C kita kosongkan dulu supaya tidak menumpuk.",
    "Setuju.",
    "Tamu audit datang jam 14.00, tolong siapkan rompi dan helm untuk empat orang.",
    "Sudah disiapkan di pos depan.",
    "Pengiriman ke Makassar tertunda karena cuaca, estimasi baru hari Senin.",
    "Saya kabari pelanggannya sekarang.",
    "Rekap lembur bulan ini ditutup hari Jumat jam 17.00.",
];

/// Lets some minutes pass at once, to see what they bring.
pub fn skip(data: &mut Workspace, minutes: u32) {
    data.clock = WorkClock::starting_at(data.now().plus_minutes(minutes));
    data.follow_clock();
}

pub fn workspace() -> Workspace {
    let members: Vec<Member> = (1..)
        .zip(PEOPLE.into_iter().zip(LOOKS))
        .map(|(id, ((name, role, presence), look))| Member {
            id: MemberId(id),
            name: name.into(),
            role: role.into(),
            access: access(id),
            presence,
            status: status(MemberId(id)),
            quiet_until: quiet_until(MemberId(id)),
            is_quiet: false,
            away: Vec::new(),
            sees_sales: false,
            leave_quota: None,
            contact: contact(id, name),
            look: Look {
                skin: look.0,
                hair: look.1,
                hair_color: look.2,
                outfit: look.3,
                glasses: look.4,
            },
            photo: None,
        })
        .collect();
    let mut ids = MessageIds(1);
    let conversations = conversations(&mut ids);
    let tasks = tasks();
    let task_order = tasks.iter().map(|task| task.id).collect();

    let mut workspace = Workspace {
        members,
        arrangement: Arrangement::of(&conversations),
        conversations,
        setup: Setup::new(&projects()),
        projects: projects(),
        tasks: tasks.into_iter().map(|task| (task.id, task)).collect(),
        task_order,
        next_task: FIRST_NEW_TASK,
        tags: tags(),
        // Far above those in `number_entries`.
        next_entry: 1_000_000,
        floor: Arc::new(floor()),
        next_message: ids.0,
        ..Workspace::empty(
            WorkspaceId(0),
            "Arunika Logistik",
            ME,
            WorkClock::starting_at(Moment::new(TODAY, 10, 24)),
        )
    };
    workspace.index_members();
    // Every name here is short and free, and every picture is one.
    _ = talk::set_teams(&mut workspace);
    _ = talk::set_emoji(&mut workspace);
    workspace.inbox = inbox(&workspace);
    files::set_files(&mut workspace);
    keep(&mut workspace);
    talk::set_talk(&mut workspace);
    channels::set_channels(&mut workspace);
    for (task, other, relation) in RELATIONS {
        workspace.relate_quietly(task, other, relation);
    }
    set_up(&mut workspace);
    news::set_news(&mut workspace);
    calls::set_calls(&mut workspace);
    staff::set_staff(&mut workspace);
    // Every rule and every app here is complete.
    _ = robots::set_robots(&mut workspace);
    workspace.parked = vec![second::workspace(workspace.clock)];
    // Everything here belongs to one account, which is in.
    workspace.settle_accounts();
    workspace.let_in(&ACCOUNT.into());
    workspace
}

/// The statuses, fields, views, templates, and repeating tasks that the teams
/// made for themselves.
fn set_up(workspace: &mut Workspace) {
    // Every name here is short and free, so nothing is left out.
    _ = set_up_projects(workspace);
    // Every goal here is complete.
    _ = goals::set_goals(workspace);
    // So is every request.
    _ = approvals::set_approvals(workspace);
    // Documents name tasks, so they come after them.
    docs::set_docs(workspace);
    let series = [
        (TaskId(2009), Repeat::Monthly(12)),
        (TaskId(1047), Repeat::Fortnightly),
        (TaskId(3004), Repeat::Weekly),
    ];
    for (id, repeat) in series {
        if let Some(task) = workspace.tasks.get_mut(id) {
            task.repeat = Some(repeat);
        }
    }
}

fn set_up_projects(workspace: &mut Workspace) -> Result<(), NameProblem> {
    const PORTAL: ProjectId = ProjectId(1);
    const YEARLY_AUDIT: ProjectId = ProjectId(3);
    let signing =
        workspace.add_stage(YEARLY_AUDIT, "Menunggu tanda tangan", TaskStatus::InReview)?;
    workspace.recolor_stage(signing, Some(3));
    if let Some(task) = workspace.tasks.get_mut(TaskId(2014)) {
        task.stage = signing;
    }

    let site = workspace.add_field(PORTAL, "Gudang", FieldKind::Choice)?;
    let mut sites = Vec::new();
    for name in ["Cikarang", "Surabaya", "Semua gudang"] {
        sites.extend(workspace.add_option(site, name)?);
    }
    workspace.show_field(site, true);
    let hours = workspace.add_field(PORTAL, "Perkiraan jam", FieldKind::Number)?;
    let approved = workspace.add_field(YEARLY_AUDIT, "Disetujui direksi", FieldKind::Checkbox)?;
    let mut fill = |id: u64, field: FieldId, value: FieldValue| {
        if let Some(task) = workspace.tasks.get_mut(TaskId(id)) {
            task.fields.push((field, value));
        }
    };
    for (id, place) in [(216, 0), (218, 2), (203, 0), (219, 1), (205, 2)] {
        if let Some(option) = sites.get(place) {
            fill(id, site, FieldValue::Choice(*option));
        }
    }
    for (id, amount) in [(214, 16), (205, 6), (209, 12)] {
        fill(id, hours, FieldValue::Number(Amount::whole(amount)));
    }
    fill(2014, approved, FieldValue::Checked);

    let week = ViewSetup {
        filter: Filter {
            status: Some(StatusFilter::Open),
            due: Some(DueFilter::ThisWeek),
            ..Filter::default()
        },
        sort: Sort::Due,
        grouping: Grouping::Owner,
        ..ViewSetup::first(Scope::Project(PORTAL))
    };
    workspace.save_view(Scope::Project(PORTAL), "Minggu ini per orang", &week)?;
    let urgent = ViewSetup {
        filter: Filter {
            status: Some(StatusFilter::Open),
            priority: Some(Priority::High),
            ..Filter::default()
        },
        ..ViewSetup::first(Scope::Mine)
    };
    workspace.save_view(Scope::Mine, "Prioritas tinggi", &urgent)?;
    workspace.save_task_as_template(TaskId(207), "Rencana peluncuran gudang")?;
    workspace.save_project_as_template(YEARLY_AUDIT, "Audit tahunan")?;
    Ok(())
}

/// What was pinned, saved, and passed on before the day started.
fn keep(workspace: &mut Workspace) {
    const LAUNCH: ConversationId = ConversationId(1);
    const RANI: MemberId = MemberId(2);
    let path = |workspace: &Workspace, ix: usize| {
        let message = workspace.conversation(LAUNCH)?.messages.get(ix)?;
        Some(MessagePath::in_chat(LAUNCH, message.id))
    };
    let (Some(target), Some(materials)) = (path(workspace, 0), path(workspace, 1)) else {
        return;
    };
    workspace.pin_by(target, RANI);
    workspace.save(materials);
    let quote = workspace.quote_of(target).map(Arc::new);
    let chat = workspace.direct_with(RANI);
    let chat = chat.and_then(|chat| workspace.conversation_mut(chat));
    if let Some(question) = chat.and_then(|chat| chat.messages.first_mut()) {
        question.quote = quote;
    }
    let (task, dewi) = (TaskId(214), MemberId(3));
    let shared = workspace.task(task).map(SharedTask::of);
    let chat = workspace.direct_with(dewi);
    let chat = chat.and_then(|chat| workspace.conversation_mut(chat));
    if let Some(news) = chat.and_then(|chat| chat.messages.first_mut()) {
        news.task = Some(task);
        news.shared = shared;
    }
}

/// The one who runs the company and the current member own the workspace.
fn access(id: u64) -> Access {
    match id {
        1 | 16 => Access::Owner,
        9 | 12 => Access::Admin,
        11 => Access::Guest,
        _ => Access::Member,
    }
}

fn status(member: MemberId) -> Option<Status> {
    let (text, until) = match member.0 {
        3 => (
            "Menyelesaikan desain kemasan",
            Some(Moment::new(TODAY, 14, 0)),
        ),
        5 => ("Kerja dari rumah", Some(Moment::new(TODAY + 1, 0, 0))),
        13 => ("Di notaris, balas setelah makan siang", None),
        _ => return None,
    };
    Some(Status {
        text: text.into(),
        until,
    })
}

/// Dewi wants to finish the packaging before noon.
fn quiet_until(member: MemberId) -> Option<Moment> {
    (member == MemberId(3)).then(|| Moment::new(TODAY, 12, 0))
}

const TEAMS: [&str; 16] = [
    "Produk dan teknologi",
    "Operasional Cikarang",
    "Produk dan teknologi",
    "Produk dan teknologi",
    "Keuangan dan legal",
    "Gudang Cikarang",
    "Pemasaran",
    "Produk dan teknologi",
    "SDM dan umum",
    "Pelanggan",
    "Pelanggan Makassar",
    "Produk dan teknologi",
    "Keuangan dan legal",
    "Produk dan teknologi",
    "Pemasaran",
    "Direksi",
];

/// Numbers and addresses that nobody has.
fn contact(id: u64, name: &str) -> Contact {
    let ix = usize::try_from(id - 1).unwrap_or(0);
    let words: Vec<_> = name.split_whitespace().map(str::to_lowercase).collect();
    let last = words.last().map_or("", String::as_str);
    let first = words.first().map_or("", String::as_str);
    Contact {
        team: TEAMS.get(ix).copied().unwrap_or_default().into(),
        phone: format!("0812-5550-{:04}", 100 + id * 7).into(),
        email: format!("{first}.{last}@arunika.example").into(),
        zone: match id {
            11 => Zone::Central,
            10 => Zone::Eastern,
            _ => Zone::Western,
        },
    }
}

struct MessageIds(u64);

impl MessageIds {
    fn next(&mut self) -> MessageId {
        let id = MessageId(self.0);
        self.0 += 1;
        id
    }

    fn message(&mut self, author: u64, at: Moment, body: &str) -> Message {
        Message::new(self.next(), MemberId(author), at, body)
    }
}

fn channel(
    id: u64,
    name: &str,
    description: &str,
    members: impl IntoIterator<Item = u64>,
    messages: Vec<Message>,
) -> Conversation {
    let members = members.into_iter().map(MemberId).collect();
    Conversation {
        description: description.into(),
        messages,
        ..Conversation::new(ConversationId(id), ConversationKind::Channel, name, members)
    }
}

fn conversations(ids: &mut MessageIds) -> Vec<Conversation> {
    let mut operations = channel(
        2,
        "operasional",
        "Kabar harian gudang, armada, dan jadwal sif.",
        1..=16,
        large_history(ids),
    );
    operations.first_unread = operations.messages.iter().rev().nth(3).map(|m| m.id);

    let design = talk::design_thread(&mut |author, at, body| ids.message(author, at, body));
    let finance = vec![ids.message(
        5,
        Moment::new(TODAY - 2, 11, 5),
        "Invoice vendor bulan Desember sudah lengkap. Pembayaran dijadwalkan Senin.",
    )];

    let mut list = vec![
        channel(
            1,
            "peluncuran-q1",
            "Persiapan versi baru untuk gudang Cikarang.",
            [1, 2, 3, 4, 6, 7, 8, 9, 11, 14, 15, 16],
            launch(ids),
        ),
        operations,
        channel(
            3,
            "desain",
            "Rancangan layar, teks, dan kemasan.",
            [3, 1, 7, 15, 2, 14],
            design,
        ),
        Conversation {
            is_private: true,
            ..channel(
                4,
                "keuangan",
                "Anggaran, invoice, dan pembayaran vendor.",
                [5, 1, 10, 13, 16],
                finance,
            )
        },
        channel(
            5,
            "pengumuman-kantor-jakarta",
            "Pengumuman untuk semua orang di kantor Jakarta.",
            1..=16,
            Vec::new(),
        ),
    ];
    list.extend(elsewhere(ids));
    list.extend(direct(ids));
    list
}

/// Channels the current member has not joined, one that is finished, and one
/// that only its members may know about.
fn elsewhere(ids: &mut MessageIds) -> [Conversation; 5] {
    let day = |days: u32, h, m| Moment::new(TODAY - days, h, m);
    let sport = vec![
        ids.message(
            8,
            day(2, 12, 10),
            "Lapangan futsal sudah dipesan untuk Kamis jam 19.00.",
        ),
        ids.message(14, day(2, 12, 24), "Saya ikut. Masih butuh satu kiper."),
    ];
    let help = vec![ids.message(
        12,
        day(1, 9, 30),
        "Kalau laptop minta pembaruan, jalankan setelah jam kerja saja.",
    )];
    let data = vec![ids.message(
        12,
        day(3, 14, 5),
        "Definisi \u{201c}pesanan selesai\u{201d} sekarang sama di semua laporan.",
    )];
    let finished = vec![ids.message(
        1,
        day(4, 16, 40),
        "Semua rak sudah pindah. Terima kasih, kanal ini saya tutup.",
    )];
    let board = vec![ids.message(16, day(1, 18, 0), "Bahan rapat direksi menyusul.")];
    [
        channel(
            6,
            "olahraga-bareng",
            "Futsal, lari pagi, dan badminton.",
            [8, 14, 6, 9, 11],
            sport,
        ),
        channel(
            7,
            "bantuan-it",
            "Tanya soal laptop, akun, dan printer.",
            [12, 4, 8, 14, 5, 13],
            help,
        ),
        channel(
            8,
            "data-dan-laporan",
            "Arti angka di laporan dan dashboard.",
            [12, 10, 16],
            data,
        ),
        Conversation {
            is_archived: true,
            ..channel(
                9,
                "pindah-gudang-2025",
                "Pemindahan rak dari gudang lama.",
                [1, 2, 6, 16],
                finished,
            )
        },
        Conversation {
            is_private: true,
            ..channel(10, "rapat-direksi", "Bahan rapat bulanan.", [16, 5], board)
        },
    ]
}

fn launch(ids: &mut MessageIds) -> Vec<Message> {
    let yesterday = |h, m| Moment::new(TODAY - 1, h, m);
    let today = |h, m| Moment::new(TODAY, h, m);

    let mut confusing = ids.message(
        2,
        today(9, 41),
        "Alur penerimaan barang masih membingungkan untuk tim gudang. Tiga orang berhenti di langkah \u{201c}Pilih lokasi rak\u{201d} karena daftar raknya terlalu panjang dan tidak bisa dicari.",
    );
    confusing.task = Some(TaskId(214));
    confusing.replies = vec![
        ids.message(
            3,
            today(9, 48),
            "Bisa kita ganti jadi kolom pencarian? Kebanyakan orang sudah hafal kode raknya.",
        ),
        ids.message(
            6,
            today(9, 52),
            "Betul, di gudang kami selalu pakai kode, misalnya `B-14`.",
        ),
        ids.message(
            1,
            today(10, 2),
            "Setuju. @Dewi, tolong buat versi dengan pencarian lebih dulu.",
        ),
        ids.message(
            3,
            today(10, 16),
            "@Bima, versi dengan pencarian sudah bisa dicoba. Boleh dilihat sebelum saya kirim ke tim gudang?",
        ),
    ];

    for member in [4, 6, 8] {
        react(
            &mut confusing.reactions,
            ReactionKind::Seen,
            MemberId(member),
        );
    }
    react(
        &mut confusing.replies[2].reactions,
        ReactionKind::Agree,
        MemberId(6),
    );

    let mut testing = ids.message(
        4,
        today(10, 12),
        "Integrasi printer label sudah jalan di staging, tapi masih menunggu izin akses dari vendor.",
    );
    testing.task = Some(TaskId(209));

    let mut offer = ids.message(6, today(10, 18), "Kalau perlu uji coba langsung, tim saya bisa bantu besok jam 8 sebelum truk pertama datang.");
    offer.is_edited = true;
    react(&mut offer.reactions, ReactionKind::Love, MemberId(4));
    react(&mut offer.reactions, ReactionKind::Love, ME);

    let mut failed = ids.message(
        1,
        today(10, 21),
        "Saya bagikan ringkasannya sebelum makan siang.",
    );
    failed.delivery = Delivery::Failed;

    let mut target = ids.message(
        1,
        yesterday(16, 5),
        "Target kita tetap: gudang Cikarang mulai pakai versi baru tanggal 26 Januari.",
    );
    for (kind, member) in [
        (ReactionKind::Agree, 2),
        (ReactionKind::Agree, 15),
        (ReactionKind::Celebrate, 9),
    ] {
        react(&mut target.reactions, kind, MemberId(member));
    }
    target.replies = vec![ids.message(
        16,
        yesterday(17, 20),
        "Baik. Tanggal ini sudah saya sampaikan ke direksi.",
    )];

    vec![
        target,
        ids.message(15, yesterday(16, 11), "Materi untuk tim lapangan siap Rabu. Yang masih saya butuhkan, *paling lambat Selasa*:\n- tangkapan layar stok dan retur\n- alur penerimaan barang\n- nama penanggung jawab tiap gudang"),
        ids.message(15, yesterday(16, 12), "@tim-gudang, kalau ada layar yang masih berubah, tolong beri tahu dari sekarang."),
        ids.message(3, yesterday(16, 30), "Layar stok dan retur sudah final. Penerimaan barang masih bisa berubah."),
        confusing,
        ids.message(1, today(9, 58), "Terima kasih, @Rani. Ini lebih penting daripada laporan mingguan, jadi kita dahulukan."),
        ids.message(3, today(10, 5), "Saya mulai sekarang. Perkiraan selesai sore ini."),
        testing,
        ids.message(8, today(10, 14), "Vendor bilang paling cepat besok pagi."),
        offer,
        failed,
    ]
}

fn direct(ids: &mut MessageIds) -> Vec<Conversation> {
    let threads: [(u64, &str); 6] = [
        (2, "Boleh saya telepon sebentar soal jadwal uji coba?"),
        (3, "Versi dengan pencarian sudah ada di halaman 7."),
        (
            4,
            "Saya sedang di ruang Merapi dengan vendor, balas agak lama ya.",
        ),
        (6, "Rak B-14 sampai B-20 sudah kami beri label baru."),
        (5, "Dokumennya sudah saya tanda tangani."),
        (10, "Selamat libur, sampai ketemu Senin."),
    ];
    let mut chats: Vec<_> = threads
        .into_iter()
        .map(|(member, text)| {
            let message = ids.message(member, Moment::new(TODAY, 8, 50), text);
            let first_unread = (member == 2).then_some(message.id);
            Conversation {
                first_unread,
                messages: vec![message],
                ..Conversation::new(
                    ConversationId(100 + member),
                    ConversationKind::Direct(MemberId(member)),
                    PEOPLE[usize::try_from(member - 1).unwrap_or(0)].0,
                    vec![ME, MemberId(member)],
                )
            }
        })
        .collect();
    let group = [
        (6, "Truk besok datang jam 8. Siapa yang jaga pintu 3?"),
        (2, "Saya. Label barunya juga sudah siap."),
    ];
    let messages = (30..)
        .zip(group)
        .map(|(minute, (author, text))| ids.message(author, Moment::new(TODAY, 8, minute), text))
        .collect();
    chats.push(Conversation {
        messages,
        ..Conversation::new(
            ConversationId(120),
            ConversationKind::Group,
            "Rani, Agus",
            vec![ME, MemberId(2), MemberId(6)],
        )
    });
    chats
}

fn large_history(ids: &mut MessageIds) -> Vec<Message> {
    let mut random = Lcg(7);
    let mut messages = Vec::with_capacity(LARGE_CONVERSATION_LEN);
    let per_day = LARGE_CONVERSATION_LEN.div_ceil(TODAY as usize);
    for day in 0..TODAY {
        let mut at = Moment::new(day, 7, 30);
        let mut author = 6;
        for _ in 0..per_day.min(LARGE_CONVERSATION_LEN - messages.len()) {
            if random.below(3) != 0 {
                author = 1 + random.below(PEOPLE.len() as u64);
            }
            let text =
                SMALL_TALK[usize::try_from(random.below(SMALL_TALK.len() as u64)).unwrap_or(0)];
            messages.push(ids.message(author, at, text));
            at = at.plus_minutes(u32::try_from(random.below(9)).unwrap_or(0));
        }
    }
    let asks = [
        (
            4,
            6,
            "@Bima, area C sudah penuh sejak pagi. Boleh kita pakai gudang cadangan sampai Senin?",
        ),
        (
            2,
            11,
            "@Bima, pelanggan di Makassar minta kepastian tanggal kirim. Saya jawab hari Senin, atau tunggu kabar lagi?",
        ),
    ];
    for (from_end, author, body) in asks {
        let ix = messages.len() - from_end;
        messages[ix].author = MemberId(author);
        messages[ix].body = body.into();
    }
    messages
}

/// Everything that mentions the current member, answers them, or hands them a
/// task. Older items are already read.
fn inbox(workspace: &Workspace) -> Vec<InboxItem> {
    let mut items = Vec::new();
    let mut add = |reason, source, from, at: Moment| {
        items.push(InboxItem {
            id: InboxId(0),
            reason,
            source,
            from,
            at,
            is_read: false,
            is_cleared: false,
            later: None,
            shown: None,
        });
    };
    for chat in &workspace.conversations {
        let mut add_message = |message: &Message, parent: Option<&Message>| {
            let reason = if message.author == ME {
                return;
            } else if workspace.calls_me(&message.body) {
                InboxReason::Mention
            } else if parent.is_some_and(|parent| parent.author == ME) {
                InboxReason::Reply
            } else {
                return;
            };
            let source = InboxSource::Message {
                chat: chat.id,
                message: message.id,
                parent: parent.map(|parent| parent.id),
            };
            add(reason, source, message.author, message.at);
        };
        for message in &chat.messages {
            add_message(message, None);
            for reply in &message.replies {
                add_message(reply, Some(message));
            }
        }
    }
    for task in workspace.tasks.values() {
        if let Some(handoff) = task.handoffs().last().filter(|handoff| handoff.to == ME) {
            let source = InboxSource::Task(task.id);
            add(InboxReason::Assigned, source, handoff.from, handoff.at);
        }
    }
    items.sort_by_key(|item| {
        (
            std::cmp::Reverse(item.at),
            item.source.path().map(|it| it.id),
        )
    });
    for (id, item) in (1..).zip(items.iter_mut().rev()) {
        item.id = InboxId(id);
        item.is_read = item.reason != InboxReason::Mention && item.at.day() < TODAY;
    }
    items
}

/// A small deterministic generator, so every run shows the same data.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % limit
    }
}

fn projects() -> Vec<Project> {
    vec![
        for_client(
            Project::new(ProjectId(1), "Portal gudang", "PG"),
            ("PT Lintas Niaga", "Produk digital"),
            TODAY + 24,
            GoalStatus::AtRisk,
        ),
        for_client(
            Project::new(ProjectId(2), "Situs perusahaan", "SP"),
            ("", "Produk digital"),
            TODAY + 52,
            GoalStatus::OnTrack,
        ),
        for_client(
            Project::new(ProjectId(3), "Audit tahunan 2026", "AT"),
            ("Kantor Akuntan Wibowo", "Keuangan"),
            TODAY - 2,
            GoalStatus::Behind,
        ),
        Project {
            keeper: Some(ME),
            ..Project::new(PERSONAL, "Pribadi", "PRB")
        },
    ]
}

fn for_client(
    project: Project,
    (client, category): (&str, &str),
    deadline: u32,
    health: GoalStatus,
) -> Project {
    Project {
        facts: ProjectFacts {
            client: client.into(),
            category: category.into(),
            deadline: Some(deadline),
            health: Some(health),
        },
        ..project
    }
}

/// Only the current member sees it.
const PERSONAL: ProjectId = ProjectId(4);

/// Number, title, status, priority, owner, and due day relative to today.
type Row = (u32, &'static str, TaskStatus, Priority, u64, Option<i32>);

#[rustfmt::skip]
const WAREHOUSE: [Row; 24] = {
    use {Priority::{High, Normal, Urgent}, TaskStatus::{Blocked, Done, InProgress, InReview, NotStarted}};
    [
        (214, "Ganti daftar rak dengan pencarian di alur penerimaan barang", InProgress, High, 3, Some(0)),
        (209, "Integrasi printer label", Blocked, Urgent, 4, Some(-2)),
        (216, "Setujui jadwal uji coba gudang Cikarang", NotStarted, High, 1, Some(0)),
        (198, "Tangkapan layar final untuk materi pelatihan", NotStarted, Normal, 15, Some(4)),
        (201, "Tinjau teks layar retur", InReview, Normal, 7, Some(1)),
        (218, "Tambah kolom nomor batch di layar stok", NotStarted, Normal, 14, Some(6)),
        (205, "Pesan kesalahan saat scanner terputus dari jaringan", InProgress, Normal, 8, Some(3)),
        (211, "Uji beban 200 pemindaian per menit", NotStarted, Normal, 12, None),
        (207, "Susun rencana kembali ke versi lama kalau peluncuran gagal", InProgress, High, 1, Some(-1)),
        (203, "Label rak B-14 sampai B-20", Done, Normal, 6, Some(-1)),
        (187, "Rapikan izin akses koordinator sif", Done, Normal, 14, Some(-1)),
        (212, "Cadangkan data stok sebelum pindah versi", Blocked, High, 12, Some(5)),
        (219, "Latihan tim lapangan, gelombang kedua", NotStarted, Normal, 2, Some(11)),
        (199, "Ukuran huruf di handheld terlalu kecil", InReview, High, 3, Some(0)),
        (194, "Ekspor laporan harian ke Excel", Done, Normal, 8, Some(-4)),
        (220, "Bereskan data barang ganda dari impor bulan Desember", NotStarted, Normal, 11, None),
        (189, "Pasang access point di lorong C", Done, Normal, 6, Some(-9)),
        (185, "Uji pindai barcode di ruang dingin", Done, High, 8, Some(-10)),
        (182, "Daftar gudang dan jam operasionalnya", Done, Normal, 2, Some(-16)),
        (178, "Rancang ulang alur penerimaan barang", Done, High, 3, Some(-18)),
        (175, "Pilih model handheld untuk tim lapangan", Done, Normal, 1, Some(-22)),
        (171, "Impor data barang dari sistem lama", Done, High, 12, Some(-25)),
        (168, "Wawancara koordinator sif di tiga gudang", Done, Normal, 7, Some(-32)),
        (164, "Petakan kebutuhan portal bersama tim operasional", Done, High, 4, Some(-39)),
    ]
};

#[rustfmt::skip]
const WEBSITE: [Row; 9] = {
    use {Priority::{High, Normal}, TaskStatus::{Blocked, Done, InProgress, InReview, NotStarted}};
    [
        (41, "Halaman karier dengan lowongan terbaru", InProgress, Normal, 9, Some(5)),
        (38, "Tinjau naskah halaman layanan", InReview, High, 1, Some(2)),
        (44, "Foto baru gudang Surabaya", Blocked, Normal, 15, Some(-3)),
        (36, "Formulir kontak tidak mengirim lampiran", InProgress, High, 14, Some(1)),
        (45, "Terjemahan bahasa Inggris untuk tiga halaman utama", NotStarted, Normal, 7, Some(12)),
        (46, "Pilih penyedia peta untuk halaman lokasi", NotStarted, Normal, 1, None),
        (33, "Perbarui nomor telepon kantor cabang", Done, Normal, 9, Some(-2)),
        (47, "Ukur waktu muat halaman di jaringan 3G", NotStarted, Normal, 12, Some(9)),
        (39, "Halaman kebijakan privasi", InReview, Normal, 13, Some(3)),
    ]
};

#[rustfmt::skip]
const AUDIT: [Row; 8] = {
    use {Priority::{High, Normal, Urgent}, TaskStatus::{Blocked, Done, InProgress, InReview, NotStarted}};
    [
        (12, "Kumpulkan bukti stok opname kuartal keempat", InProgress, Urgent, 5, Some(0)),
        (14, "Tanda tangan surat perikatan auditor", InReview, High, 16, Some(3)),
        (9, "Rekonsiliasi rekening bank Desember", InProgress, High, 5, Some(4)),
        (15, "Siapkan ruang kerja untuk tim auditor", NotStarted, Normal, 2, Some(10)),
        (16, "Ringkas kontrak pemasok di atas Rp500 juta", NotStarted, Normal, 13, Some(13)),
        (11, "Daftar aset tetap per lokasi", Blocked, Normal, 6, Some(2)),
        (8, "Unggah laporan pajak tahunan", Done, Normal, 5, Some(-5)),
        (17, "Kirim daftar akses sistem ke auditor", NotStarted, Normal, 1, Some(7)),
    ]
};

#[rustfmt::skip]
const OWN: [Row; 4] = {
    use {Priority::Normal, TaskStatus::{Done, NotStarted}};
    [
        (3, "Siapkan bahan penilaian kinerja saya", NotStarted, Normal, 1, Some(6)),
        (4, "Rapikan catatan rapat minggu ini", NotStarted, Normal, 1, Some(3)),
        (2, "Perpanjang SIM C", NotStarted, Normal, 1, None),
        (1, "Daftar pelatihan manajemen proyek", Done, Normal, 1, Some(-3)),
    ]
};

fn tasks() -> Vec<Task> {
    let projects = [
        (1, "PG", &WAREHOUSE[..]),
        (2, "SP", &WEBSITE),
        (3, "AT", &AUDIT),
        (PERSONAL.0, "PRB", &OWN),
    ];
    let mut tasks: Vec<Task> = projects
        .into_iter()
        .flat_map(|(project, prefix, rows)| rows.iter().map(move |row| task(project, prefix, row)))
        .collect();
    for task in &mut tasks {
        task.history.extend(history(&task.key));
        match &*task.key {
            "PG-214" => {
                task.description = SHELF_SEARCH.into();
                task.steps = steps(&[
                    ("Kolom pencarian menerima kode rak dan nama barang", true),
                    ("Hasil muncul setelah dua huruf", true),
                    ("Coba dengan sarung tangan di gudang Cikarang", false),
                    ("Perbarui panduan singkat untuk koordinator sif", false),
                ]);
                (task.steps[2].owner, task.steps[2].due) =
                    (Some(MemberId(8)), Some(Due::on(TODAY + 1)));
                task.steps[3].owner = Some(MemberId(11));
                task.comments = vec![
                    comment(
                        2,
                        Moment::new(TODAY, 10, 6),
                        "Tolong pastikan kode seperti B-14 dan b14 sama-sama ketemu.",
                    ),
                    comment(
                        3,
                        Moment::new(TODAY, 10, 15),
                        "Bisa. Spasi dan tanda hubung saya abaikan saat mencari.",
                    ),
                    comment(
                        1,
                        Moment::new(TODAY, 10, 24),
                        "Sarung tangan untuk uji coba ada di loker depan gudang.",
                    ),
                ];
                task.comments[1].answers = Some(CommentId(21401));
                let (kind, by) = (ReactionKind::Agree, vec![MemberId(2), MemberId(8)]);
                task.comments[1].reactions = vec![Reaction { kind, by }];
            }
            "PG-209" => {
                task.description = "Label dicetak langsung dari portal, tanpa mengetik ulang nomor resi. Masih menunggu izin akses dari vendor printer.".into();
                task.steps = steps(&[
                    ("Cetak label dari staging", true),
                    ("Izin akses ke API vendor", false),
                    ("Uji dengan tiga ukuran label", false),
                ]);
                task.comments = vec![comment(
                    4,
                    Moment::new(TODAY - 1, 15, 40),
                    "Vendor minta surat pernyataan sebelum membuka akses. Sudah saya kirim ke Legal.",
                )];
            }
            "PG-207" => {
                task.steps = steps(&[
                    ("Tentukan siapa yang memutuskan", true),
                    ("Tulis langkah untuk tiap gudang", false),
                ]);
            }
            _ => {}
        }
        number_entries(task);
    }
    tasks
}

/// Gives steps and comments their IDs: 21402 is the second one of task 214.
fn number_entries(task: &mut Task) {
    let ids = task.id.0 * 100 + 1..;
    for (step, id) in task.steps.iter_mut().zip(ids.clone()) {
        step.id = StepId(id);
    }
    for (comment, id) in task.comments.iter_mut().zip(ids) {
        comment.id = CommentId(id);
    }
}

fn task(project: u64, prefix: &str, row: &Row) -> Task {
    let &(number, title, status, priority, owner, due) = row;
    // The first project keeps its numbers as IDs, which messages refer to.
    let id = (project - 1) * 1000 + u64::from(number);
    let parts = PARTS.iter();
    let parent = PARTS.iter().find(|(_, part)| part.0 == id);
    Task {
        id: TaskId(id),
        number,
        key: format!("{prefix}-{number}").into(),
        former: former_of(TaskId(id)),
        title: title.into(),
        description: "".into(),
        project: ProjectId(project),
        status,
        stage: standard_stage(ProjectId(project), status),
        priority,
        owner: MemberId(owner),
        helpers: helpers_of(TaskId(id)),
        start: start_of(TaskId(id)),
        due: due.map(|days| due_of(TaskId(id), TODAY.saturating_add_signed(days))),
        tags: tags_of(prefix, number),
        history: beginning(project, status, owner, due.unwrap_or(0)),
        steps: Vec::new(),
        comments: Vec::new(),
        files: Vec::new(),
        parent: parent.map(|(whole, _)| *whole),
        subtasks: parts
            .filter(|(whole, _)| whole.0 == id)
            .map(|(_, part)| *part)
            .collect(),
        fields: Vec::new(),
        repeat: None,
        follow_up: None,
        told: None,
    }
}

/// Work starts on someone's desk before it reaches its owner. What is done was
/// finished on the day it was due.
fn beginning(project: u64, status: TaskStatus, owner: u64, due: i32) -> Vec<Change> {
    let by = if project == PERSONAL.0 { ME.0 } else { 2 };
    let day = TODAY.saturating_add_signed((due - 5).min(-8));
    let mut history = vec![change(by, Moment::new(day, 9, 30), ChangeKind::Created)];
    if status == TaskStatus::Done {
        let of = |kind| standard_stage(ProjectId(project), kind);
        let what = ChangeKind::Status {
            from: of(TaskStatus::InProgress),
            to: of(status),
        };
        let day = TODAY.saturating_add_signed(due);
        history.push(change(owner, Moment::new(day, 15, 10), what));
    }
    history
}

/// The first day of the tasks that take several.
fn start_of(id: TaskId) -> Option<Moment> {
    let days = match id.0 {
        207 => -4,
        201 => -1,
        205 | 2009 => 1,
        1041 => 2,
        212 | 218 => 3,
        1045 => 5,
        2015 => 7,
        219 => 8,
        _ => return None,
    };
    Some(Moment::new(TODAY.saturating_add_signed(days), 0, 0))
}

/// Only a few tasks need more than a day.
fn due_of(id: TaskId, day: u32) -> Due {
    let time = match id.0 {
        1038 => Some((10, 0)),
        2017 => Some((14, 30)),
        _ => None,
    };
    Due::on(day).with_time(time)
}

/// The description of PG-214.
const SHELF_SEARCH: &str = "Orang gudang sudah hafal kode rak, jadi daftar panjang hanya memperlambat mereka.\n\n*Yang perlu ada*\n- Kolom pencarian di langkah _Pilih lokasi rak_\n- Kode seperti `B-14` dan `b14` sama-sama ketemu\n- Tetap mudah dipakai dengan sarung tangan";

/// What happened to a task after it was made.
fn history(key: &str) -> Vec<Change> {
    match key {
        "PG-214" => vec![
            change(
                2,
                Moment::new(TODAY - 1, 16, 20),
                ChangeKind::Description {
                    from: "".into(),
                    to: SHELF_SEARCH.into(),
                },
            ),
            change(
                2,
                Moment::new(TODAY - 1, 16, 32),
                ChangeKind::Priority {
                    from: Priority::Normal,
                    to: Priority::High,
                },
            ),
            handoff(2, 3, Moment::new(TODAY, 10, 2)),
            change(
                3,
                Moment::new(TODAY, 10, 12),
                ChangeKind::Status {
                    from: standard_stage(ProjectId(1), TaskStatus::NotStarted),
                    to: standard_stage(ProjectId(1), TaskStatus::InProgress),
                },
            ),
            change(
                3,
                Moment::new(TODAY, 10, 20),
                ChangeKind::StepDone {
                    // The second step of the task.
                    id: StepId(21402),
                    text: "Hasil muncul setelah dua huruf".into(),
                },
            ),
        ],
        "PG-209" => vec![
            handoff(8, 4, Moment::new(TODAY - 3, 14, 20)),
            change(
                4,
                Moment::new(TODAY - 1, 15, 32),
                ChangeKind::Status {
                    from: standard_stage(ProjectId(1), TaskStatus::InProgress),
                    to: standard_stage(ProjectId(1), TaskStatus::Blocked),
                },
            ),
            change(
                4,
                Moment::new(TODAY - 1, 15, 38),
                ChangeKind::Tagged(TagId(2)),
            ),
        ],
        "PG-216" => vec![handoff(2, 1, Moment::new(TODAY, 9, 15))],
        "SP-38" => vec![handoff(9, 1, Moment::new(TODAY, 8, 40))],
        "AT-17" => vec![handoff(16, 1, Moment::new(TODAY - 2, 13, 10))],
        "PG-207" => vec![handoff(4, 1, Moment::new(TODAY - 1, 14, 5))],
        "SP-46" => vec![change(
            9,
            Moment::new(TODAY - 6, 11, 5),
            ChangeKind::Project {
                from: KeyIn {
                    project: ProjectId(1),
                    key: "PG-210".into(),
                },
                to: KeyIn {
                    project: ProjectId(2),
                    key: "SP-46".into(),
                },
            },
        )],
        "AT-9" => vec![handoff(16, 5, Moment::new(TODAY - 4, 9, 30))],
        _ => Vec::new(),
    }
}

/// Which tasks are part of which.
const PARTS: [(TaskId, TaskId); 5] = [
    (TaskId(214), TaskId(199)),
    (TaskId(214), TaskId(211)),
    (TaskId(214), TaskId(203)),
    (TaskId(207), TaskId(212)),
    (TaskId(2012), TaskId(2011)),
];

/// What the second task is to the first.
const RELATIONS: [(TaskId, TaskId, Relation); 5] = [
    (TaskId(198), TaskId(214), Relation::BlockedBy),
    (TaskId(198), TaskId(201), Relation::BlockedBy),
    (TaskId(219), TaskId(216), Relation::BlockedBy),
    (TaskId(1041), TaskId(1044), Relation::BlockedBy),
    (TaskId(214), TaskId(205), Relation::Related),
];

/// Who works on a task with its owner.
fn helpers_of(id: TaskId) -> Vec<MemberId> {
    let people: &[u64] = match id.0 {
        214 => &[8, 11],
        207 => &[4],
        209 => &[8],
        1041 => &[1, 7],
        2012 => &[6, 2, 13, 16],
        _ => &[],
    };
    people.iter().map(|id| MemberId(*id)).collect()
}

/// The key that a task had before it moved.
fn former_of(id: TaskId) -> Vec<FormerKey> {
    let was_moved = id == TaskId(1046);
    let key = FormerKey {
        project: ProjectId(1),
        number: 210,
        key: "PG-210".into(),
        stage: None,
        landed: None,
    };
    was_moved.then_some(key).into_iter().collect()
}

fn tags() -> Vec<Tag> {
    (1..)
        .zip(["Lapangan", "Vendor", "Hukum", "Desain", "Data"])
        .map(|(id, name)| Tag::new(TagId(id), name.into()))
        .collect()
}

fn tags_of(prefix: &str, number: u32) -> Vec<TagId> {
    let tags: &[u64] = match (prefix, number) {
        ("PG", 214) => &[1, 4],
        ("PG", 216 | 219) => &[1],
        ("PG", 209) => &[2],
        ("PG", 199 | 201) | ("SP", 41) => &[4],
        ("PG", 212 | 220) => &[5],
        ("SP", 46) => &[2, 5],
        ("SP", 39) | ("AT", 14) => &[3],
        ("AT", 16) => &[2, 3],
        _ => &[],
    };
    tags.iter().map(|id| TagId(*id)).collect()
}

fn change(by: u64, at: Moment, what: ChangeKind) -> Change {
    Change {
        by: MemberId(by),
        at,
        what,
    }
}

fn handoff(from: u64, to: u64, at: Moment) -> Change {
    let (from, to) = (MemberId(from), MemberId(to));
    change(from.0, at, ChangeKind::Owner { from, to })
}

fn steps(steps: &[(&str, bool)]) -> Vec<Step> {
    steps
        .iter()
        .map(|&(text, is_done)| Step {
            is_done,
            ..Step::new(StepId(0), text.into())
        })
        .collect()
}

fn comment(author: u64, at: Moment, body: &str) -> Comment {
    Comment {
        id: CommentId(0),
        author: MemberId(author),
        at,
        body: body.into(),
        files: Vec::new(),
        is_edited: false,
        answers: None,
        reactions: Vec::new(),
        is_waiting: false,
    }
}

/// Gives everyone a photo, to measure how long showing them takes.
pub fn give_photos(workspace: &mut Workspace, photo: impl Fn(MemberId) -> Option<Picture>) {
    for member in &mut workspace.members {
        member.photo = photo(member.id);
    }
}

/// Fills a project with extra tasks, to measure long lists.
pub fn add_tasks(workspace: &mut Workspace, project: ProjectId, count: usize) {
    let mut random = Lcg(11);
    for ix in 0..count {
        let mut pick = |limit: usize| usize::try_from(random.below(limit as u64)).unwrap_or(0);
        let (_, title, ..) = WAREHOUSE[pick(WAREHOUSE.len())];
        let draft = TaskDraft {
            title: title.into(),
            status: TaskStatus::ALL[pick(TaskStatus::ALL.len())],
            priority: Priority::ALL[pick(Priority::ALL.len())],
            owner: MemberId(1 + pick(PEOPLE.len()) as u64),
            due: Some(Due::on(TODAY - 5 + u32::try_from(pick(20)).unwrap_or(0))),
            // As many as in a project where people use them.
            tags: tags().get(ix % 10).map(|tag| tag.id).into_iter().collect(),
            ..TaskDraft::blank(project, ME)
        };
        workspace.create_task(&draft);
    }
}

fn floor() -> Floor {
    let room = |id, kind, name: &str, bounds: Rect, door, table, channel: Option<u64>| Room {
        id: RoomId(id),
        kind,
        name: name.into(),
        bounds,
        door,
        table,
        channel: channel.map(ConversationId),
    };
    let rooms = vec![
        room(
            1,
            RoomKind::Meeting,
            "Merapi",
            Rect::new(0., 0., 380., 280.),
            Rect::new(270., 274., 80., 12.),
            Some(Rect::new(96., 130., 188., 78.)),
            Some(1),
        ),
        room(
            2,
            RoomKind::Meeting,
            "Rinjani",
            Rect::new(380., 0., 310., 280.),
            Rect::new(590., 274., 80., 12.),
            Some(Rect::new(462., 134., 146., 72.)),
            Some(2),
        ),
        room(
            3,
            RoomKind::Meeting,
            "Bromo",
            Rect::new(690., 0., 310., 280.),
            Rect::new(900., 274., 80., 12.),
            Some(Rect::new(772., 134., 146., 72.)),
            None,
        ),
        room(
            4,
            RoomKind::Quiet,
            "Ruang tenang",
            Rect::new(1290., 0., 350., 320.),
            Rect::new(1284., 190., 12., 80.),
            None,
            None,
        ),
        room(
            5,
            RoomKind::Pantry,
            "Pantry",
            Rect::new(1290., 640., 350., 380.),
            Rect::new(1284., 780., 12., 80.),
            Some(Rect::new(1392., 840., 146., 72.)),
            None,
        ),
    ];

    let mut desks = Vec::with_capacity(24);
    let mut owner = 1..=PEOPLE.len() as u64;
    for row in 0_u8..4 {
        for column in 0_u8..6 {
            let x = 90. + f32::from(column) * 168. + f32::from(column / 2) * 64.;
            let y = 446. + f32::from(row) * 150.;
            desks.push(Desk {
                id: DeskId(u64::from(row) * 6 + u64::from(column) + 1),
                owner: owner.next().map(MemberId),
                bounds: Rect::new(x, y, 120., 44.),
                seat: Vec2::new(x + 60., y - 16.),
            });
        }
    }

    Floor {
        bounds: Rect::new(0., 0., 1640., 1020.),
        rooms,
        desks,
        decor: decor(),
    }
}

fn decor() -> Vec<Decor> {
    [
        (DecorKind::Rug, 1028., 104., 236., 150.),
        (DecorKind::Bookshelf, 1040., 40., 96., 20.),
        (DecorKind::TallPlant, 1220., 44., 28., 18.),
        (DecorKind::Sofa, 1066., 112., 150., 36.),
        (DecorKind::CoffeeTable, 1100., 190., 84., 34.),
        (DecorKind::Whiteboard, 130., 0., 120., 1.),
        (DecorKind::Whiteboard, 490., 0., 90., 1.),
        (DecorKind::Window, 36., 0., 72., 1.),
        (DecorKind::Window, 276., 0., 72., 1.),
        (DecorKind::Window, 404., 0., 72., 1.),
        (DecorKind::Window, 600., 0., 72., 1.),
        (DecorKind::Window, 724., 0., 72., 1.),
        (DecorKind::Window, 810., 0., 72., 1.),
        (DecorKind::Window, 896., 0., 72., 1.),
        (DecorKind::Window, 1144., 0., 72., 1.),
        (DecorKind::Window, 1544., 0., 72., 1.),
        (DecorKind::TallPlant, 22., 50., 28., 18.),
        (DecorKind::Plant, 640., 50., 26., 16.),
        (DecorKind::TallPlant, 950., 50., 28., 18.),
        (DecorKind::Rug, 1356., 120., 220., 140.),
        (DecorKind::Bookshelf, 1330., 40., 96., 20.),
        (DecorKind::Bookshelf, 1428., 40., 96., 20.),
        (DecorKind::Beanbag, 1390., 150., 56., 34.),
        (DecorKind::Beanbag, 1490., 186., 56., 34.),
        (DecorKind::Lamp, 1590., 48., 20., 14.),
        (DecorKind::Fridge, 1312., 680., 52., 24.),
        (DecorKind::Counter, 1372., 680., 196., 28.),
        (DecorKind::Plant, 1594., 688., 26., 16.),
        (DecorKind::TallPlant, 1240., 350., 28., 18.),
        (DecorKind::TallPlant, 22., 385., 28., 18.),
        (DecorKind::Plant, 1238., 984., 26., 16.),
        (DecorKind::Rug, 1326., 420., 270., 150.),
        (DecorKind::Sofa, 1384., 430., 150., 36.),
        (DecorKind::CoffeeTable, 1418., 512., 84., 34.),
        (DecorKind::Lamp, 1572., 440., 20., 14.),
    ]
    .into_iter()
    .map(|(kind, x, y, w, h)| Decor {
        kind,
        bounds: Rect::new(x, y, w, h),
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_data_is_internally_consistent() {
        let workspace = workspace();
        let mut seen = std::collections::HashSet::new();

        for chat in workspace.conversations() {
            for message in &chat.messages {
                assert!(seen.insert(message.id), "duplicate {:?}", message.id);
                assert!(workspace.actor_name(message.author).is_some());
                assert!(message.task.is_none_or(|id| workspace.task(id).is_some()));
                let mut wrote = message.replies.iter().chain([message]);
                assert!(
                    wrote
                        .all(|it| it.author.robot().is_some() || chat.members.contains(&it.author)),
                    "{} has a message from someone outside",
                    chat.name
                );
            }
            assert!(chat.messages.is_sorted_by_key(|message| message.at));
        }
        for task in workspace.tasks() {
            assert!(workspace.member(task.owner).is_some());
            assert!(workspace.project(task.project).is_some());
            assert!(task.helpers().all(|id| workspace.member(id).is_some()));
            assert!(task.tags.iter().all(|tag| workspace.tag(*tag).is_some()));
            assert!(task.history.is_sorted_by_key(|change| change.at));
            let last = task.handoffs().last();
            assert!(last.is_none_or(|handoff| handoff.to == task.owner));
            for part in workspace.subtasks(task.id) {
                assert_eq!(part.project, task.project);
                assert!(workspace.subtasks(part.id).next().is_none());
            }
        }
    }

    #[test]
    fn nothing_happens_twice_in_a_history() {
        for task in workspace().tasks() {
            let mut entries = task.history.windows(2);
            assert!(entries.all(|pair| pair[0] != pair[1]), "{}", task.key);
        }
    }

    #[test]
    fn large_conversation_has_the_promised_size() {
        let workspace = workspace();

        assert_eq!(
            workspace.conversations()[1].messages.len(),
            LARGE_CONVERSATION_LEN
        );
    }

    #[test]
    fn furniture_stays_inside_the_floor_and_out_of_rooms() {
        let floor = floor();

        assert_eq!(floor.desks.len(), 24);
        for desk in &floor.desks {
            assert!(desk.bounds.right() <= floor.bounds.right());
            assert!(desk.bounds.bottom() <= floor.bounds.bottom());
            assert!(
                floor
                    .rooms
                    .iter()
                    .all(|room| !room.bounds.intersects(desk.bounds))
            );
        }
    }
}
