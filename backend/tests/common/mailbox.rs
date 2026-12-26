//! The mailbox of `compose.yml`, which catches every mail.

use std::{
    env,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::Value;
use tokio::time::{sleep, timeout};

use super::{PATIENCE, fresh};

pub fn smtp_url() -> String {
    env::var("TEST_SMTP_URL").unwrap_or_else(|_| "smtp://127.0.0.1:1025".to_owned())
}

/// An address that never got a mail before, also not in an earlier run.
pub fn address(name: &str) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    format!("{name}.{}.{}@inupm.test", now.as_nanos(), fresh())
}

pub struct Mail {
    pub subject: String,
    pub text: String,
    pub raw: String,
}

impl Mail {
    /// The only number of six digits in it.
    pub fn code(&self) -> String {
        let words = self.text.split(|it: char| !it.is_ascii_digit());
        let codes: Vec<_> = words.filter(|it| it.len() == 6).collect();
        assert_eq!(codes.len(), 1, "one code");
        codes[0].to_owned()
    }

    /// The end of the only link in it.
    pub fn token(&self) -> String {
        let links: Vec<_> = self.text.split("https://").skip(1).collect();
        assert_eq!(links.len(), 1, "one link");
        let link = links[0].split_whitespace().next().unwrap();
        link.strip_prefix("inupm.example/i/").unwrap().to_owned()
    }
}

/// The mails to an address as soon as there are this many, the newest first.
pub async fn mails(to: &str, count: usize) -> Vec<Mail> {
    let found = async {
        loop {
            let ids = search(to).await;
            if ids.len() >= count {
                return ids;
            }
            sleep(Duration::from_millis(20)).await;
        }
    };
    let ids = timeout(PATIENCE, found).await.expect("the mails arrive");
    assert_eq!(ids.len(), count);
    let mut mails = Vec::new();
    for id in ids {
        let mail: Value = serde_json::from_str(&get(&format!("message/{id}")).await).unwrap();
        assert_eq!(mail["HTML"], "", "only text");
        let text = |name: &str| mail[name].as_str().unwrap().to_owned();
        mails.push(Mail {
            subject: text("Subject"),
            text: text("Text"),
            raw: get(&format!("message/{id}/raw")).await,
        });
    }
    mails
}

/// How many there are right now.
pub async fn count(to: &str) -> usize {
    search(to).await.len()
}

async fn search(to: &str) -> Vec<String> {
    let found = get(&format!("search?limit=50&query=to:{to}")).await;
    let found: Value = serde_json::from_str(&found).unwrap();
    let messages = found["messages"].as_array().unwrap().iter();
    messages
        .map(|it| it["ID"].as_str().unwrap().to_owned())
        .collect()
}

async fn get(path: &str) -> String {
    let base = env::var("TEST_MAILBOX_URL").unwrap_or_else(|_| "http://127.0.0.1:8025".to_owned());
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let answer = http.get(format!("{base}/api/v1/{path}")).send().await;
    answer.unwrap().text().await.unwrap()
}
