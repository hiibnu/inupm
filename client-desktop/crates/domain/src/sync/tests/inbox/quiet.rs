//! Levels, keywords, and do not disturb.

use super::*;
use crate::{Attention, QuietHours, Weekdays};

#[test]
fn levels_and_words_are_the_same_on_every_device() {
    let (mut server, mut clients) = company();
    clients[0].act(|it| it.set_attention(chat(GENERAL), Attention::Nothing));
    clients[0].act(|it| it.mute_until(chat(MONEY), it.now().plus_minutes(60)));
    for word in ["gudang", "stok", "retur"] {
        clients[0].act(|it| it.add_keyword(word));
    }
    meet(&mut server, &mut clients);
    let data = &clients[1].root;
    assert_eq!(clients[1].chat(GENERAL).attention(), Attention::Nothing);
    assert_eq!(clients[1].chat(MONEY).attention(), Attention::Mentions);
    let words: Vec<_> = data.keywords().iter().map(|it| &**it).collect();
    assert_eq!(words, ["gudang", "stok", "retur"]);

    let ix = clients[1].act(|it| it.remove_keyword("stok")).expect("it");
    meet(&mut server, &mut clients);
    clients[1].act(|it| it.restore_keyword(ix, "stok".into()));
    meet(&mut server, &mut clients);
    assert_eq!(&*clients[0].root.keywords()[1], "stok", "in its old place");

    clients[3].say(GENERAL, "stok habis");
    meet(&mut server, &mut clients);
    let rows = clients[0].root.inbox_part(InboxList::Mentions).rows;
    assert_eq!(rows, 1, "a keyword is a mention, muted or not");
    assert_eq!(clients[0].root.unread_mentions(chat(GENERAL)), 0);

    // The end of a pause is nothing to send.
    let sent = server.commands_seen();
    at(61);
    for client in &mut clients {
        client.act(Workspace::follow_clock);
    }
    assert_eq!(clients[1].chat(MONEY).attention(), Attention::All);
    meet(&mut server, &mut clients);
    assert_eq!(server.commands_seen(), sent);
}

#[test]
fn the_same_word_twice_and_too_many_words_do_no_harm() {
    let (mut server, mut clients) = company();
    clients[0].act(|it| it.add_keyword("gudang"));
    clients[1].act(|it| it.add_keyword("Gudang"));
    meet(&mut server, &mut clients);
    assert_eq!(clients[0].root.keywords().len(), 1);
    for ix in 0..40 {
        clients[0].act(|it| it.add_keyword(&format!("kata{ix}")));
    }
    meet(&mut server, &mut clients);
    let count = inupm_protocol::limits::KEYWORDS;
    assert_eq!(clients[1].root.keywords().len(), count);
    assert_eq!(clients[0].refused, []);
}

#[test]
fn others_see_that_someone_is_quiet_and_never_until_when() {
    let (mut server, mut clients) = company();
    clients[0].act(|it| it.set_quiet(it.now().plus_minutes(30)));
    meet(&mut server, &mut clients);
    let rani = crate::MemberId(RANI);
    assert!(!no_quiet(&clients[1].root));
    for other in &clients[2..] {
        assert!(other.root.is_quiet(rani));
        assert_eq!(other.root.quiet_until(rani), None);
    }
    at(31);
    server.tick();
    meet(&mut server, &mut clients);
    assert!(!clients[2].root.is_quiet(rani));
    assert!(no_quiet(&clients[0].root) && no_quiet(&clients[1].root));

    // And before its time, on the other device.
    clients[0].act(|it| it.set_quiet(it.now().plus_minutes(300)));
    meet(&mut server, &mut clients);
    clients[1].act(Workspace::end_quiet);
    meet(&mut server, &mut clients);
    assert!(no_quiet(&clients[0].root) && !clients[2].root.is_quiet(rani));
}

#[test]
fn weekly_hours_end_early_on_both_devices_and_stay_unknown_to_others() {
    let (mut server, mut clients) = company();
    let now = clients[0].root.now();
    let minute = now.hour() * 60 + now.minute();
    let hours = QuietHours {
        days: Weekdays::new(0..7).expect("days"),
        from: minute,
        to: (minute + 120) % 1440,
    };
    clients[0].act(|it| it.set_quiet_hours(Some(hours)));
    meet(&mut server, &mut clients);
    assert!(!no_quiet(&clients[1].root));
    let rani = crate::MemberId(RANI);
    assert!(!clients[2].root.is_quiet(rani), "nobody hears of them");
    clients[1].act(Workspace::end_quiet);
    meet(&mut server, &mut clients);
    assert!(no_quiet(&clients[0].root) && no_quiet(&clients[1].root));
    at(24 * 60 + 1);
    clients[0].act(Workspace::follow_clock);
    assert!(!no_quiet(&clients[0].root), "they begin again the next day");
}
