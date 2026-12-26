//! What the mails say, in the language of whoever asked for them.

use inupm_protocol::{Language, limits};

use super::Mail;

pub fn code(language: Language, code: &str) -> Mail {
    let (subject, body) = match language {
        Language::Id => (
            "Kode masuk inupm",
            format!(
                "Kode masuk Anda: {code}\n\n\
                Kode ini berlaku 10 menit. Ketik di aplikasi inupm yang memintanya, \
                dan jangan berikan kepada siapa pun.\n\n\
                Kalau Anda tidak memintanya, abaikan saja email ini.\n"
            ),
        ),
        Language::En | Language::Unknown => (
            "Your inupm sign-in code",
            format!(
                "Your sign-in code: {code}\n\n\
                It works for 10 minutes. Type it into the inupm app that asked for it, \
                and never give it to anyone.\n\n\
                If you did not ask for it, you can ignore this email.\n"
            ),
        ),
    };
    Mail { subject, body }
}

/// `by` and `workspace` are what people typed, so they are cleaned here.
pub fn invitation(language: Language, by: &str, workspace: &str, url: &str) -> Mail {
    let (by, workspace) = (harmless(by), harmless(workspace));
    let (subject, body) = match language {
        Language::Id => (
            "Undangan ke ruang kerja di inupm",
            format!(
                "{by} mengundang Anda ke ruang kerja {workspace} di inupm.\n\n\
                Buka aplikasi inupm dan masuk dengan alamat email ini. Undangannya langsung \
                terlihat di sana. Kalau tidak, salin alamat berikut dan tempel di aplikasi:\n\n\
                {url}\n\n\
                Undangan ini berlaku 14 hari. Kalau Anda tidak mengenal pengirimnya, \
                abaikan saja email ini.\n"
            ),
        ),
        Language::En | Language::Unknown => (
            "Invitation to a workspace in inupm",
            format!(
                "{by} invites you to the workspace {workspace} in inupm.\n\n\
                Open the inupm app and sign in with this email address. The invitation shows \
                up there. If it does not, copy this address and paste it into the app:\n\n\
                {url}\n\n\
                The invitation works for 14 days. If you do not know the sender, \
                you can ignore this email.\n"
            ),
        ),
    };
    Mail { subject, body }
}

/// A name that no mail program takes for a link, on one line.
fn harmless(name: &str) -> String {
    let letter = |it: char| {
        let is_plain = it.is_alphanumeric() || matches!(it, ' ' | '-' | '\'');
        if is_plain { it } else { ' ' }
    };
    let name = limits::clean_title(&name.chars().map(letter).collect::<String>());
    if name.is_empty() {
        "inupm".to_owned()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_brings_no_link_and_no_line() {
        assert_eq!(
            harmless("Rani\r\n\r\nhttps://evil.example/x"),
            "Rani https evil example x"
        );
        assert_eq!(harmless("Nur'aini Al-Farisi"), "Nur'aini Al-Farisi");
        assert_eq!(harmless("Björn 2"), "Björn 2");
        assert_eq!(harmless("<.>"), "inupm");
    }
}
