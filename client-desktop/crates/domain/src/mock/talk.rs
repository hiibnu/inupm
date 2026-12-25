//! What the teams made for their conversations: groups to call, emoji of their
//! own, a thread in two places, and messages that wait for their time.

use super::{ME, TODAY};
use crate::{
    ConversationId, Emoji, EmojiProblem, MemberId, Message, MessagePath, Moment, NameProblem,
    Picture, ReactionKind, SendPlace, Workspace,
};

const LAUNCH: ConversationId = ConversationId(1);
const DESIGN: ConversationId = ConversationId(3);
const RANI: MemberId = MemberId(2);
const DEWI: MemberId = MemberId(3);

/// Drawn for this mock.
const TRUCK: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
<rect x="4" y="16" width="34" height="28" rx="5" fill="#3d7dd8"/>
<path d="M40 24h10a5 5 0 0 1 4 2l6 8a5 5 0 0 1 1 3v7H40z" fill="#f2a33c"/>
<path d="M45 28h5l5 7H45z" fill="#fff4dd"/>
<path d="M14 30l6 6 10-11" fill="none" stroke="#fff" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/>
<circle cx="17" cy="47" r="7" fill="#33363d"/><circle cx="17" cy="47" r="3" fill="#c9ccd3"/>
<circle cx="48" cy="47" r="7" fill="#33363d"/><circle cx="48" cy="47" r="3" fill="#c9ccd3"/>
</svg>"##;
const NEAT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
<path d="M8 20 32 8l24 12v28L32 58 8 48z" fill="#d9a06b"/>
<path d="M8 20l24 11 24-11v28L32 58 8 48z" fill="#c4854c"/>
<path d="M32 31v27" stroke="#a56a35" stroke-width="2"/>
<circle cx="46" cy="46" r="14" fill="#3fa36b"/>
<path d="M39 46l5 5 9-10" fill="none" stroke="#fff" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##;

/// The teams come first, because messages call them.
pub(super) fn set_teams(data: &mut Workspace) -> Result<(), NameProblem> {
    data.create_team("tim-gudang", &[6, 2, 11].map(MemberId))?;
    data.create_team("produk", &[1, 3, 4, 8].map(MemberId))?;
    Ok(())
}

pub(super) fn set_emoji(data: &mut Workspace) -> Result<(), EmojiProblem> {
    data.add_emoji("truk_tiba", Picture::read(TRUCK.as_bytes())?)?;
    data.add_emoji("rak_rapi", Picture::read(NEAT.as_bytes())?)?;
    for glyph in ["🚚", "🎉", "🙏", "👀", "✅"] {
        data.note_emoji(Emoji::Plain(glyph.into()));
    }
    Ok(())
}

/// Reactions, followed threads, and scheduled messages.
pub(super) fn set_talk(data: &mut Workspace) {
    let at = |hour, minute| Moment::new(TODAY, hour, minute);
    let plain = |glyph: &str| ReactionKind::Emoji(Emoji::Plain(glyph.into()));
    let find = |data: &Workspace, start: &str| {
        let chat = data.conversation(LAUNCH)?;
        let mut messages = chat.messages.iter();
        let message = messages.find(|message| message.body.starts_with(start))?;
        Some(MessagePath::in_chat(LAUNCH, message.id))
    };
    if let Some(thanks) = find(data, "Terima kasih, @Rani") {
        for (kind, by) in [
            (plain("🙏"), RANI),
            (ReactionKind::Agree, DEWI),
            (plain("🙏"), MemberId(6)),
        ] {
            data.react_by(thanks, &kind, by);
        }
        data.note_reaction(thanks, MemberId(6), at(10, 6));
    }
    let neat = data.custom_emoji().first().map(|emoji| emoji.id);
    if let (Some(offer), Some(neat)) = (find(data, "Kalau perlu uji coba"), neat) {
        data.react_by(offer, &ReactionKind::Emoji(Emoji::Custom(neat)), RANI);
    }
    // Everything up to one's own reply was read.
    if let Some(thread) = find(data, "Alur penerimaan") {
        let mine = data.message_at(thread).and_then(|message| {
            let mut replies = message.replies.iter();
            replies.rfind(|reply| reply.author == ME)
        });
        if let Some(mine) = mine.map(|reply| reply.id) {
            data.thread_mark_mut(LAUNCH, thread.id).seen = Some(mine);
        }
        let morning = data.now().next_mornings();
        let monday = morning.1.unwrap_or(morning.0);
        data.schedule(
            SendPlace::chat(DESIGN),
            "Selamat pagi. Tolong kumpulkan revisi kemasan sebelum jam 12, supaya bisa dikirim ke percetakan hari ini.",
            monday,
        );
        data.schedule(
            SendPlace::thread(LAUNCH, thread.id),
            "@Dewi, bagaimana hasil uji coba pencarian rak tadi pagi?",
            morning.0,
        );
    }
}

/// A thread whose last reply everyone in the channel should see.
pub(super) fn design_thread(next: &mut impl FnMut(u64, Moment, &str) -> Message) -> Vec<Message> {
    let at = |hour, minute| Moment::new(TODAY - 1, hour, minute);
    let mut latest = next(
        3,
        at(15, 2),
        "Versi terbaru halaman stok ada di Figma, halaman 4 sampai 9.",
    );
    let words = next(
        7,
        at(15, 20),
        "Teks tombolnya saya rapikan: \u{201c}Simpan perubahan\u{201d}, bukan \u{201c}Submit\u{201d}.",
    );
    let answer = "Ukuran teksnya sudah saya naikkan. Halaman 6 dan 7 siap ditinjau.";
    let question = next(
        15,
        at(15, 31),
        "Di layar gudang, teks jumlahnya masih terlalu kecil.",
    );
    let reply = next(3, at(15, 48), answer);
    let mut echo = next(3, at(15, 48), answer);
    echo.said_in = Some(MessagePath {
        chat: DESIGN,
        parent: Some(latest.id),
        id: reply.id,
    });
    latest.replies = vec![question, reply];
    vec![latest, words, echo]
}
