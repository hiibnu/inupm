//! The deals of the open workspace, for whoever sees them. They stay here and
//! never go into the workspace, which is written to the disk.

use gpui_kit::{Context, Task};
use inupm_domain::{WorkspaceId, real_time};
use inupm_protocol::{
    self as wire, DealFacts, DealId, DeleteDeal, IdMint, MemberId, Sales, SaveDeal, SetSalesPerson,
    sales,
};
use serde::Serialize;

use super::{Failure, Phase, Remote, Stop, line::dice};

/// The last answer, and how many questions there were. An answer that was
/// overtaken by a later one says nothing any more.
#[derive(Default)]
pub struct Heard {
    told: Option<(WorkspaceId, Sales)>,
    latest: u64,
    next: u64,
}

impl Heard {
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

/// An ID for a deal that is about to be written down. Saving it again under the
/// same one makes no second deal.
pub fn new_deal() -> DealId {
    let mut mint = IdMint::default();
    mint.next(real_time(), u64::from(dice())).into()
}

impl Remote {
    /// `None` until the server told them.
    pub fn sales(&self, of: WorkspaceId) -> Option<&Sales> {
        let told = self.sales.told.as_ref();
        told.filter(|(whose, _)| *whose == of).map(|(_, it)| it)
    }

    fn may_hold_sales(&self, of: WorkspaceId, cx: &Context<Self>) -> bool {
        let data = self.workspace.read(cx);
        data.id() == of
            && data.sees_sales()
            && !matches!(self.phase, Phase::Stopped(Stop::Unavailable))
    }

    /// Call after every change of the workspace.
    pub(super) fn drop_sales_out_of_reach(&mut self, cx: &Context<Self>) {
        let whose = self.sales.told.as_ref().map(|it| it.0);
        if whose.is_some_and(|of| !self.may_hold_sales(of, cx)) {
            self.sales.told = None;
        }
    }

    fn hear_sales(
        &mut self,
        of: wire::WorkspaceId,
        number: u64,
        told: Sales,
        cx: &mut Context<Self>,
    ) {
        if number <= self.sales.latest || !self.may_hold_sales(of.into(), cx) {
            return;
        }
        self.sales.latest = number;
        let told = Some((of.into(), told));
        if self.sales.told != told {
            self.sales.told = told;
            cx.notify();
        }
    }

    pub fn ask_sales(&mut self, cx: &mut Context<Self>) -> Task<Result<(), Failure>> {
        let Some(open) = self.open_on_server() else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let number = self.sales.number();
        let asked = self.get::<Sales>(&sales::sales(open), cx);
        cx.spawn(async move |this, cx| {
            let told = asked.await?;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| this.hear_sales(open, number, told, cx));
            Ok(())
        })
    }

    /// Without `from` the deal is new, or comes back after it was deleted.
    pub fn save_deal(
        &mut self,
        of: WorkspaceId,
        id: DealId,
        to: DealFacts,
        from: Option<DealFacts>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let wanted = SaveDeal { to, from };
        self.change_sales(of, |it| sales::deal(it, id), &wanted, cx)
    }

    pub fn delete_deal(
        &mut self,
        of: WorkspaceId,
        id: DealId,
        from: DealFacts,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let wanted = DeleteDeal { from };
        self.change_sales(of, |it| sales::deal_delete(it, id), &wanted, cx)
    }

    /// Lets somebody see the deals, or no longer.
    pub fn set_sales_person(
        &mut self,
        of: WorkspaceId,
        member: MemberId,
        is_in: bool,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let to = SetSalesPerson { member, is_in };
        self.change_sales(of, sales::sales_people, &to, cx)
    }

    /// `of` is the workspace that somebody saw when they asked for it. Another
    /// one may be open by now.
    fn change_sales(
        &mut self,
        of: WorkspaceId,
        path: impl FnOnce(wire::WorkspaceId) -> String,
        body: &(impl Serialize + 'static),
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let open = self.open_on_server();
        let Some(open) = open.filter(|it| WorkspaceId::from(*it) == of) else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let asked = self.post::<Sales>(&path(open), body, cx);
        cx.spawn(async move |this, cx| {
            let told = asked.await?;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                // Counts more than a question that was asked meanwhile, which
                // may have been answered before the change.
                let number = this.sales.number();
                this.hear_sales(open, number, told, cx);
            });
            Ok(())
        })
    }
}
