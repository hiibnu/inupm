//! Projects, what is set up in them, tags, and everything that hangs on tasks,
//! against a server that follows sections 31 to 41 of the contract.

mod attack;
mod scenes;
mod talk;
mod walk;

use std::fmt::Write;

use super::{
    at,
    client::Client,
    server::{DEWI, RANI, Server},
};
use crate::TaskId;

impl Client {
    /// What a person can see of the work, as text. What only this device keeps
    /// for an undo is not in it.
    fn work(&self) -> String {
        let data = &self.root;
        let mut out = String::new();
        let mut line = |text: String| writeln!(out, "{text}").expect("room");
        for project in &data.projects {
            line(format!("{project:?}"));
            for stage in data.stages(project.id) {
                line(format!("  {stage:?}"));
            }
            for field in data.fields(project.id) {
                let about = (field.id, &field.name, field.kind, field.is_shown);
                line(format!("  {about:?}"));
                for option in field.options() {
                    line(format!("    {option:?}"));
                }
            }
        }
        let known = |id: u64| {
            let id = inupm_protocol::TagId::new(id);
            id.is_some_and(|id| self.replica.view.tags.contains_key(&id))
        };
        let mut tags: Vec<_> = data.tags.iter().filter(|it| known(it.id.0)).collect();
        tags.sort_by_key(|it| it.id);
        for tag in tags {
            line(format!("{tag:?}"));
        }
        for id in &data.task_order {
            let Some(task) = data.task(*id) else {
                continue;
            };
            line(format!(
                "{:?} {} {:?} {}",
                task.id, task.key, task.project, task.title
            ));
            let former: Vec<_> = task.former.iter().map(|it| &it.key).collect();
            line(format!("  former {former:?} {}", task.description));
            let status = (task.stage, task.status, task.priority, task.owner);
            line(format!("  {status:?} {:?}", task.dates()));
            line(format!("  helpers {:?}", task.helpers));
            line(format!("  tags {:?} {:?}", task.tags, data.tags_on(task)));
            for step in &task.steps {
                line(format!("  {step:?}"));
            }
            for field in data.fields(task.project) {
                if let Some(value) = data.field_value(task, field.id) {
                    line(format!("  {:?} {value:?}", field.id));
                }
            }
            let whole = data.parent_of(*id).map(|it| it.id);
            let parts: Vec<_> = data.subtasks(*id).map(|it| it.id).collect();
            line(format!("  part of {whole:?} with {parts:?}"));
            let relations = data.relations(*id).into_iter();
            let mut relations: Vec<_> = relations.map(|(is, other)| (is, other.id)).collect();
            relations.sort_unstable();
            line(format!("  {relations:?}"));
        }
        out
    }
}

fn company() -> (Server, Client, Client) {
    at(0);
    let mut server = Server::with_work();
    let mut rani = Client::new(RANI, &server);
    let mut dewi = Client::new(DEWI, &server);
    rani.settle(&mut server);
    dewi.settle(&mut server);
    (server, rani, dewi)
}

/// Everyone gets everything.
fn meet(server: &mut Server, clients: [&mut Client; 2]) {
    let [one, other] = clients;
    one.settle(server);
    other.settle(server);
    one.settle(server);
    assert_same(server, &[one, other]);
}

/// All hold the same as someone who comes with nothing.
fn assert_same(server: &Server, clients: &[&Client]) {
    for client in clients {
        let fresh = Client::new(client.me, server);
        let (own, wanted) = (client.work(), fresh.work());
        for (ix, (own, wanted)) in own.lines().zip(wanted.lines()).enumerate() {
            assert_eq!(own, wanted, "line {ix} for member {}", client.me);
        }
        assert_eq!(own.len(), wanted.len());
    }
}

fn steps(client: &Client, task: TaskId) -> Vec<String> {
    let task = client.root.task(task).expect("it is there");
    task.steps.iter().map(|it| it.text.to_string()).collect()
}
