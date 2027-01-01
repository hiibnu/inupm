//! An application before and after signing in, without a workspace.

use std::net::SocketAddr;

use inupm_protocol::{
    CodeCheck, CodeOutcome, CodeRequest, CodeSent, CommandId, ErrorBody, ErrorCode, InvitationKey,
    Invitations, Invite, Invited, Join, Language, LinkChange, LinkRequest, Membership,
    NewWorkspace, PROTOCOL, Secret, SessionInfo, SignedIn, http, sign_in, workspaces,
};
use reqwest::Method;
use serde::{Serialize, de::DeserializeOwned};
use tokio::time::timeout;

use super::{PATIENCE, Person, World, fresh, mailbox};

/// The status and what stands in the body of an answer that is not 200.
pub type Refusal = (u16, ErrorCode);

pub const TOO_MANY: Refusal = (429, ErrorCode::TooMany);
pub const NOT_THERE: Refusal = (404, ErrorCode::Unavailable);
pub const SIGNED_OUT: Refusal = (401, ErrorCode::SignedOut);
pub const MALFORMED: Refusal = (400, ErrorCode::Malformed);

#[derive(Clone)]
pub struct Device {
    pub http: reqwest::Client,
    pub address: SocketAddr,
    pub token: Option<String>,
    /// What stands in `X-Forwarded-For`.
    pub forwarded: Option<String>,
}

impl Device {
    pub fn new(address: SocketAddr, token: Option<String>) -> Self {
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        Self {
            http,
            address,
            token,
            forwarded: None,
        }
    }

    /// The status and the body as it is.
    pub async fn raw(&self, method: Method, path: &str, body: String) -> (u16, String) {
        let url = format!("http://{}{path}", self.address);
        let mut request = self.http.request(method, url).body(body);
        request = request.header(http::PROTOCOL_HEADER, PROTOCOL);
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        if let Some(forwarded) = &self.forwarded {
            request = request.header("x-forwarded-for", forwarded);
        }
        let answer = timeout(PATIENCE * 2, request.send())
            .await
            .expect("in time");
        let answer = answer.unwrap();
        assert_eq!(answer.headers()["cache-control"], "no-store");
        (answer.status().as_u16(), answer.text().await.unwrap())
    }

    async fn ask<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: String,
    ) -> Result<T, Refusal> {
        let (status, body) = self.raw(method, path, body).await;
        if status == 200 {
            return Ok(serde_json::from_str(&body).unwrap());
        }
        let error: ErrorBody = serde_json::from_str(&body).unwrap();
        Err((status, error.error))
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Refusal> {
        self.ask(Method::GET, path, String::new()).await
    }

    pub async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, Refusal> {
        let body = serde_json::to_string(body).unwrap();
        self.ask(Method::POST, path, body).await
    }

    pub async fn ask_code(&self, email: &str, again: Option<Secret>) -> Result<Secret, Refusal> {
        let request = CodeRequest {
            email: email.to_owned(),
            language: Language::Id,
            again,
        };
        let sent: CodeSent = self.post(sign_in::CODE, &request).await?;
        Ok(sent.attempt)
    }

    pub async fn check(&self, attempt: Secret, email: &str, code: &str) -> CodeOutcome {
        let check = CodeCheck {
            attempt,
            email: email.to_owned(),
            code: code.to_owned(),
        };
        self.post(sign_in::CODE_CHECK, &check).await.unwrap()
    }

    /// The whole way with a code from the mailbox, for an address that got no
    /// other mail.
    pub async fn sign_in(&self, email: &str) -> (Self, SignedIn) {
        let attempt = self.ask_code(email, None).await.unwrap();
        let code = mailbox::mails(email, 1).await[0].code();
        let outcome = self.check(attempt, email, &code).await;
        self.signed_in(outcome)
    }

    pub fn signed_in(&self, outcome: CodeOutcome) -> (Self, SignedIn) {
        let CodeOutcome::SignedIn(it) = outcome else {
            panic!("not signed in: {outcome:?}");
        };
        (self.with(&it.token), it)
    }

    pub fn with(&self, token: &Secret) -> Self {
        Self {
            token: Some(token.reveal()),
            ..self.clone()
        }
    }

    pub async fn session(&self) -> Result<SessionInfo, Refusal> {
        self.get(http::SESSION).await
    }

    /// In the place of a mail, for tests about something else.
    pub async fn found(&self, name: &str) -> Person {
        let made = self
            .post(workspaces::WORKSPACES, &new_workspace(name))
            .await;
        self.person(&made.unwrap())
    }

    pub async fn join(&self, invitation: InvitationKey, name: &str) -> Result<Membership, Refusal> {
        let person = name.to_owned();
        let join = Join { invitation, person };
        self.post(workspaces::JOIN, &join).await
    }

    pub fn person(&self, membership: &Membership) -> Person {
        Person {
            http: self.http.clone(),
            address: self.address,
            workspace: membership.workspace,
            id: membership.member,
            token: self.token.clone().unwrap(),
            email: String::new(),
        }
    }
}

/// Signs in without a mail.
pub async fn known(world: &World, email: &str) -> Device {
    let mut token = [0x5a; 32];
    token[..8].copy_from_slice(&fresh().to_be_bytes());
    let token = Secret::from_bytes(token);
    let hash = <sha2::Sha256 as sha2::Digest>::digest(token.as_bytes());
    let insert = "WITH made AS (INSERT INTO accounts (email) VALUES ($1) RETURNING id)
        INSERT INTO sessions (account_id, token_hash) SELECT id, $2 FROM made";
    let query = sqlx::query(insert).bind(email).bind(&hash[..]);
    query.execute(&world.pool).await.unwrap();
    world.device().with(&token)
}

pub fn new_workspace(name: &str) -> NewWorkspace {
    let mut key = [9; 16];
    key[..8].copy_from_slice(&fresh().to_be_bytes());
    NewWorkspace {
        key: CommandId::from_bytes(key),
        name: name.to_owned(),
        channel: "umum".to_owned(),
        project: "Toko Baru".to_owned(),
        person: "Rani".to_owned(),
    }
}

/// What managers do.
impl Person {
    pub async fn invite(&self, invite: &Invite) -> Result<Invited, Refusal> {
        let path = workspaces::invitations(self.workspace);
        self.device().post(&path, invite).await
    }

    pub async fn invitations(&self) -> Result<Invitations, Refusal> {
        let path = workspaces::invitations(self.workspace);
        self.device().get(&path).await
    }

    pub async fn link(&self, to: LinkChange) -> Result<Invitations, Refusal> {
        let path = workspaces::invitation_link(self.workspace);
        self.device().post(&path, &LinkRequest { to }).await
    }

    /// Turns the link on and returns its token.
    pub async fn link_token(&self) -> InvitationKey {
        let link = self.link(LinkChange::On).await.unwrap().link.unwrap();
        let token = workspaces::read_invitation(&link.url).unwrap();
        InvitationKey::Token { token }
    }
}
