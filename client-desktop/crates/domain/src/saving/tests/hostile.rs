//! Files whose sum is right and whose content is not: numbers that point
//! nowhere, twice, or round in circles.

use super::*;
use crate::codec::bend;

/// Reads a file, but about one of `rarity` numbers is another one. Nothing if
/// that makes no sense at all.
fn bent(file: &[u8], seed: u64, rarity: usize) -> Option<SavedFile> {
    let mut dice = Dice(seed);
    let bend = move |number: u64| {
        if dice.roll(rarity) > 0 {
            return number;
        }
        match dice.roll(8) {
            0 => 0,
            1 => number + 1,
            2 => number.saturating_sub(1),
            3 => u32::MAX.into(),
            4 => MOST / 2,
            5 => u64::MAX,
            _ => dice.roll(400) as u64,
        }
    };
    bend::with(bend, || SavedFile::read(file, files()).ok())
}

/// Everything that can happen to numbers, without the long conversations.
fn crowded() -> Vec<u8> {
    let mut data = wandered(77, 500);
    data.switch_workspace(WorkspaceId(0));
    for chat in &mut data.conversations {
        let gone = chat.messages.len().saturating_sub(6);
        chat.messages.drain(..gone);
    }
    file_of(&data)
}

/// To look for more, set `ROUNDS` to 100,000 in a release build.
#[test]
fn numbers_that_mean_nothing_do_no_harm() {
    let rounds = std::env::var("ROUNDS").map_or(600, |it| it.parse().expect("a number"));
    let file = crowded();
    let mut opened = 0;
    for seed in 0..rounds {
        let rarity = [150, 600, 2500][usize::try_from(seed % 3).expect("small")];
        let Some(file) = bent(&file, seed, rarity) else {
            continue;
        };
        // Shown only when something fails.
        println!("seed {seed}");
        opened += 1;
        let mut dice = Dice(seed);
        let away = [0, 3 * HOUR, 40 * 24 * HOUR][dice.roll(3)];
        let (data, _) = file.resume(then() + Duration::from_secs(away));
        if let Ok(folder) = std::env::var("KEEP") {
            std::fs::write(format!("{folder}/{seed}"), file_of(&data)).expect("it");
        }
        let mut walk = Walk {
            data,
            dice,
            undo: Vec::new(),
        };
        for _ in 0..120 {
            walk.step();
            walk.data.follow_clock();
            walk.data.next_wake();
        }
        back(&walk.data);
    }
    assert!(opened > rounds / 10, "{opened} of {rounds}");
}

/// What the threads that read an import in the background have.
const SMALL_STACK: usize = 512 * 1024;

fn on_small_stack<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(SMALL_STACK);
        let thread = thread.spawn_scoped(scope, work).expect("a thread");
        thread.join().expect("no panic")
    })
}

#[test]
fn an_import_has_enough_stack() {
    let file = file_of(&small());
    on_small_stack(|| back(&SavedFile::read(&file, files()).expect("a file").workspace));
}

#[test]
fn a_file_that_goes_deep_is_refused_before_the_stack_ends() {
    // Workspaces in workspaces take the most room of all.
    let mut data = small();
    data.parked.clear();
    let mut deep = data.clone();
    for _ in 0..80 {
        let mut outer = data.clone();
        outer.conversations.truncate(1);
        outer.tasks.clear();
        outer.parked.push(deep);
        deep = outer;
    }
    let file = file_of(&deep);
    let is_refused = on_small_stack(|| SavedFile::read(&file, files()).is_err());
    assert!(is_refused);
}

/// Rules are made within the limits of a server. What is saved with more than
/// that from before still opens and runs, until somebody changes it.
#[test]
fn an_old_rule_above_the_limits_still_opens_and_runs() {
    use crate::{Deed, RuleHome, RulePlan, RuleProblem, Trigger};
    use inupm_protocol::limits;

    let mut data = mock::workspace();
    data.robots = crate::robots::Robots::default();
    let words = |count: usize| {
        let all = (0..count).map(|ix| format!("kata{ix}").into());
        Trigger::Words(all.collect())
    };
    let plan = |trigger, text: &str| RulePlan {
        name: "Aturan lama".into(),
        home: RuleHome::Channel(LAUNCH),
        trigger,
        conditions: Vec::new(),
        deeds: vec![Deed::Post {
            chat: LAUNCH,
            text: text.into(),
        }],
    };
    let fine = plan(words(limits::RULE_WORDS), "Dicatat");
    let (id, _) = data.make_rule(&fine).expect("complete");
    let refused = |data: &mut Workspace, plan: &RulePlan| data.make_rule(plan).err();
    let many = plan(words(limits::RULE_WORDS + 1), "Dicatat");
    assert_eq!(refused(&mut data, &many), Some(RuleProblem::ManyWords));
    let text = "a".repeat(limits::RULE_TEXT + 1);
    let long = plan(words(1), &text);
    assert_eq!(refused(&mut data, &long), Some(RuleProblem::LongText(0)));

    let rule = data.robots.rules.items.iter_mut().find(|it| it.id == id);
    rule.expect("it").plan = many.clone();
    let mut data = back(&data);
    assert_eq!(data.rule(id).expect("it").plan, many);
    data.say_by(LAUNCH, None, MemberId(2), "kata20 habis");
    data.run_rules();
    assert_eq!(data.runs_of(id).count(), 1);
    assert_eq!(
        data.edit_rule(id, &many).err(),
        Some(RuleProblem::ManyWords)
    );
}
