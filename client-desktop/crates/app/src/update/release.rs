//! The releases at GitHub. Whoever gets hold of them, or stands in between, still has no
//! key: the application takes nothing that the key it was built with did not sign.

use std::{
    collections::HashMap,
    io::{self, Read, Write},
    path::PathBuf,
    time::Duration,
};

use rustls::{SignatureScheme, crypto::aws_lc_rs};
use serde::Deserialize;
use ureq::Agent;

use super::{UpdateProblem, Updater, place::Place};

/// What `scripts/sign_update.py` calls this system. Nothing is released for others.
const SYSTEM: Option<&str> = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("macos-arm64")
} else if cfg!(all(windows, target_arch = "x86_64")) {
    Some("windows-x64")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("linux-x64")
} else {
    None
};
const CONNECT: Duration = Duration::from_secs(10);
const ANSWER: Duration = Duration::from_secs(30);
const DOWNLOAD: Duration = Duration::from_hours(1);
/// For the description of a release.
const LARGEST: u64 = 64 * 1024;
const PIECE: usize = 64 * 1024;

type Key = [u8; 32];

/// What one release holds.
#[derive(Deserialize)]
struct Release {
    /// Counts up with every release.
    build: u64,
    /// The server that is built into it.
    server: String,
    files: HashMap<String, Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    sha256: String,
}

impl Release {
    /// `None` unless the key signed it.
    fn read(bytes: &[u8], key: &Key) -> Option<Self> {
        let end = bytes.iter().position(|it| *it == b'\n')?;
        let (signature, words) = (from_hex::<64>(&bytes[..end])?, &bytes[end + 1..]);
        let known = aws_lc_rs::default_provider().signature_verification_algorithms;
        let mut known = known.mapping.iter();
        let (_, ways) = known.find(|(scheme, _)| *scheme == SignatureScheme::ED25519)?;
        let is_signed = ways
            .iter()
            .any(|way| way.verify_signature(key, words, &signature).is_ok());
        if !is_signed {
            return None;
        }
        serde_json::from_slice(words).ok()
    }
}

fn from_hex<const N: usize>(digits: &[u8]) -> Option<[u8; N]> {
    let (pairs, []) = digits.as_chunks::<2>() else {
        return None;
    };
    let digit = |it: u8| char::from(it).to_digit(16);
    let bytes = pairs.iter().map(|&[high, low]| {
        let byte = digit(high)? * 16 + digit(low)?;
        u8::try_from(byte).ok()
    });
    bytes.collect::<Option<Vec<_>>>()?.try_into().ok()
}

/// Writes a download down, and says whether it is what was signed.
fn receive(mut from: impl Read, mut into: impl Write, asset: &Asset) -> Result<(), UpdateProblem> {
    let suite = aws_lc_rs::cipher_suite::TLS13_AES_128_GCM_SHA256.tls13();
    let suite = suite.ok_or(UpdateProblem::Broken)?;
    let mut sum = suite.common.hash_provider.start();
    let mut piece = vec![0; PIECE];
    let mut size = 0;
    loop {
        let count = match from.read(&mut piece) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(UpdateProblem::Unreachable),
        };
        size += count as u64;
        if size > asset.size {
            return Err(UpdateProblem::Broken);
        }
        sum.update(&piece[..count]);
        let written = into.write_all(&piece[..count]);
        written.map_err(|_| UpdateProblem::NoPlace)?;
    }
    into.flush().map_err(|_| UpdateProblem::NoPlace)?;
    let sum = sum.finish();
    let sum: &[u8] = sum.as_ref();
    let expected = from_hex::<32>(asset.sha256.as_bytes());
    if expected.is_some_and(|it| it[..] == *sum) {
        Ok(())
    } else {
        Err(UpdateProblem::Broken)
    }
}

/// The releases of the repository that built this copy.
pub struct Releases {
    /// `None` where nothing can take the place of this copy.
    place: Option<Place>,
    build: u64,
    key: Key,
    server: &'static str,
    repository: &'static str,
}

impl Releases {
    /// `None` for a copy that is no release.
    pub fn of_this_build() -> Option<Self> {
        Some(Self {
            place: Place::find(),
            build: option_env!("INUPM_BUILD")?.parse().ok()?,
            key: from_hex(option_env!("INUPM_UPDATE_KEY")?.as_bytes())?,
            server: option_env!("INUPM_SERVER")?,
            repository: option_env!("INUPM_REPOSITORY")?,
        })
    }

    /// What this copy should become. Another server is another application.
    fn newer(&self, release: Release) -> Option<(u64, Asset)> {
        let Release {
            build,
            server,
            mut files,
        } = release;
        let is_newer = build > self.build && server == self.server;
        let asset = files.remove(SYSTEM?)?;
        is_newer.then_some((build, asset))
    }

    fn bring(&self, agent: &Agent, build: u64, asset: &Asset) -> Result<(), UpdateProblem> {
        let no_place = |_| UpdateProblem::NoPlace;
        let place = self.place.as_ref().ok_or(UpdateProblem::NoPlace)?;
        // Before the download, which is large.
        let file = place.prepare().map_err(no_place)?;
        let (repository, name) = (self.repository, &asset.name);
        // Not the latest one, which may be another one by now.
        let url = format!("https://github.com/{repository}/releases/download/build-{build}/{name}");
        let from = get(agent, &url, DOWNLOAD)?.into_with_config();
        // One more than there may be shows that there is too much.
        receive(from.limit(asset.size + 1).reader(), file, asset)?;
        place.unpack().map_err(no_place)
    }
}

