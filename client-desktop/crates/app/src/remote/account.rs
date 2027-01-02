//! Who is signed in: getting in, what the next start needs to know, and signing
//! out, which takes everything of the account off this computer.

use std::{collections::BTreeMap, sync::Arc};

use gpui_kit::{App, Context, Task};
use inupm_domain::{
    Found, GoogleProblem, Invitation, InviteId, SignInProblem, Workspace, sync::Replica,
};
use inupm_protocol::{
    self as wire, AccountInfo, CodeCheck, CodeOutcome, CodeRequest, CodeSent, Done, GoogleFinish,
    GoogleOutcome, GoogleReturnProblem, GoogleStart, GoogleStarted, Membership, ReturnTag, Secret,
    SessionInfo, SignedIn, Ways, WorkspaceId, sign_in,
};
use inupm_ui::{Locale, Preferences, text};
use serde::{Deserialize, Serialize};

use super::{
    Failure, Phase, Remote, RemoteEvent, Reply, Sending, Stop,
    attendance::Attended,
    hooks::Hooks,
    invites::Asked,
    keys::Keys,
    line::{dice, is_same},
    loopback::{Loopback, Returned, browse},
    mailbox::mailbox,
    pause::Pauses,
    places::info,
    sales::Heard,
};
use crate::{APP_NAME, store};

/// What the next start needs before there is a network. Never a session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    server: String,
    email: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    memberships: Vec<Membership>,
    /// The workspace that was open last.
    #[serde(default)]
    last: Option<WorkspaceId>,
    /// Someone signed out, and not everything of that happened yet.
    #[serde(default)]
    pub is_leaving: bool,
}

/// Whoever was let in, and what they can open.
#[derive(Clone, Debug)]
pub struct Inside {
    pub who: AccountInfo,
    pub found: Found,
}

/// What would be gone with the copies: the name of a workspace, and how many
/// changes and drafts in it never left this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loss {
    pub workspace: Arc<str>,
    pub count: usize,
}

impl Account {
    pub fn read(server: &str, cx: &App) -> Option<Self> {
        let bytes = store::read_account(cx)?;
        let account = serde_json::from_slice::<Self>(&bytes);
        let account = account.map_err(|_| {
            // The message of the error could quote an address.
            eprintln!("{APP_NAME}: the kept account cannot be read");
        });
        account.ok().filter(|it| it.server == server)
    }

    pub fn email(&self) -> &str {
        &self.email
    }

    pub fn know(&mut self, memberships: Vec<Membership>) {
        self.memberships = memberships;
    }

    pub fn last_open(&self) -> Option<&Membership> {
        let last = self
            .memberships
            .iter()
            .find(|it| Some(it.workspace) == self.last);
        last.or(match &self.memberships[..] {
            [only] => Some(only),
            _ => None,
        })
    }
}

fn found(memberships: &[Membership], invitations: &[wire::Invitation], is_closed: bool) -> Found {
    let workspaces = memberships.iter().map(info);
    let invitations = invitations.iter().filter_map(|it| it.id.map(|id| (id, it)));
    Found {
        workspaces: workspaces.collect(),
        invitations: invitations
            .map(|(id, it)| read_invitation(id.into(), it))
            .collect(),
        is_closed,
    }
}

pub(super) fn read_invitation(id: InviteId, of: &wire::Invitation) -> Invitation {
    Invitation {
        id,
        workspace: of.workspace.as_str().into(),
        people: of.people as usize,
        by: of.by.as_str().into(),
        access: of.access.into(),
        channel: of.channel.as_deref().map(Into::into),
    }
}

pub fn language(cx: &App) -> wire::Language {
    match Preferences::get(cx).locale {
        Locale::Indonesian => wire::Language::Id,
        Locale::English => wire::Language::En,
    }
}

