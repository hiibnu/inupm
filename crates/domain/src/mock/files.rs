//! Files that people sent before the day started, all made for this mock.

use super::TODAY;
use crate::{
    ConversationId, DraftPlace, MemberId, Message, MessagePath, Moment, NewFile, TaskFile, TaskId,
    Workspace,
};

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
const SHELVES: TaskId = TaskId(214);

macro_rules! sample {
    ($name:literal) => {
        NewFile::from_bytes($name, *include_bytes!(concat!("../../assets/mock/", $name)))
    };
}

pub(super) fn set_files(data: &mut Workspace) {
    let direct = |member: u64| ConversationId(100 + member);
    let sent = [
        (LAUNCH, "Kalau perlu", vec![sample!("jadwal-sif.csv")]),
        (
            DESIGN,
            "Versi terbaru",
            vec![sample!("kemasan.svg"), sample!("denah-rak.svg")],
        ),
        (direct(6), "Rak B-14", vec![sample!("denah-rak.svg")]),
        (direct(5), "Dokumennya", vec![sample!("kontrak-gudang.pdf")]),
        (direct(4), "Saya sedang", vec![sample!("ban-berjalan.gif")]),
        (
            ConversationId(120),
            "Truk besok",
            vec![sample!("gudang-cikarang.svg")],
        ),
    ];
    for (chat, start, files) in sent {
        let messages = data.conversation(chat).map(|chat| chat.messages.iter());
        let fits = |message: &&Message| message.body.starts_with(start);
        let Some(message) = messages.and_then(|mut messages| messages.find(fits)) else {
            continue;
        };
        let path = MessagePath::in_chat(chat, message.id);
        let files = data.name_files(files);
        if let Some(message) = data.message_mut(path) {
            message.files = files;
        }
    }
    let place = DraftPlace::Chat(direct(5));
    data.set_draft(
        place,
        "Ini kontrak yang sudah diperbaiki, dengan foto kemasannya.",
    );
    data.attach(
        place,
        vec![sample!("kontrak-gudang.pdf"), sample!("kemasan.svg")],
    );
    let [plan, notes] = [
        sample!("denah-rak.svg"),
        sample!("catatan-serah-terima.txt"),
    ]
    .map(|file| data.name_files(vec![file]));
    if let Some(task) = data.tasks.get_mut(&SHELVES) {
        task.files = plan
            .into_iter()
            .map(|file| TaskFile {
                file,
                by: MemberId(3),
                at: Moment::new(TODAY - 1, 11, 20),
            })
            .collect();
        if let Some(comment) = task.comments.first_mut() {
            comment.files = notes;
        }
    }
}