fn get(agent: &Agent, url: &str, whole: Duration) -> Result<ureq::Body, UpdateProblem> {
    let request = agent.get(url).config();
    let request = request.timeout_recv_response(Some(ANSWER));
    let request = request.timeout_global(Some(whole)).build();
    let answer = request.call().map_err(|_| UpdateProblem::Unreachable)?;
    if answer.status().as_u16() == 200 {
        Ok(answer.into_body())
    } else {
        Err(UpdateProblem::Unreachable)
    }
}

impl Updater for Releases {
    fn fetch(&self) -> Result<bool, UpdateProblem> {
        if let Some(place) = &self.place {
            // What the last update left.
            place.clear();
        }
        let agent = Agent::config_builder()
            .http_status_as_error(false)
            .https_only(true)
            .timeout_connect(Some(CONNECT))
            .build()
            .new_agent();
        let page = self.page();
        let mut described = get(&agent, &format!("{page}/download/update.txt"), ANSWER)?;
        let described = described.with_config().limit(LARGEST).read_to_vec();
        let described = described.map_err(|_| UpdateProblem::Unreachable)?;
        let release = Release::read(&described, &self.key).ok_or(UpdateProblem::Broken)?;
        let Some((build, asset)) = self.newer(release) else {
            return Ok(false);
        };
        let brought = self.bring(&agent, build, &asset);
        if let (Err(_), Some(place)) = (&brought, &self.place) {
            place.clear();
        }
        brought.map(|()| true)
    }

    fn install(&self) -> io::Result<()> {
        let place = self.place.as_ref().ok_or(io::ErrorKind::NotFound)?;
        place.install()
    }

    fn program(&self) -> Option<PathBuf> {
        self.place.as_ref().map(|it| it.target().to_owned())
    }

    fn page(&self) -> String {
        format!("https://github.com/{}/releases/latest", self.repository)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made with `scripts/sign_update.py` and a key that was thrown away.
    const KEY: &str = "5a3c7aa1c7f9b0f5e3f9f48dc6d9e1a38d3213b7dddde128c36ba1b8ba2c5ab9";
    const SIGNED: &str = concat!(
        "c5c8d626a088c7fad6410f0f5fd3b34a42c01b078c063b91d6937f97298f4d1d",
        "04496d8cc69288cde268fe71e2959ff1e90c6e58248fef6ac234defaefdc1e07\n",
        r#"{"build":12,"server":"https://chat.example.com","files":{"#,
        r#""macos-arm64":{"name":"inupm-macos-arm64.zip","size":3,"#,
        r#""sha256":"348a629f5ceed032c3e8706ec47d9bfafb00fb4250b018dd965435ca50cb836e"},"#,
        r#""windows-x64":{"name":"inupm-windows-x64.exe","size":7,"#,
        r#""sha256":"340d600392818df2413382dc7d8325c360d83ea49a262d31760348484bbc10b5"},"#,
        r#""linux-x64":{"name":"inupm-linux-x64.tar.gz","size":5,"#,
        r#""sha256":"caf90169eefa5f807d577486b9f795ab86ae2983c5c20806cff959117e90af18"}}}"#,
    );

    fn key() -> Key {
        from_hex(KEY.as_bytes()).expect("a key")
    }

    fn release() -> Release {
        Release::read(SIGNED.as_bytes(), &key()).expect("signed")
    }

    #[test]
    fn only_what_the_key_signed_counts() {
        assert_eq!(release().build, 12);
        let other = SIGNED.replace("\"build\":12", "\"build\":13");
        assert!(Release::read(other.as_bytes(), &key()).is_none());
        let other = SIGNED.replacen('c', "d", 1);
        assert!(Release::read(other.as_bytes(), &key()).is_none());
        assert!(Release::read(SIGNED.as_bytes(), &[7; 32]).is_none());
        for broken in ["", "\n", "{}", "zz\n{}", "+1\n{}"] {
            assert!(Release::read(broken.as_bytes(), &key()).is_none());
        }
    }

    #[test]
    fn neither_an_older_release_nor_another_server_counts() {
        let of = |build, server| Releases {
            place: None,
            build,
            key: key(),
            server,
            repository: "someone/inupm",
        };
        let server = "https://chat.example.com";
        let found = of(11, server).newer(release());
        assert_eq!(found.map(|(build, _)| build), SYSTEM.map(|_| 12));
        assert!(of(12, server).newer(release()).is_none());
        assert!(of(13, server).newer(release()).is_none());
        let other = of(11, "https://other.example.com");
        assert!(other.newer(release()).is_none());
    }

    #[test]
    fn a_download_is_whole_or_it_is_nothing() {
        let release = release();
        let asset = &release.files["linux-x64"];
        let mut written = Vec::new();
        assert_eq!(receive(&b"linux"[..], &mut written, asset), Ok(()));
        assert_eq!(written, b"linux");
        for wrong in ["", "linu", "Linux", "linux!"] {
            let received = receive(wrong.as_bytes(), io::sink(), asset);
            assert_eq!(received, Err(UpdateProblem::Broken), "{wrong}");
        }
    }
}
