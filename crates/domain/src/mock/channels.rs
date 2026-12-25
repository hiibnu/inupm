//! Who looks after the channels, and what changed in them before today.

use std::sync::Arc;

use super::{ME, TODAY};
use crate::{
    ChatLine, Conversation, ConversationId, MemberId, Message, MessageId, Moment, Posting,
    Workspace,
};

const DESIGN: ConversationId = ConversationId(3);
const NEWS: ConversationId = ConversationId(5);

/// The people who made a channel or took it over.
const MANAGERS: [(u64, &[u64]); 10] = [
    (1, &[1, 2]),
    (2, &[2, 16]),
    (3, &[3, 1]),
    (4, &[5, 1]),
    (5, &[9, 16]),
    (6, &[8]),
    (7, &[12]),
    (8, &[12]),
    (9, &[1, 2]),
    (10, &[16]),
];

pub(super) fn set_channels(data: &mut Workspace) {
    for (id, managers) in MANAGERS {
        if let Some(chat) = data.conversation_mut(ConversationId(id)) {
            chat.managers = managers.iter().copied().map(MemberId).collect();
        }
    }
    let day = |days: u32, hour, minute| Moment::new(TODAY - days, hour, minute);
    let hr = MemberId(9);
    let posting = ChatLine::Posting(Posting::Managers);
    tell(data, NEWS, hr, day(3, 8, 55), posting);
    say(
        data,
        NEWS,
        hr,
        day(3, 9, 0),
        "Kantor Jakarta tutup hari Kamis dan Jumat minggu depan. Gudang Cikarang tetap buka dengan jadwal sif biasa.",
    );
    say(
        data,
        NEWS,
        MemberId(16),
        day(1, 16, 45),
        "Rapat semua tim hari Senin jam 10.00 di ruang Merapi. Yang di luar kota bisa ikut lewat telepon.",
    );
    let added = ChatLine::Added(vec![ME, MemberId(14)]);
    tell(data, DESIGN, MemberId(3), day(2, 9, 12), added);
    if let Some(news) = data.conversation_mut(NEWS) {
        news.posting = Posting::Managers;
    }
}

fn say(data: &mut Workspace, chat: ConversationId, by: MemberId, at: Moment, body: &str) {
    let message = Message::new(MessageId(data.next_message), by, at, body);
    add(data, chat, message);
}

fn tell(data: &mut Workspace, chat: ConversationId, by: MemberId, at: Moment, event: ChatLine) {
    let mut line = Message::new(MessageId(data.next_message), by, at, "");
    line.event = Some(Arc::new(event));
    add(data, chat, line);
}

pub(super) fn add(data: &mut Workspace, chat: ConversationId, message: Message) {
    data.next_message += 1;
    if let Some(Conversation { messages, .. }) = data.conversation_mut(chat) {
        let ix = messages.partition_point(|other| other.at <= message.at);
        messages.insert(ix, message);
    }
}
