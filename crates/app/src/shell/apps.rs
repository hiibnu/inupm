//! Adding apps to channels and trying them.

use std::rc::Rc;

use gpui_kit::{
    AppContext, ClipboardItem, Context, Entity, SharedString, Styled, Window,
    component::{ActiveTheme, WindowExt, button::Button},
};
use inupm_domain::{AppId, Service};
use inupm_tasks::offer_setup_undo;
use inupm_ui::{notice, text, text_with};

use super::{Place, Shell, conversations::Form};
use crate::{
    apps::{AppForm, AppsEvent, AppsView, SampleForm},
    automation::chat_name,
};

/// Identify the notifications of this file.
struct Copied;
struct Posted;

impl Shell {
    /// The page of apps, once it was visited.
    pub fn apps(&self) -> Option<&Entity<AppsView>> {
        self.manage.apps.as_ref()
    }

    pub fn open_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Place::Apps, window, cx);
    }

    pub(super) fn ensure_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.manage.apps.is_some() {
            return;
        }
        let page = cx.new(|cx| AppsView::new(self.workspace.clone(), cx));
        self.subscriptions.push(
            cx.subscribe_in(&page, window, |this, _, event, window, cx| match *event {
                AppsEvent::Add(service) => this.open_app_form(service, None, window, cx),
                AppsEvent::Edit(id) => {
                    let service = this.workspace.read(cx).app(id).map(|app| app.service);
                    if let Some(service) = service {
                        this.open_app_form(service, Some(id), window, cx);
                    }
                }
                AppsEvent::Remove(id) => this.remove_app(id, window, cx),
                AppsEvent::Try(id) => this.try_app(id, window, cx),
                AppsEvent::CopyAddress(id) => this.copy_address(id, window, cx),
            }),
        );
        self.manage.apps = Some(page);
    }

    fn open_app_form(
        &mut self,
        service: Service,
        id: Option<AppId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let app = id.and_then(|id| workspace.read(cx).app(id).cloned());
        let form = cx.new(|cx| AppForm::new(workspace.clone(), service, app.as_ref(), window, cx));
        let field = form.clone();
        let [title, confirm, done] = if id.is_some() {
            ["app.edit_title", "goal.save", "app.saved"]
        } else {
            ["app.add_title", "app.add", "app.is_added"]
        };
        Form {
            title: text(title),
            confirm,
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let draft = form.read(cx).draft(cx);
                let saved = workspace.update(cx, |workspace, cx| {
                    cx.notify();
                    match id {
                        Some(id) => workspace.edit_app(id, &draft),
                        None => workspace.add_app(&draft).map(|(_, change)| Some(change)),
                    }
                });
                match saved {
                    Ok(change) => {
                        let changes = change.into_iter().collect();
                        offer_setup_undo(&workspace, text(done), changes, window, cx);
                        true
                    }
                    Err(problem) => {
                        form.update(cx, |form, cx| form.refuse(problem, window, cx));
                        false
                    }
                }
            }),
        }
        .open(window, cx);
    }

    fn remove_app(&mut self, id: AppId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let name = data.app(id).map_or_default(|app| app.name.to_string());
        let change = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.remove_app(id)
        });
        let words = text_with("app.removed", "name", &name);
        let changes = change.into_iter().collect();
        offer_setup_undo(&self.workspace, words, changes, window, cx);
        self.focus_main(window, cx);
    }

    fn copy_address(&mut self, id: AppId, window: &mut Window, cx: &mut Context<Self>) {
        let address = self.workspace.read(cx).app_address(id);
        cx.write_to_clipboard(ClipboardItem::new_string(address));
        let done = notice(|| text("app.address_copied"))
            .id1::<Copied>("address")
            .autohide(true);
        window.push_notification(done, cx);
    }

    /// Asks what the app should post, and posts it.
    fn try_app(&mut self, id: AppId, window: &mut Window, cx: &mut Context<Self>) {
        let data = self.workspace.read(cx);
        let Some(app) = data.app(id) else {
            return;
        };
        let service = app.service;
        let address = (service == Service::Webhook).then(|| data.app_address(id));
        let title = text_with("app.try_title", "place", &chat_name(app.chat, data));
        let form =
            cx.new(|cx| SampleForm::new(service, address.map(SharedString::from), window, cx));
        let (field, shell) = (form.clone(), cx.weak_entity());
        Form {
            title,
            confirm: "app.send",
            body: form.clone().into(),
            focus: Box::new(move |window, cx| {
                field.update(cx, |form, cx| form.focus(window, cx));
            }),
            submit: Rc::new(move |window, cx| {
                let body = form.update(cx, |form, cx| form.body(window, cx));
                let Some(body) = body else {
                    return false;
                };
                // An error means the window closed.
                _ = shell.update(cx, |shell, cx| shell.post_sample(id, &body, window, cx));
                true
            }),
        }
        .open(window, cx);
    }

    fn post_sample(&mut self, id: AppId, body: &str, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.workspace.update(cx, |workspace, cx| {
            cx.notify();
            workspace.post_as_app(id, body)
        });
        let Some(path) = path else {
            let sorry = notice(|| text("app.closed")).autohide(true);
            window.push_notification(sorry, cx);
            return;
        };
        let place = chat_name(path.chat, self.workspace.read(cx));
        let shell = cx.weak_entity();
        let visit = notice(move || text_with("app.posted", "place", &place))
            .id1::<Posted>(("posted", path.id.0))
            .action(move |_, _, cx| {
                let shell = shell.clone();
                Button::new("visit-post")
                    .outline()
                    .border_color(cx.theme().border)
                    .label(text("app.show"))
                    .on_click(cx.listener(move |note, _, window, cx| {
                        // An error means the window closed.
                        _ = shell.update(cx, |shell, cx| shell.go_to_path(path, window, cx));
                        note.dismiss(window, cx);
                    }))
            })
            .autohide(true);
        window.push_notification(visit, cx);
    }
}
