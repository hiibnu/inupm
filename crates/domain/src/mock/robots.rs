//! The rules and the app that the teams set up for themselves.

use super::{ME, TODAY};
use crate::{
    AppDraft, AppProblem, Condition, ConversationId, Deed, Effect, MemberId, Message, MessageId,
    Moment, Outcome, Priority, ProjectId, Robot, Rule, RuleHome, RuleId, RulePlan, RuleProblem,
    RuleSubject, Run, Service, TaskId, TaskStatus, Trigger, Weekdays, Workspace,
};

const OPERATIONS: ConversationId = ConversationId(2);
const DESIGN: ConversationId = ConversationId(3);
const PORTAL: ProjectId = ProjectId(1);
const AUDIT: ProjectId = ProjectId(3);
const AGUS: MemberId = MemberId(6);

pub(super) fn set_robots(data: &mut Workspace) -> Result<(), RuleProblem> {
    // The channel is open and the name is short.
    _ = set_app(data);
    // What follows belongs to the past, so nobody hears of it.
    let audit = data.audit.len();
    let signing = data
        .stages(AUDIT)
        .filter(|stage| stage.kind == TaskStatus::InReview)
        .last()
        .map(|stage| stage.id);
    if let Some(signing) = signing {
        let told = "{tugas} tinggal tanda tangan.";
        let (id, _) = data.make_rule(&RulePlan {
            name: "Kabar tanda tangan audit".into(),
            home: RuleHome::Project(AUDIT),
            trigger: Trigger::Status(signing),
            conditions: Vec::new(),
            deeds: vec![Deed::Tell {
                who: ME,
                text: told.into(),
            }],
        })?;
        set_run(data, id);
    }
    data.make_rule(&RulePlan {
        name: "Laporan kerusakan jadi tugas".into(),
        home: RuleHome::Channel(OPERATIONS),
        trigger: Trigger::Words(vec!["rusak".into(), "macet".into()]),
        conditions: Vec::new(),
        deeds: vec![Deed::MakeTask {
            project: PORTAL,
            title: "Periksa: {pesan}".into(),
            owner: AGUS,
        }],
    })?;
    let (id, _) = data.make_rule(&RulePlan {
        name: "Pengingat rekap mingguan".into(),
        home: RuleHome::Channel(OPERATIONS),
        trigger: Trigger::Time {
            days: Weekdays::MONDAY,
            minute: 8 * 60 + 30,
        },
        conditions: Vec::new(),
        deeds: vec![Deed::Post {
            chat: OPERATIONS,
            text: "Selamat pagi. Mohon isi rekap minggu lalu sebelum jam 11.00.".into(),
        }],
    })?;
    data.switch_rule(id, false);
    data.make_rule(&RulePlan {
        name: "Tugas mendesak yang telat".into(),
        home: RuleHome::Project(PORTAL),
        trigger: Trigger::Late,
        conditions: vec![Condition::Priority(Priority::Urgent)],
        deeds: vec![Deed::Tell {
            who: ME,
            text: "{tugas} melewati tenggat. Penanggung jawabnya {pemilik}.".into(),
        }],
    })?;
    data.audit.truncate(audit);
    let made = Moment::new(TODAY - 12, 13, 30);
    for rule in &mut data.robots.rules.items {
        set_time(rule, made);
    }
    Ok(())
}

fn set_time(rule: &mut Rule, at: Moment) {
    rule.at = at;
}

/// The rule told the current member about the task that waits for a signature.
fn set_run(data: &mut Workspace, rule: RuleId) {
    let task = TaskId(2014);
    let at = Moment::new(TODAY - 1, 15, 20);
    let text = data
        .task(task)
        .map(|it| format!("{} {} tinggal tanda tangan.", it.key, it.title));
    let id = data.robots.next_run();
    data.robots.runs.push(Run {
        id,
        rule,
        at,
        subject: RuleSubject::Task(task),
        outcome: Outcome::Did(vec![Ok(Effect::Told {
            who: ME,
            text: text.unwrap_or_default().into(),
        })]),
    });
}

/// A webhook of the packaging machine, with one message from yesterday.
fn set_app(data: &mut Workspace) -> Result<(), AppProblem> {
    let audit = data.audit.len();
    let (id, _) = data.add_app(&AppDraft {
        service: Service::Webhook,
        name: "Mesin cetak kemasan".into(),
        chat: Some(DESIGN),
    })?;
    data.audit.truncate(audit);
    let at = Moment::new(TODAY - 1, 11, 5);
    let message = Message::new(
        MessageId(data.next_message),
        Robot::App(id).actor(),
        at,
        "Cetak uji kemasan ukuran M selesai: 12 lembar, tinta kuning tersisa 18%.",
    );
    super::channels::add(data, DESIGN, message);
    Ok(())
}
