//! Repositories at GitHub, for managers only. Nobody checks here whether a
//! push is real.

use inupm_protocol::limits;
use serde_json::{Value, json};

use super::{Answer, GENERAL, NOW, World, refused};

/// What the addresses here have in common.
pub const ADDRESS: &str = "https://kantor.example/v1/hooks/github/";

pub struct Hook {
    workspace: u64,
    pub id: u64,
    pub secret: String,
    /// The reader does not see its channel.
    pub is_hidden: bool,
    repository: Option<String>,
    is_heard: bool,
}

impl World {
    pub fn add_hook(&mut self, workspace: u64) -> u64 {
        let id = self.hooks.len() as u64 + 1;
        let secret = self.secret();
        self.hooks.insert(
            0,
            Hook {
                workspace,
                id,
                secret,
                is_hidden: false,
                repository: None,
                is_heard: false,
            },
        );
        id
    }

    pub fn hook(&mut self, id: u64) -> &mut Hook {
        let mut all = self.hooks.iter_mut();
        all.find(|it| it.id == id).expect("a hook")
    }

    /// As when GitHub says hello or something was pushed.
    pub fn hear_github(&mut self, id: u64, repository: Option<&str>) {
        let hook = self.hook(id);
        hook.is_heard = true;
        hook.repository = repository.map(Into::into);
    }

    pub fn list_hooks(&self, workspace: u64) -> Value {
        let own = self.hooks.iter().filter(|it| it.workspace == workspace);
        let all = own.map(|hook| {
            let mut told = json!({ "id": hook.id, "by": 1, "at": NOW });
            if hook.is_heard {
                told["heard_at"] = json!(NOW);
            }
            if !hook.is_hidden {
                told["channel"] = json!(GENERAL);
                let url = format!("{ADDRESS}{workspace}/{}/kunci", hook.id);
                told["setup"] = json!({ "url": url, "secret": hook.secret });
                if let Some(repository) = &hook.repository {
                    told["repository"] = json!(repository);
                }
            }
            told
        });
        json!({ "hooks": all.collect::<Vec<_>>() })
    }

    pub(super) fn answer_hook(
        &mut self,
        workspace: u64,
        me: u64,
        rest: &[&str],
        body: &Value,
    ) -> Answer {
        let of_me = usize::try_from(me - 1).expect("small");
        let access = &self.companies[&workspace].members[of_me]["access"];
        if !matches!(access.as_str(), Some("owner" | "admin")) {
            return refused(404, "unavailable");
        }
        let gone = || refused(404, "unavailable");
        match rest {
            [] if body.is_null() => {}
            [] if body["channel"] != json!(GENERAL) => {
                return (200, json!({ "result": "no_channel" }));
            }
            [] if self.hooks.len() == limits::HOOKS => return (200, json!({ "result": "full" })),
            [] => {
                let id = self.add_hook(workspace);
                let mut made = self.list_hooks(workspace);
                (made["result"], made["id"]) = (json!("made"), json!(id));
                return (200, made);
            }
            [id, what] => {
                let id: u64 = id.parse().expect("an ID");
                let known = self.hooks.iter().position(|it| it.id == id);
                match (*what, known) {
                    ("renew", Some(ix)) if !self.hooks[ix].is_hidden => {
                        let secret = self.secret();
                        let hook = &mut self.hooks[ix];
                        (hook.secret, hook.is_heard) = (secret, false);
                    }
                    ("remove", Some(ix)) => _ = self.hooks.remove(ix),
                    ("remove", None) => {}
                    _ => return gone(),
                }
            }
            _ => return gone(),
        }
        (200, self.list_hooks(workspace))
    }
}
