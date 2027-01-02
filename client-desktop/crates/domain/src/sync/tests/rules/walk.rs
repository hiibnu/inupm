//! Three people work on the same few rules, lose the connection, lose their
//! applications, and become guests, in any order that a die comes up with.

use super::{
    super::{
        client::Request,
        walk::{Dice, keep_little},
    },
    *,
};
use crate::Workspace;
use wire::Epoch;

struct Walk {
    dice: Dice,
    words: u32,
}

const PEOPLE: [u64; 3] = [RANI, DEWI, BUDI];

impl Walk {
    fn word(&mut self) -> String {
        self.words += 1;
        format!("kata{}", self.words)
    }

    fn edit(&mut self, plan: &mut RulePlan) {
        match self.dice.roll(7) {
            0 | 1 => plan.name = self.word().into(),
            2 => {
                let homes = [GENERAL, MONEY, LUNCH].map(|it| RuleHome::Channel(chat(it)));
                plan.home = self.dice.pick(&homes).expect("one");
            }
            3 => plan.trigger = Trigger::Joined,
            4 => plan.trigger = Trigger::Words(vec![self.word().into()]),
            5 if plan.deeds.len() > 1 => _ = plan.deeds.pop(),
            5 => plan.deeds.push(Deed::Tell {
                who: MemberId(self.dice.pick(&PEOPLE).expect("one")),
                text: self.word(),
            }),
            _ => plan.deeds[0] = says(GENERAL, &self.word()),
        }
    }

    fn act(&mut self, data: &mut Workspace, notices: &mut Vec<SetupChange>) {
        let ids: Vec<_> = data.rules().map(|it| it.id).collect();
        let Some(id) = self.dice.pick(&ids).filter(|_| self.dice.roll(7) > 0) else {
            let mut new = plan(&self.word());
            self.edit(&mut new);
            notices.extend(data.make_rule(&new).ok().map(|it| it.1));
            return;
        };
        let change = match self.dice.roll(12) {
            0..=3 => {
                let mut plan = data.rule(id).expect("picked").plan.clone();
                for _ in 0..self.dice.roll(3) {
                    self.edit(&mut plan);
                }
                data.edit_rule(id, &plan).ok().flatten()
            }
            4 | 5 => data.switch_rule(id, self.dice.roll(2) == 0),
            6 => data.delete_rule(id),
            7 => {
                let text = self.word();
                data.post(chat(GENERAL), &text);
                None
            }
            8 => {
                let messages = &data.conversation(chat(GENERAL)).expect("it").messages;
                let ids: Vec<_> = messages.iter().map(|it| it.id).collect();
                let id = self.dice.pick(&ids);
                let path = id.map(|id| crate::MessagePath::in_chat(chat(GENERAL), id));
                if let Some(path) = path {
                    data.delete_message(path);
                }
                None
            }
            _ => {
                if !notices.is_empty() {
                    let ix = self.dice.roll(notices.len());
                    data.undo_setup(notices.swap_remove(ix));
                }
                None
            }
        };
        notices.extend(change);
    }
}

fn walk(seed: u64, steps: usize, has_backups: bool) {
    at(0);
    let mut server = Server::with_rules();
    let people = [(RANI, 0), (DEWI, 0), (BUDI, 0), (RANI, 1)];
    let mut all = people.map(|(me, device)| Client::device(me, device, &server));
    let mut notices: Vec<Vec<SetupChange>> = people.iter().map(|_| Vec::new()).collect();
    let mut walk = Walk {
        dice: Dice(seed),
        words: 0,
    };
    let (mut minute, mut is_guest) = (0, false);
    let mut backup = server.clone();
    all.iter_mut().for_each(keep_little);
    for step in 0..steps {
        minute += i64::from(walk.dice.roll(3) == 0);
        at(minute);
        let who = walk.dice.roll(all.len());
        let client = &mut all[who];
        match walk.dice.roll(38) {
            0..=11 => client.act(|it| walk.act(it, &mut notices[who])),
            12 => client.act(|it| {
                walk.act(it, &mut notices[who]);
                walk.act(it, &mut notices[who]);
            }),
            13 => client.save(),
            14 => client.save_copy(),
            15 => {
                client.save();
                client.restart();
                notices[who].clear();
            }
            16 => client.cut(),
            17..=19 if client.wire.is_none() => client.reconnect(&mut server),
            20 | 21 => {
                client.save();
                client.send();
            }
            22 | 23 => client.reach(&mut server),
            24 | 25 => client.hear(),
            26 | 27 => client.stream(&server),
            28 | 29 => _ = client.receive(),
            30 => _ = client.ask(&server),
            // Something else comes before the change is noticed.
            31 | 32 => walk.act(&mut client.root, &mut notices[who]),
            33 if walk.dice.roll(3) == 0 => {
                is_guest = !is_guest;
                let access = if is_guest {
                    wire::Access::Guest
                } else {
                    wire::Access::Member
                };
                server.set_access(BUDI, access);
            }
            34 if walk.dice.roll(4) == 0 => {
                client.cut();
                client.load(&server);
            }
            35 if has_backups && walk.dice.roll(6) == 0 => {
                if walk.dice.roll(2) == 0 {
                    backup = server.clone();
                } else {
                    server = backup.clone();
                    let number = u8::try_from(step % 250).expect("small");
                    server.epoch = Epoch::from_bytes([number + 2; 16]);
                    all.iter_mut().for_each(Client::cut);
                }
            }
            36 | 37 => {
                let ids: Vec<_> = client.root.rules().map(|it| wired(it.id)).collect();
                let there = |id: &wire::RuleId| server.rule(*id).is_some();
                if let Some(id) = walk.dice.pick(&ids).filter(there) {
                    server.run(id, CLOCK);
                }
            }
            _ => {
                if matches!(client.request, Some(Request::Sent(_))) {
                    client.reach(&mut server);
                    client.cut();
                }
            }
        }
    }
    for client in &mut all {
        client.notice();
        client.save();
        client.cut();
        client.reconnect(&mut server);
    }
    for _ in 0..2 {
        for client in &mut all {
            client.settle(&mut server);
        }
    }
    assert_converged(&server, &all.each_ref());
}

#[test]
fn rules_end_up_the_same_for_everybody() {
    for seed in 0..15 {
        walk(seed, 300, false);
    }
}

#[test]
fn rules_end_up_the_same_after_a_backup() {
    for seed in 100..110 {
        walk(seed, 300, true);
    }
}

#[test]
#[ignore = "takes long"]
fn rules_end_up_the_same_after_many_walks() {
    for seed in 1_000..2_000 {
        walk(seed, 400, seed % 2 == 0);
    }
}
