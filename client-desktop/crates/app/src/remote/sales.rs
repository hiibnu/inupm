//! The deals and contacts of the open workspace, for whoever sees them. They stay
//! here and never go into the workspace, which is written to the disk.

use gpui_kit::{Context, Task};
use inupm_domain::{Capability, WorkspaceId, real_time};
use inupm_protocol::{
    self as wire, ContactFacts, ContactId, ContentId, DealFacts, DealId, DeleteContact, DeleteDeal,
    IdMint, MemberId, Sales, SalesContact, SalesContacts, SaveContact, SaveDeal, SetSalesPerson,
    sales,
};
use serde::{Serialize, de::DeserializeOwned};

use super::{Failure, Phase, Remote, Stop, line::dice};

/// The last answer, and how many questions there were. An answer that was
/// overtaken by a later one says nothing any more.
#[derive(Default)]
pub struct Heard<T> {
    told: Option<(WorkspaceId, T)>,
    latest: u64,
    next: u64,
}

impl<T> Heard<T> {
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

/// An answer that is kept until a newer one comes.
trait Told: PartialEq + DeserializeOwned + Send + 'static {
    fn heard(remote: &mut Remote) -> &mut Heard<Self>;
}

impl Told for Sales {
    fn heard(remote: &mut Remote) -> &mut Heard<Self> {
        &mut remote.sales
    }
}

impl Told for SalesContacts {
    fn heard(remote: &mut Remote) -> &mut Heard<Self> {
        &mut remote.contacts
    }
}

/// An ID for a deal or a contact that is about to be written down. Saving it again
/// under the same one makes no second one.
pub fn new_in_sales<T: From<ContentId>>() -> T {
    let mut mint = IdMint::default();
    mint.next(real_time(), u64::from(dice())).into()
}

impl Remote {
    /// `None` until the server told them.
    pub fn sales(&self, of: WorkspaceId) -> Option<&Sales> {
        let told = self.sales.told.as_ref();
        told.filter(|(whose, _)| *whose == of).map(|(_, it)| it)
    }

    /// By name. Nothing until the server told them.
    pub fn sales_contacts(&self, of: WorkspaceId) -> Option<&[SalesContact]> {
        let told = self.contacts.told.as_ref();
        let told = told.filter(|(whose, _)| *whose == of);
        told.map(|(_, it)| it.contacts.as_slice())
    }

    fn may_hold_sales(&self, of: WorkspaceId, cx: &Context<Self>) -> bool {
        let data = self.workspace.read(cx);
        data.id() == of
            && data.sees_sales()
            && !matches!(self.phase, Phase::Stopped(Stop::Unavailable))
    }

    /// Call after every change of the workspace.
    pub(super) fn drop_sales_out_of_reach(&mut self, cx: &Context<Self>) {
        let deals = self.sales.told.as_ref().map(|it| it.0);
        let contacts = self.contacts.told.as_ref().map(|it| it.0);
        let mut held = deals.into_iter().chain(contacts);
        if held.any(|of| !self.may_hold_sales(of, cx)) {
            self.sales.told = None;
            self.contacts.told = None;
        }
    }

    fn hear_sales<T: Told>(
        &mut self,
        of: wire::WorkspaceId,
        number: u64,
        told: T,
        cx: &mut Context<Self>,
    ) {
        if !self.may_hold_sales(of.into(), cx) {
            return;
        }
        let heard = T::heard(self);
        if number <= heard.latest {
            return;
        }
        heard.latest = number;
        let told = Some((of.into(), told));
        if heard.told != told {
            heard.told = told;
            cx.notify();
        }
    }

    /// Asks for the deals, and for the contacts if the server has any.
    pub fn ask_sales(&mut self, cx: &mut Context<Self>) -> Task<Result<(), Failure>> {
        let Some(open) = self.open_on_server() else {
            return Task::ready(Err(Failure::Unavailable));
        };
        let number = self.sales.number();
        let asked = self.get::<Sales>(&sales::sales(open), cx);
        let has_contacts = self.workspace.read(cx).offers(Capability::SalesContacts);
        let contacts = has_contacts.then(|| {
            let number = self.contacts.number();
            let asked = self.get::<SalesContacts>(&sales::contacts(open), cx);
            (number, asked)
        });
        cx.spawn(async move |this, cx| {
            let told = asked.await?;
            // Nobody writes a deal down before its contacts are known. Otherwise
            // whoever is typed would become a second contact.
            if let Some((number, asked)) = contacts {
                let told = asked.await?;
                // An error means that the application ends.
                _ = this.update(cx, |this, cx| this.hear_sales(open, number, told, cx));
            }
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
        self.change_sales::<Sales>(of, |it| sales::deal(it, id), &wanted, cx)
    }

    /// Writes down whom to speak to first, if they are new. If only that goes
    /// through, the next try finds them.
    pub fn save_deal_and_contact(
        &mut self,
        of: WorkspaceId,
        id: DealId,
        to: DealFacts,
        from: Option<DealFacts>,
        contact: Option<(ContactId, ContactFacts)>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let Some((person, facts)) = contact else {
            return self.save_deal(of, id, to, from, cx);
        };
        let first = self.save_contact(of, person, facts, None, cx);
        cx.spawn(async move |this, cx| {
            first.await?;
            let then = this.update(cx, |this, cx| this.save_deal(of, id, to, from, cx));
            // An error means that the application ends.
            then.map_err(|_| Failure::Unavailable)?.await
        })
    }

    /// Without `from` the contact is new, or comes back after it was deleted.
    pub fn save_contact(
        &mut self,
        of: WorkspaceId,
        id: ContactId,
        to: ContactFacts,
        from: Option<ContactFacts>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let wanted = SaveContact { to, from };
        self.change_sales::<SalesContacts>(of, |it| sales::contact(it, id), &wanted, cx)
    }

    pub fn delete_contact(
        &mut self,
        of: WorkspaceId,
        id: ContactId,
        from: ContactFacts,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let wanted = DeleteContact { from };
        self.change_sales::<SalesContacts>(of, |it| sales::contact_delete(it, id), &wanted, cx)
    }

    pub fn delete_deal(
        &mut self,
        of: WorkspaceId,
        id: DealId,
        from: DealFacts,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), Failure>> {
        let wanted = DeleteDeal { from };
        self.change_sales::<Sales>(of, |it| sales::deal_delete(it, id), &wanted, cx)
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
        self.change_sales::<Sales>(of, sales::sales_people, &to, cx)
    }

    /// `of` is the workspace that somebody saw when they asked for it. Another
    /// one may be open by now.
    fn change_sales<T: Told>(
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
        let asked = self.post::<T>(&path(open), body, cx);
        cx.spawn(async move |this, cx| {
            let told = asked.await?;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                // Counts more than a question that was asked meanwhile, which
                // may have been answered before the change.
                let number = T::heard(this).number();
                this.hear_sales(open, number, told, cx);
            });
            Ok(())
        })
    }
}
