//! Asks the server what somebody looks for. The questions stand in the
//! workspace, and so does whatever comes back.

use std::{collections::HashMap, time::Duration};

use gpui_kit::{Context, Task};
use inupm_domain::{Findings, Question, WorkspaceId, sync::Replica};
use inupm_protocol::search;

use super::{Failure, Phase, Remote};

/// After the last key.
const SETTLE: Duration = Duration::from_millis(200);
/// How often a question that failed is asked before that is said.
const TRIES: u32 = 3;
const AGAIN: Duration = Duration::from_millis(500);

/// A question of one workspace. Every workspace counts its own, and so does the
/// next account in the same one.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Asked {
    era: u64,
    workspace: WorkspaceId,
    number: u32,
}

/// Every question that is on its way. Another one in its place ends it.
#[derive(Default)]
pub struct Finding(HashMap<Asked, Task<()>>);

impl Remote {
    pub(super) fn look_for(&mut self, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let (workspace, era) = (data.id(), self.era);
        let questions = data.questions().into_iter().map(|(number, question)| {
            let asked = Asked {
                era,
                workspace,
                number,
            };
            (asked, question)
        });
        let questions: Vec<_> = questions.collect();
        let asking = &mut self.finding.0;
        asking.retain(|asked, _| questions.iter().any(|(it, _)| it == asked));
        if !matches!(self.phase, Phase::Live(_)) {
            return;
        }
        for (asked, question) in questions {
            let asking = self.finding.0.entry(asked);
            asking.or_insert_with(|| Self::ask_question(asked, question, cx));
        }
    }

    fn ask_question(asked: Asked, question: Question, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            // What follows the first page was not typed.
            let is_first = match &question {
                Question::Messages(it) => it.before.is_none(),
                Question::Files(it) => it.before.is_none(),
            };
            if is_first {
                cx.background_executor().timer(SETTLE).await;
            }
            let mut findings = None;
            for _ in 0..TRIES {
                let answer = match &question {
                    Question::Messages(words) => {
                        let answer = this.update(cx, |this, _| {
                            let path = search::search_messages(this.open_id(asked)?);
                            Some(this.asker.post(&path, this.session, words))
                        });
                        let Ok(Some(answer)) = answer else {
                            return;
                        };
                        answer.await.map(Findings::Messages)
                    }
                    Question::Files(words) => {
                        let answer = this.update(cx, |this, _| {
                            let path = search::search_files(this.open_id(asked)?);
                            Some(this.asker.post(&path, this.session, words))
                        });
                        let Ok(Some(answer)) = answer else {
                            return;
                        };
                        answer.await.map(Findings::Files)
                    }
                };
                let wait = match answer {
                    Ok(found) => {
                        findings = Some(found);
                        break;
                    }
                    Err(Failure::TooMany(wait)) => Duration::from_secs(wait.clamp(1, 10).into()),
                    Err(Failure::Failing) => AGAIN,
                    Err(_) => break,
                };
                cx.background_executor().timer(wait).await;
            }
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                if this.open_id(asked).is_none() {
                    return;
                }
                this.workspace.update(cx, |data, cx| {
                    if data.id() == asked.workspace && data.hear_findings(asked.number, findings) {
                        cx.notify();
                    }
                });
            });
        })
    }

    /// The workspace on the server, as long as the one that asked is open.
    fn open_id(&self, asked: Asked) -> Option<inupm_protocol::WorkspaceId> {
        let open = self.replica.as_ref().filter(|_| self.era == asked.era);
        let open = open.filter(|it| it.workspace() == asked.workspace);
        open.map(Replica::id_on_server)
    }
}
