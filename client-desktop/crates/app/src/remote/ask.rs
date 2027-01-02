//! Single requests, each on a thread of its own: signing in, workspaces, and
//! invitations. They may wait long, so nothing else ever stands behind one.

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread::Builder,
    time::Duration,
};

use inupm_protocol::{PROTOCOL, Secret, http::PROTOCOL_HEADER};
use serde::{Serialize, de::DeserializeOwned};
use ureq::Agent;

use super::{
    address::Address,
    mailbox::mailbox,
    network::{Failure, agent, bearer, read},
};

/// Everything asked for here is small, except for a snapshot.
const LARGEST: u64 = 2 * 1024 * 1024;
const LARGEST_SNAPSHOT: u64 = 256 * 1024 * 1024;
const SNAPSHOT: Duration = Duration::from_secs(60);
const AT_ONCE: usize = 4;

#[derive(Clone)]
pub struct Asker {
    address: Address,
    agent: Agent,
    running: Arc<AtomicUsize>,
}

/// Gives the place back, however the request ends.
struct Turn(Arc<AtomicUsize>);

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Runs something that may block for long. `None` if there is no thread for it.
pub fn apart<T: Send + 'static, W: FnOnce() -> T + Send + 'static>(
    name: &str,
    work: W,
) -> impl Future<Output = Option<T>> + use<T, W> {
    let (done, mut heard) = mailbox(1);
    let started = Builder::new().name(name.into()).spawn(move || {
        // False means that nobody wants to know any more.
        _ = done.send(work());
    });
    async move {
        started.ok()?;
        heard.next().await
    }
}

impl Asker {
    pub fn new(address: Address) -> Self {
        Self {
            address,
            agent: agent(),
            running: Arc::default(),
        }
    }

    fn turn(&self) -> Option<Turn> {
        let turn = Turn(self.running.clone());
        let before = self.running.fetch_add(1, Ordering::AcqRel);
        // One too many gives its place back by being dropped.
        (before < AT_ONCE).then_some(turn)
    }

    fn run<T, W>(&self, ask: W) -> impl Future<Output = Result<T, Failure>> + use<T, W>
    where
        T: Send + 'static,
        W: FnOnce(&Agent, &Address) -> Result<T, Failure> + Send + 'static,
    {
        let turn = self.turn();
        let (agent, address) = (self.agent.clone(), self.address.clone());
        let asking = turn.map(|turn| {
            apart("server question", move || {
                let _turn = turn;
                ask(&agent, &address)
            })
        });
        async move {
            match asking {
                Some(asking) => asking.await.unwrap_or(Err(Failure::Unreachable)),
                None => Err(Failure::Failing),
            }
        }
    }

    pub fn get<T: DeserializeOwned + Send + 'static>(
        &self,
        path: &str,
        session: Option<Secret>,
    ) -> impl Future<Output = Result<T, Failure>> + use<T> {
        let path = path.to_owned();
        self.run(move |agent, address| {
            let request = agent.get(address.request(&path));
            let request = request.header(PROTOCOL_HEADER, PROTOCOL.to_string());
            let request = match session {
                Some(session) => request.header("authorization", bearer(&session)),
                None => request,
            };
            read(request.call(), LARGEST)
        })
    }

    pub fn snapshot<T: DeserializeOwned + Send + 'static>(
        &self,
        path: String,
        session: Secret,
    ) -> impl Future<Output = Result<T, Failure>> + use<T> {
        self.run(move |agent, address| {
            let request = agent
                .get(address.request(&path))
                .header(PROTOCOL_HEADER, PROTOCOL.to_string())
                .header("authorization", bearer(&session));
            let request = request.config().timeout_global(Some(SNAPSHOT)).build();
            read(request.call(), LARGEST_SNAPSHOT)
        })
    }

    pub fn delete<T: DeserializeOwned + Send + 'static>(
        &self,
        path: &str,
        session: Secret,
    ) -> impl Future<Output = Result<T, Failure>> + use<T> {
        let path = path.to_owned();
        self.run(move |agent, address| {
            let request = agent
                .delete(address.request(&path))
                .header("authorization", bearer(&session))
                .header(PROTOCOL_HEADER, PROTOCOL.to_string());
            read(request.call(), LARGEST)
        })
    }

    pub fn post<T: DeserializeOwned + Send + 'static, B: Serialize>(
        &self,
        path: &str,
        session: Option<Secret>,
        body: &B,
    ) -> impl Future<Output = Result<T, Failure>> + use<T, B> {
        let path = path.to_owned();
        // Nothing here can fail to become JSON.
        let body = serde_json::to_vec(body).unwrap_or_default();
        self.run(move |agent, address| {
            let request = agent
                .post(address.request(&path))
                .content_type("application/json")
                .header(PROTOCOL_HEADER, PROTOCOL.to_string());
            let request = match session {
                Some(session) => request.header("authorization", bearer(&session)),
                None => request,
            };
            read(request.send(&body[..]), LARGEST)
        })
    }
}
