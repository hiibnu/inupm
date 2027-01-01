//! What people did to run the open workspace, which only managers see. It is in
//! memory only.

use gpui_kit::{Context, Task};
use inupm_domain::sync::Replica;
use inupm_protocol::{AuditId, AuditPage, audit};

use super::{Failure, Remote};

impl Remote {
    /// Asks for the newest entries, or for those before another one. They go
    /// into the workspace.
    pub fn ask_audit(
        &self,
        before: Option<AuditId>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let Some(open) = self.replica.as_ref().map(Replica::id_on_server) else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let era = self.era;
        let asked = self.get::<AuditPage>(&audit::audit(open, before), cx);
        cx.spawn(async move |this, cx| {
            let page = asked.await?;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                let now = this.replica.as_ref().map(Replica::id_on_server);
                if (now, this.era) == (Some(open), era) {
                    // Only whoever asked shows it, so nobody else has to hear.
                    this.workspace
                        .update(cx, |data, _| data.take_audit(before, &page));
                }
            });
            Ok(())
        })
    }
}
