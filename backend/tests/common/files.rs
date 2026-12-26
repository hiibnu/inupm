//! Sending files and getting them back, as an application does it.

use inupm_protocol::{
    Command, ConversationId, ErrorBody, ErrorCode, FileId, FilePurpose, FileState, MessageId,
    NewFile, NewMessage, files,
};
use reqwest::{Method, header::HeaderMap};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use tokio::time::timeout;

use super::{PATIENCE, Person, World, content, device::Refusal, message_id};

pub const PART: usize = 8 * 1024 * 1024;

pub fn new_file(name: &str, size: usize) -> NewFile {
    NewFile {
        id: content().into(),
        name: name.to_owned(),
        size: size.try_into().unwrap(),
        purpose: FilePurpose::Message,
    }
}

/// Different everywhere, so that no part can pass for another.
pub fn some_bytes(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_u32;
    let next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state.to_le_bytes()[0]
    };
    std::iter::repeat_with(next).take(length).collect()
}

pub fn png(width: u32, height: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend(width.to_be_bytes());
    png.extend(height.to_be_bytes());
    png.extend(b"\x08\x06\0\0\0 and so on");
    png
}

pub fn hash(bytes: &[u8]) -> String {
    let hash: [u8; 32] = Sha256::digest(bytes).into();
    let (halves, _) = hash.as_chunks::<16>();
    let [high, low] = [halves[0], halves[1]].map(u128::from_be_bytes);
    format!("{high:032x}{low:032x}")
}

pub struct Got {
    pub status: u16,
    pub headers: HeaderMap,
    pub bytes: Vec<u8>,
}

impl Got {
    pub fn header(&self, name: &str) -> &str {
        let value = self.headers.get(name).map(|it| it.to_str().unwrap());
        value.unwrap_or_default()
    }
}

impl Person {
    async fn ask<T: DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<T, Refusal> {
        let answer = timeout(PATIENCE * 3, request.send())
            .await
            .expect("in time");
        let answer = answer.unwrap();
        let status = answer.status().as_u16();
        let body = answer.text().await.unwrap();
        if status == 200 {
            return Ok(serde_json::from_str(&body).unwrap());
        }
        let error: ErrorBody = serde_json::from_str(&body).unwrap();
        Err((status, error.error))
    }

    pub async fn ask_json<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, Refusal> {
        let body = serde_json::to_string(body).unwrap();
        self.ask(self.request(Method::POST, path).body(body)).await
    }

    pub async fn begin(&self, new: &NewFile) -> Result<FileState, Refusal> {
        self.ask_json(&files::files(self.workspace), new).await
    }

    pub async fn state(&self, id: FileId) -> Result<FileState, Refusal> {
        let path = files::upload(self.workspace, id);
        self.ask(self.request(Method::GET, &path)).await
    }

    pub async fn cancel(&self, id: FileId) -> Result<inupm_protocol::Done, Refusal> {
        let path = files::upload(self.workspace, id);
        self.ask(self.request(Method::DELETE, &path)).await
    }

    pub async fn put(&self, id: FileId, number: u32, bytes: &[u8]) -> Result<FileState, Refusal> {
        self.put_as(id, number, bytes, &hash(bytes)).await
    }

    pub async fn put_as(
        &self,
        id: FileId,
        number: u32,
        bytes: &[u8],
        hash: &str,
    ) -> Result<FileState, Refusal> {
        let path = files::part(self.workspace, id, number);
        let request = self.request(Method::PUT, &path);
        let request = request.header(files::PART_HASH, hash).body(bytes.to_vec());
        self.ask(request).await
    }

    /// The whole way of a file.
    pub async fn upload(&self, name: &str, purpose: FilePurpose, bytes: &[u8]) -> FileId {
        let new = NewFile {
            purpose,
            ..new_file(name, bytes.len())
        };
        let mut state = self.begin(&new).await.unwrap();
        for number in state.missing.clone() {
            let start = usize::try_from(number).unwrap() * PART;
            let part = &bytes[start..bytes.len().min(start + PART)];
            state = self.put(new.id, number, part).await.unwrap();
        }
        assert_eq!(state.missing, [0; 0]);
        new.id
    }

    pub async fn upload_text(&self, name: &str) -> FileId {
        self.upload(name, FilePurpose::Message, name.as_bytes())
            .await
    }

    /// Sends a message with files and returns it.
    pub async fn send_files(
        &self,
        conversation: ConversationId,
        body: &str,
        files: &[FileId],
    ) -> MessageId {
        let new = with_files(conversation, body, files);
        let id = new.id;
        self.act(Command::SendMessage(new)).await;
        id
    }

    pub async fn fetch(&self, id: FileId, headers: &[(&str, &str)]) -> Got {
        let path = files::file(self.workspace, id);
        let mut request = self.request(Method::GET, &path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let answer = timeout(PATIENCE, request.send()).await.expect("in time");
        let answer = answer.unwrap();
        Got {
            status: answer.status().as_u16(),
            headers: answer.headers().clone(),
            bytes: answer.bytes().await.unwrap().to_vec(),
        }
    }

    pub async fn may_read(&self, id: FileId) -> bool {
        let got = self.fetch(id, &[]).await;
        if got.status == 404 {
            let error: ErrorBody = serde_json::from_slice(&got.bytes).unwrap();
            assert_eq!(error.error, ErrorCode::Unavailable);
        } else {
            assert_eq!(got.status, 200);
        }
        got.status == 200
    }
}

pub fn with_files(conversation: ConversationId, body: &str, files: &[FileId]) -> NewMessage {
    NewMessage {
        files: files.to_vec(),
        ..NewMessage::text(message_id(), conversation, body)
    }
}

impl World {
    /// The names of all objects, whatever they are.
    pub fn objects(&self) -> Vec<String> {
        let all = std::fs::read_dir(&self.folder).unwrap();
        let mut all: Vec<_> = all
            .map(|it| it.unwrap().file_name().into_string().unwrap())
            .collect();
        all.sort();
        all
    }
}