fn sign_in_problem(failure: Failure) -> SignInProblem {
    match failure {
        Failure::Unreachable => SignInProblem::Offline,
        Failure::TooMany(wait) => SignInProblem::TooMany { wait },
        Failure::Outdated => SignInProblem::Outdated,
        Failure::Malformed => SignInProblem::NotAnAddress,
        Failure::SignedOut
        | Failure::Unavailable
        | Failure::Changed
        | Failure::NoRoom
        | Failure::Failing => SignInProblem::Failing,
    }
}

fn google_problem(failure: Failure) -> GoogleProblem {
    match failure {
        Failure::Unreachable => GoogleProblem::Offline,
        Failure::TooMany(wait) => GoogleProblem::TooMany { wait },
        Failure::Outdated => GoogleProblem::Outdated,
        _ => GoogleProblem::Failing,
    }
}

fn google_outcome(answer: Result<GoogleOutcome, Failure>) -> Result<SignedIn, GoogleProblem> {
    match answer.map_err(google_problem)? {
        GoogleOutcome::SignedIn(signed) => Ok(signed),
        GoogleOutcome::Failed => Err(GoogleProblem::Failed),
    }
}

pub fn random_secret() -> Option<Secret> {
    let mut random = [0; 32];
    getrandom::fill(&mut random).ok()?;
    Some(Secret::from_bytes(random))
}

/// Only what a browser may be sent to: over the network nothing in the open.
fn may_open(url: &str) -> bool {
    let Ok(url) = url.parse::<tungstenite::http::Uri>() else {
        return false;
    };
    match (url.scheme_str(), url.host()) {
        (Some("https"), Some(_)) => true,
        (Some("http"), Some(host)) => {
            cfg!(debug_assertions) && matches!(host, "127.0.0.1" | "localhost" | "[::1]")
        }
        _ => false,
    }
}

impl Remote {
    // The start

    /// Goes on where the last run ended.
    pub(super) fn begin_with(&mut self, account: Option<Account>, cx: &mut Context<Self>) {
        if self.session.is_some() {
            self.connect(cx);
            return;
        }
        if let Some(account) = &account {
            self.memberships.clone_from(&account.memberships);
        }
        let is_leaving = account.as_ref().is_some_and(|it| it.is_leaving);
        self.account = account;
        if is_leaving {
            self.finish_leaving(cx);
            return;
        }
        let reading = self.keys.read();
        self.run_errand(cx, async move |this, cx| {
            let keys = reading.await;
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| match keys {
                Ok(keys) => this.take_keys(keys, cx),
                Err(_) if this.account.is_some() && this.session.is_none() => {
                    this.phase = Phase::Stopped(Stop::SignedOut);
                    this.notice(cx);
                    cx.notify();
                    cx.emit(RemoteEvent::SessionUnread);
                }
                Err(_) => {}
            });
        });
        self.load_others(cx);
    }

    fn take_keys(&mut self, mut keys: Keys, cx: &mut Context<Self>) {
        if self.leaving.is_some() {
            // Signing out reads them itself.
            return;
        }
        if let Some(kept) = &self.kept {
            // Someone signed in before this was read.
            keys.ended.extend(&kept.ended);
            keys.ended.extend(keys.session);
            keys.session = kept.session;
            self.kept = Some(keys);
            self.keep_keys(cx);
            self.end_sessions(cx);
            return;
        }
        if self.account.is_none()
            && let Some(lost) = keys.session.take()
        {
            // Nobody knows whose it was.
            keys.ended.push(lost);
        }
        self.session = keys.session;
        self.kept = Some(keys);
        self.end_sessions(cx);
        if self.session.is_some() {
            self.connect(cx);
        } else if self.account.is_some() {
            self.stop(Stop::SignedOut, cx);
        }
    }

    /// Changes in workspaces that are not open go out too.
    fn load_others(&mut self, cx: &mut Context<Self>) {
        if self.account.is_none() {
            return;
        }
        let (reading, era) = (store::read_copies(self.address.server(), cx), self.era);
        self.run_errand(cx, async move |this, cx| {
            let copies = reading.await;
            // An error means that the application ends.
            _ = this.update(cx, |this, _| {
                if this.era != era {
                    return;
                }
                for copy in copies {
                    let mut known = this.replica.iter().chain(&this.others);
                    if copy.unsent_changes() > 0 && !known.any(|it| is_same(it, &copy)) {
                        this.others.push(copy);
                    }
                }
                this.send_next();
            });
        });
    }

    /// The server said what the session may open.
    pub(super) fn learn_account(&mut self, session: SessionInfo, cx: &mut Context<Self>) {
        if !self.is_of_account(&session) {
            // Signing in stopped between its two files, so the session is that
            // of whoever was here before or came after.
            let kept = self.kept.get_or_insert_default();
            kept.ended.extend(kept.session.take());
            self.session = None;
            self.keep_keys(cx);
            self.end_sessions(cx);
            self.stop(Stop::SignedOut, cx);
            return;
        }
        self.is_known = true;
        self.take_session(&session, cx);
        self.invitations = session.invitations;
        match &self.replica {
            Some(replica) if self.is_member(replica) => self.go_on(cx),
            // It stays readable, because it may hold what was not sent.
            Some(_) => self.stop(Stop::Unavailable, cx),
            None => self.open_last(cx),
        }
    }

    /// An address never changes, so another one is another account.
    fn is_of_account(&self, session: &SessionInfo) -> bool {
        let known = self.account.as_ref().zip(session.account.as_ref());
        known.is_none_or(|(account, info)| account.email == info.email)
    }

    fn open_last(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Idle;
        let last = self.account.as_ref().and_then(Account::last_open);
        let Some(last) = last.map(|it| it.workspace) else {
            cx.emit(RemoteEvent::Choose);
            return;
        };
        let (opened, era) = (self.enter(last.into(), cx), self.era);
        self.run_errand(cx, async move |this, cx| {
            let opened = match opened {
                Reply::Now(opened) => opened,
                Reply::Later(opened) => opened.await,
            };
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| match opened {
                Err(_) if this.era == era && this.stopped().is_none() && this.replica.is_none() => {
                    this.is_known = false;
                    this.pause(cx);
                }
                _ => {}
            });
        });
    }

    fn take_session(&mut self, session: &SessionInfo, cx: &mut Context<Self>) {
        self.memberships.clone_from(&session.memberships);
        self.is_closed = session.is_closed;
        self.name_device(cx);
        self.change_account(cx, |account| {
            account.memberships.clone_from(&session.memberships);
            if let Some(info) = &session.account {
                account.name.clone_from(&info.name);
            }
        });
    }

    /// Changes what the next start will know, on the disk as well.
    pub(super) fn change_account(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Account),
    ) {
        let Some(account) = &mut self.account else {
            return;
        };
        let before = account.clone();
        change(account);
        if *account != before {
            self.keep_account(cx);
        }
    }

    fn keep_account(&self, cx: &mut Context<Self>) {
        let bytes = self.account.as_ref().map(serde_json::to_vec);
        // Nothing in it can fail to become JSON.
        let bytes = bytes.and_then(Result::ok);
        if let Err(error) = store::write_account(bytes.as_deref(), cx) {
            store::report(&error, cx);
        }
    }

    pub(super) fn remember_open(&mut self, cx: &mut Context<Self>) {
        let open = self.replica.as_ref().map(Replica::id_on_server);
        self.change_account(cx, |account| account.last = open);
    }

    pub(super) fn is_member(&self, replica: &Replica) -> bool {
        let mut all = self.memberships.iter();
        all.any(|it| replica.is_of(it.workspace, it.member))
    }

    fn keep_keys(&mut self, cx: &mut Context<Self>) {
        let Some(keys) = &self.kept else {
            return;
        };
        let writing = self.keys.write(keys.clone());
        self.run_errand(cx, async move |this, cx| {
            if writing.await.is_err() {
                // An error means that the application ends.
                _ = this.update(cx, |_, cx| cx.emit(RemoteEvent::SessionUnsaved));
            }
        });
    }

    // Getting in

    pub fn offers_google(&self) -> bool {
        self.ways.is_some_and(|it| it.google)
    }

    /// Asks until the server says how it lets people in. The view that shows
    /// them holds the task.
    pub fn ask_ways(&self, cx: &mut Context<Self>) -> Task<()> {
        if self.ways.is_some() {
            return Task::ready(());
        }
        cx.spawn(async move |this, cx| {
            let mut pauses = Pauses::default();
            loop {
                let asked = this.update(cx, |this, _| this.asker.get(sign_in::WAYS, None));
                let Ok(asked) = asked else {
                    return;
                };
                let answer: Result<Ways, Failure> = asked.await;
                if let Ok(ways) = answer {
                    // An error means that the application ends.
                    _ = this.update(cx, |this, cx| {
                        this.ways = Some(ways);
                        cx.notify();
                    });
                    return;
                }
                cx.background_executor().timer(pauses.next(dice())).await;
            }
        })
    }

    pub fn send_code(
        &self,
        email: String,
        again: Option<Secret>,
        cx: &mut App,
    ) -> Task<Result<Secret, SignInProblem>> {
        let request = CodeRequest {
            email,
            language: language(cx),
            again,
        };
        let asked = self.asker.post(sign_in::CODE, None, &request);
        cx.spawn(async move |_| {
            let answer: Result<CodeSent, Failure> = asked.await;
            answer.map(|it| it.attempt).map_err(sign_in_problem)
        })
    }

    pub fn check_code(
        &mut self,
        check: &CodeCheck,
        cx: &mut Context<Self>,
    ) -> Task<Result<Inside, SignInProblem>> {
        let asked = self.asker.post(sign_in::CODE_CHECK, None, check);
        let asked = cx.spawn(async move |_, _| asked.await);
        let proof = self.prove(cx, asked, |answer| {
            match answer.map_err(|failure| match failure {
                // The address was good enough for a code.
                Failure::Malformed => SignInProblem::Failing,
                other => sign_in_problem(other),
            })? {
                CodeOutcome::SignedIn(signed) => Ok(signed),
                CodeOutcome::Wrong { left } => Err(SignInProblem::Wrong { left }),
                CodeOutcome::Expired => Err(SignInProblem::Expired),
                CodeOutcome::Void => Err(SignInProblem::Void),
                CodeOutcome::Unknown => Err(SignInProblem::Outdated),
            }
        });
        cx.spawn(async move |_, _| proof.await.unwrap_or(Err(SignInProblem::Failing)))
    }

    /// Asks a question that may be answered with a session. The answer is read
    /// even if nobody waits for it any more, so that no session stays behind.
    fn prove<T: 'static, P: 'static>(
        &mut self,
        cx: &mut Context<Self>,
        asked: Task<Result<T, Failure>>,
        judge: fn(Result<T, Failure>) -> Result<SignedIn, P>,
    ) -> impl Future<Output = Option<Result<Inside, P>>> + use<T, P> {
        let (tell, mut heard) = mailbox(1);
        self.run_errand(cx, async move |this, cx| {
            let proof = judge(asked.await);
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                match proof {
                    // Someone else may have proved who they are since.
                    Ok(signed) if !tell.is_heard() => this.end_session(signed.token, cx),
                    proof => {
                        let proof = proof.map(|signed| this.hold_proof(signed, cx));
                        if !tell.send(proof) {
                            this.drop_proof(cx);
                        }
                    }
                }
            });
        });
        async move { heard.next().await }
    }

    fn hold_proof(&mut self, signed: SignedIn, cx: &mut Context<Self>) -> Inside {
        self.drop_proof(cx);
        let session = &signed.session;
        let inside = Inside {
            who: session.account.clone().unwrap_or_else(|| AccountInfo {
                email: String::new(),
                name: None,
            }),
            found: found(
                &session.memberships,
                &session.invitations,
                session.is_closed,
            ),
        };
        self.proved = Some(signed);
        inside
    }

    /// Nobody goes on with what was proved, so the session ends.
    pub fn drop_proof(&mut self, cx: &mut Context<Self>) {
        if let Some(signed) = self.proved.take() {
            self.end_session(signed.token, cx);
        }
    }

    /// What goes away if this account takes the place of the one before.
    pub fn proof_costs(&mut self, cx: &mut Context<Self>) -> Vec<Loss> {
        if self.is_proof_of_same() {
            return Vec::new();
        }
        self.losses(cx)
    }

    fn is_proof_of_same(&self) -> bool {
        let proved = self.proved.as_ref();
        let proved = proved.and_then(|it| it.session.account.as_ref());
        let account = self.account.as_ref();
        account.is_some_and(|it| proved.is_some_and(|proved| proved.email == it.email))
    }

    /// Whoever proved it is the account from now on. Tells whether it is the
    /// same as before with a workspace on the screen, which then just goes on.
    pub fn accept_proof(&mut self, cx: &mut Context<Self>) -> bool {
        let is_same = self.is_proof_of_same();
        let Some(signed) = self.proved.take() else {
            return false;
        };
        if !is_same {
            // The person was asked before. Without an account there can still be
            // copies that signing out could not delete.
            let had_account = self.account.is_some();
            if let Err(error) = self.forget_everything(cx) {
                store::report(&error, cx);
            }
            if had_account {
                cx.emit(RemoteEvent::Forgotten);
            }
            let email = signed.session.account.as_ref();
            self.account = Some(Account {
                server: self.address.server().to_string(),
                email: email.map_or_default(|it| it.email.clone()),
                name: None,
                memberships: Vec::new(),
                last: None,
                is_leaving: false,
            });
        }
        let kept = self.kept.get_or_insert_default();
        kept.ended.extend(kept.session.replace(signed.token));
        self.session = Some(signed.token);
        self.keep_keys(cx);
        self.take_session(&signed.session, cx);
        self.keep_account(cx);
        self.invitations = signed.session.invitations;
        if let Some(account) = &self.account {
            let email = account.email.clone();
            self.workspace
                .update(cx, |data, _| data.set_account(&email));
        }
        self.is_known = true;
        self.end_sessions(cx);
        self.connect(cx);
        self.send_next();
        cx.notify();
        self.has_content()
    }

    /// Whether the server may still tell what this account has.
    pub fn has_session(&self) -> bool {
        self.account.is_some() || self.session.is_some()
    }

    pub fn is_leaving(&self) -> bool {
        self.leaving.is_some()
    }

    /// The address that signing in begins with.
    pub fn email(&self) -> &str {
        self.account.as_ref().map_or("", Account::email)
    }

    /// Whether signing in only goes on with what is on the screen.
    pub fn can_go_back(&self) -> bool {
        self.account.is_some() && self.has_content()
    }

    /// The account of this run, for choosing a workspace.
    pub fn inside(&self) -> Option<Inside> {
        let account = self.account.as_ref()?;
        Some(Inside {
            who: AccountInfo {
                email: account.email.clone(),
                name: account.name.clone(),
            },
            found: found(&self.memberships, &self.invitations, self.is_closed),
        })
    }

    /// What the account is called where it comes in next.
    pub fn account_name(&self, cx: &App) -> Option<String> {
        let account = self.account.as_ref();
        let data = self.workspace.read(cx);
        let here = data.member(data.me()).map(|it| it.name.to_string());
        let known = account.and_then(|it| it.name.clone()).or(here);
        known.filter(|it| !it.trim().is_empty())
    }

    // Google

    /// Opens the browser and waits for what it brings back. Dropping the task
    /// closes the port.
    pub fn ask_google(cx: &mut Context<Self>) -> Task<Result<Inside, GoogleProblem>> {
        let page = page(&text("welcome.google_done"));
        cx.spawn(async move |this, cx| {
            let failing = GoogleProblem::Failing;
            let mut bits = [0; 16];
            getrandom::fill(&mut bits).map_err(|_| failing)?;
            let (tag, verifier) = (ReturnTag::from_bytes(bits), random_secret().ok_or(failing)?);
            // Before the server hears of the port.
            let open = Loopback::open().map_err(|_| failing)?;
            let start = GoogleStart {
                port: open.port(),
                tag,
                verifier,
            };
            let limit = std::time::Duration::from_secs(sign_in::GOOGLE_SECONDS.into());
            let (_closes, returned) = open.wait(tag, limit, page);
            let asked = this.update(cx, |this, _| this.asker.post(sign_in::GOOGLE, None, &start));
            let started: GoogleStarted =
                asked.map_err(|_| failing)?.await.map_err(google_problem)?;
            if !may_open(&started.url) {
                return Err(failing);
            }
            cx.update(|cx| browse(&started.url, cx))
                .map_err(|_| failing)?;
            let code = match returned.await {
                Some(Returned::Code(code)) => code,
                Some(Returned::Problem(GoogleReturnProblem::Cancelled)) => {
                    return Err(GoogleProblem::Cancelled);
                }
                Some(Returned::Problem(GoogleReturnProblem::Failed)) | None => {
                    return Err(GoogleProblem::Failed);
                }
            };
            let finish = GoogleFinish { code, verifier };
            let proof = this.update(cx, |this, cx| {
                cx.activate(true);
                let asked = this.asker.post(sign_in::GOOGLE_FINISH, None, &finish);
                let asked = cx.spawn(async move |_, _| asked.await);
                this.prove(cx, asked, google_outcome)
            });
            proof
                .map_err(|_| failing)?
                .await
                .unwrap_or(Err(GoogleProblem::Failing))
        })
    }

    // Signing out

    pub fn can_sign_out(&self, cx: &App) -> bool {
        self.account.is_some() && self.leaving.is_none() && !store::is_busy(cx)
    }

    /// What signing out would throw away, over all copies on this computer.
    pub fn losses(&mut self, cx: &mut Context<Self>) -> Vec<Loss> {
        // What someone did just now is not in the copy yet.
        self.notice(cx);
        let data = self.workspace.read(cx);
        let mut losses = BTreeMap::new();
        let mut note = |copy: &Replica| {
            let id = copy.workspace();
            let count = copy.unsent_changes() + copy.unsent().len();
            losses.entry(id).or_insert_with(|| Loss {
                workspace: copy.name(),
                count: count + data.drafts_in(id),
            });
        };
        let known = self.replica.iter().chain(&self.others);
        known.for_each(&mut note);
        store::read_copies_now(self.address.server(), cx)
            .iter()
            .for_each(&mut note);
        losses.into_values().filter(|it| it.count > 0).collect()
    }

    /// Whoever asks for this was told what is lost. From here on also a crash
    /// ends with nobody signed in.
    pub fn sign_out(&mut self, cx: &mut Context<Self>) {
        if self.leaving.is_none() && self.account.is_some() {
            self.change_account(cx, |account| account.is_leaving = true);
            self.finish_leaving(cx);
        }
    }

    fn finish_leaving(&mut self, cx: &mut Context<Self>) {
        self.disconnect(cx);
        cx.emit(RemoteEvent::Leaving);
        let kept = self.kept.clone();
        let reading = kept.is_none().then(|| self.keys.read());
        self.leaving = Some(cx.spawn(async move |this, cx| {
            let mut keys = match reading {
                // Without it the session only ends by itself.
                Some(reading) => reading.await.unwrap_or_default(),
                None => kept.unwrap_or_default(),
            };
            keys.ended.extend(keys.session.take());
            let writing = this.update(cx, |this, _| {
                this.kept = Some(keys.clone());
                this.keys.write(keys)
            });
            let Ok(writing) = writing else {
                return;
            };
            let is_written = writing.await.is_ok();
            // An error means that the application ends.
            _ = this.update(cx, |this, cx| {
                if !is_written {
                    cx.emit(RemoteEvent::SessionUnsaved);
                }
                let forgotten = this.forget_everything(cx);
                let is_clean = forgotten.is_ok();
                match forgotten {
                    Ok(()) => {
                        this.account = None;
                        this.keep_account(cx);
                    }
                    // The next start tries again.
                    Err(error) => {
                        eprintln!("{APP_NAME}: a copy of the workspace stays: {error}");
                        this.account = None;
                    }
                }
                this.leaving = None;
                this.end_sessions(cx);
                cx.emit(RemoteEvent::SignedOut { is_clean });
                cx.notify();
            });
        }));
    }

    fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.end_calls(cx);
        self.era += 1;
        self.network = None;
        self.news = Task::ready(());
        (self.phase, self.sending) = (Phase::Idle, Sending::Nothing);
        (self.typing, self.said) = (None, None);
        self.session = None;
        self.uploads = super::uploads::Uploads::default();
        self.finding = super::find::Finding::default();
        self.shelf.close();
    }

    /// Takes every workspace of the server off this computer.
    fn forget_everything(&mut self, cx: &mut Context<Self>) -> std::io::Result<()> {
        self.disconnect(cx);
        inupm_ui::files::set_server_files(None, cx);
        inupm_ui::files::forget_pictures(cx);
        self.replica = None;
        self.others.clear();
        self.saving = None;
        self.is_known = false;
        self.is_stale = false;
        self.behind = None;
        self.has_told_unsent.clear();
        self.memberships.clear();
        self.invitations.clear();
        self.turned_down.clear();
        self.asked = Asked::default();
        self.hooks = Hooks::default();
        self.attended = Attended::default();
        self.sales = Heard::default();
        self.contacts = Heard::default();
        let left = self.workspace.update(cx, |data: &mut Workspace, cx| {
            data.forget_servers();
            cx.notify();
            data.clone()
        });
        store::forget_server(self.address.server(), &left, cx)
    }

    fn end_session(&mut self, token: Secret, cx: &mut Context<Self>) {
        self.kept.get_or_insert_default().ended.push(token);
        self.keep_keys(cx);
        self.end_sessions(cx);
    }

    /// Tells the server which sessions are over, until it knows of all.
    fn end_sessions(&mut self, cx: &mut Context<Self>) {
        if self.ending.is_some() {
            return;
        }
        self.ending = Some(cx.spawn(async move |this, cx| {
            let mut pauses = Pauses::default();
            loop {
                let next = this.update(cx, |this, _| {
                    let next = this.kept.as_ref().and_then(|it| it.ended.first().copied());
                    if next.is_none() {
                        this.ending = None;
                    }
                    next.map(|token| {
                        let path = sign_in::SIGN_OUT;
                        (
                            token,
                            this.asker.post::<Done, _>(path, Some(token), &Done {}),
                        )
                    })
                });
                // An error means that the application ends.
                let Ok(Some((token, asked))) = next else {
                    return;
                };
                match asked.await {
                    Ok(_) | Err(Failure::SignedOut) => {
                        _ = this.update(cx, |this, cx| {
                            if let Some(kept) = &mut this.kept {
                                kept.ended.retain(|it| *it != token);
                            }
                            this.keep_keys(cx);
                        });
                    }
                    Err(_) => {
                        let wait = pauses.next(dice());
                        cx.background_executor().timer(wait).await;
                    }
                }
            }
        }));
    }
}

/// What the browser shows in the end. The words come from the language files.
fn page(words: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{APP_NAME}</title></head>\
         <body style=\"font:1.1rem system-ui;margin:20vh auto;max-width:26rem;text-align:center\">\
         <p>{words}</p></body></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_is_only_sent_where_nobody_listens_in() {
        assert!(may_open("https://accounts.example/o/oauth2?state=1"));
        assert!(may_open("http://127.0.0.1:9/auth"));
        for bad in [
            "http://accounts.example/",
            "http://127.0.0.1.example/",
            "file:///etc/passwd",
            "inupm://x",
            "",
        ] {
            assert!(!may_open(bad), "{bad}");
        }
    }
}
