//! The simple marks people type in messages: `*bold*`, `_italic_`, `~struck~`,
//! `` `code` ``, lists, and code between lines of three backticks.

use std::ops::Range;

const FENCE: &str = "```";
const DEEPEST_LEVEL: u8 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Emphasis {
    pub bold: bool,
    pub italic: bool,
    pub struck: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Text(Emphasis),
    Code,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bullet {
    Dot,
    Number(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Item { bullet: Bullet, level: u8 },
    Code,
}

/// A part of a message without its marks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub text: String,
    /// In order and without overlap. Plain text has none.
    pub looks: Vec<(Range<usize>, Look)>,
}

impl Block {
    fn new(kind: BlockKind, source: &str) -> Self {
        let mut reader = Reader::default();
        if kind == BlockKind::Code {
            reader.text.push_str(source);
        } else {
            for (ix, line) in source.split('\n').enumerate() {
                if ix > 0 {
                    reader.text.push('\n');
                }
                reader.read(line, 0, Emphasis::default());
            }
        }
        Self {
            kind,
            text: reader.text,
            looks: reader.looks,
        }
    }
}

/// The text of one line without its marks, whatever it starts with.
pub(crate) fn inline(line: &str) -> (String, Vec<(Range<usize>, Look)>) {
    let block = Block::new(BlockKind::Paragraph, line);
    (block.text, block.looks)
}

/// Two marks that belong together, in the text as it was typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    pub mark: char,
    /// From the first mark to the end of the last one.
    pub range: Range<usize>,
    /// Bytes of each mark. Only code can have three.
    pub width: usize,
}

/// The marks on one line that take effect, outer ones first.
pub fn pairs(line: &str) -> Vec<Pair> {
    let mut reader = Reader::default();
    reader.read(line, 0, Emphasis::default());
    reader.pairs
}

#[derive(Default)]
struct Reader {
    text: String,
    looks: Vec<(Range<usize>, Look)>,
    pairs: Vec<Pair>,
}

impl Reader {
    fn push(&mut self, text: &str, look: Look) {
        let start = self.text.len();
        self.text.push_str(text);
        if text.is_empty() || look == Look::Text(Emphasis::default()) {
            return;
        }
        match self.looks.last_mut() {
            Some((range, last)) if range.end == start && *last == look => {
                range.end = self.text.len();
            }
            _ => self.looks.push((start..self.text.len(), look)),
        }
    }

    /// Reads one line, or the part of it between two marks, which starts at
    /// `offset` in the line.
    fn read(&mut self, line: &str, offset: usize, emphasis: Emphasis) {
        let mut plain = 0;
        let mut at = 0;
        // Marks that no later one on this line closes. Without this, a line
        // full of them would be searched again from each.
        let mut unclosed = Vec::new();
        // Up to where marks hold nothing but other characters like them.
        let mut empty: Vec<(char, usize)> = Vec::new();
        while let Some(mark) = line[at..].chars().next() {
            let next = at + mark.len_utf8();
            if let Some(end) = address_end(line, at) {
                at = end;
                continue;
            }
            let width = if line[at..].starts_with(FENCE) {
                FENCE.len()
            } else {
                1
            };
            // A mark right before counts only if it just ended something.
            let is_free = at == plain || mark == '`' || !line[..at].ends_with(is_emphasis);
            if !matches!(mark, '*' | '_' | '~' | '`')
                || unclosed.contains(&(mark, width))
                || empty.iter().any(|(it, end)| *it == mark && at < *end)
                || !(opens(line, at, mark, width) && is_free)
            {
                at = next;
                continue;
            }
            let start = at + width;
            let Some(end) = closing(line, start, mark, width) else {
                unclosed.push((mark, width));
                at = start;
                continue;
            };
            let is_text = |it: char| it.is_alphanumeric() || is_symbol(it);
            if mark != '`' && !line[start..end].contains(is_text) {
                empty.retain(|(it, _)| *it != mark);
                empty.push((mark, end));
                at = start;
                continue;
            }
            self.push(&line[plain..at], Look::Text(emphasis));
            self.pairs.push(Pair {
                mark,
                range: offset + at..offset + end + width,
                width,
            });
            let inside = &line[start..end];
            if mark == '`' {
                self.push(inside, Look::Code);
            } else {
                let mut emphasis = emphasis;
                match mark {
                    '*' => emphasis.bold = true,
                    '_' => emphasis.italic = true,
                    _ => emphasis.struck = true,
                }
                self.read(inside, offset + start, emphasis);
            }
            at = end + width;
            plain = at;
        }
        self.push(&line[plain..], Look::Text(emphasis));
    }
}

/// The end of a web address that starts at `at`. Its marks mean nothing, but
/// one after it can close what began before.
fn address_end(line: &str, at: usize) -> Option<usize> {
    let rest = &line[at..];
    if !(rest.starts_with("https://") || rest.starts_with("http://"))
        || line[..at].ends_with(char::is_alphanumeric)
    {
        return None;
    }
    let address = rest.split(char::is_whitespace).next()?;
    let address = address.trim_end_matches(|character| {
        is_emphasis(character) || matches!(character, '`' | '.' | ',' | ';' | '!' | '?' | ')')
    });
    Some(at + address.len())
}

fn is_emphasis(character: char) -> bool {
    matches!(character, '*' | '_' | '~')
}

/// Emoji, curly quotes, and long dashes.
fn is_symbol(character: char) -> bool {
    !(character.is_ascii() || character.is_alphanumeric() || character.is_whitespace())
}

/// Whether a mark starts something. The characters around it must look like
/// the edge of words: paths, formulas, and faces use the same characters.
fn opens(line: &str, at: usize, mark: char, width: usize) -> bool {
    let previous = line[..at].chars().next_back();
    let Some(next) = line[at + width..].chars().next() else {
        return false;
    };
    if mark == '`' {
        return next != mark && previous.is_none_or(|it| it != mark && !it.is_alphanumeric());
    }
    let is_edge = previous.is_none_or(|it| {
        it.is_whitespace()
            || (is_emphasis(it) && it != mark)
            || is_symbol(it)
            || matches!(it, '(' | '[' | '{' | '"' | '\'' | '-')
    });
    let is_text = next.is_alphanumeric()
        || (is_emphasis(next) && next != mark)
        || matches!(
            next,
            '(' | '[' | '{' | '<' | '"' | '\'' | '@' | '#' | '$' | '+' | '-' | '&' | '`'
        )
        || is_symbol(next);
    // Faces such as -_- have the same on both sides.
    is_edge && is_text && !(previous == Some('-') && next == '-')
}

/// Where the text after `from` is closed again.
fn closing(line: &str, from: usize, mark: char, width: usize) -> Option<usize> {
    if mark == '`' {
        let mark = &FENCE[..width];
        let end = from + line[from..].find(mark)?;
        return (!line[from..end].trim().is_empty()).then_some(end);
    }
    let mut previous = mark;
    let mut at = from;
    // A backtick without a partner is only a character.
    let mut has_code = true;
    while let Some(character) = line[at..].chars().next() {
        let next = at + character.len_utf8();
        let skipped = if character == '`' && has_code {
            let end = line[next..].find('`').map(|length| next + length + 1);
            has_code = end.is_some();
            end
        } else {
            address_end(line, at)
        };
        if let Some(end) = skipped {
            // Either one counts as a word, whatever its last character is.
            previous = 'a';
            at = end;
            continue;
        }
        if character == mark && ends_here(previous, line[next..].chars().next(), mark) {
            return Some(at);
        }
        previous = character;
        at = next;
    }
    None
}

fn ends_here(previous: char, next: Option<char>, mark: char) -> bool {
    let is_text = previous != mark
        && !previous.is_whitespace()
        && !matches!(
            previous,
            '(' | '[' | '{' | '<' | '^' | '/' | '\\' | '=' | '|'
        );
    let is_edge = next.is_none_or(|it| {
        it.is_whitespace()
            || (is_emphasis(it) && it != mark)
            || is_symbol(it)
            || matches!(
                it,
                '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '"' | '\'' | '-'
            )
    });
    is_text && is_edge && !(previous == '-' && next == Some('-'))
}

/// What makes a line an item of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefix {
    pub bullet: Bullet,
    /// Bytes before the bullet, all of them spaces or tabs.
    pub indent: usize,
    /// Bytes up to the text, with the indent.
    pub len: usize,
}

/// Finds the start of a list item: `- `, `* `, `• `, `1. `, or `1) `.
pub fn list_prefix(line: &str) -> Option<Prefix> {
    let rest = line.trim_start_matches([' ', '\t']);
    let indent = line.len() - rest.len();
    let (bullet, after) = if let Some(after) = rest.strip_prefix(['-', '*', '•']) {
        (Bullet::Dot, after)
    } else {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        // Longer numbers are years and amounts.
        if !(1..=3).contains(&digits) {
            return None;
        }
        let after = rest[digits..].strip_prefix(['.', ')'])?;
        (Bullet::Number(rest[..digits].parse().ok()?), after)
    };
    let text = after.trim_start_matches([' ', '\t']);
    (text.len() < after.len()).then(|| Prefix {
        bullet,
        indent,
        len: line.len() - text.len(),
    })
}

/// Splits a message into paragraphs, list items, and code. Never empty.
pub fn parse(body: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    // Consecutive ordinary lines stay together.
    let mut paragraph: Option<Range<usize>> = None;
    let mut at = 0;
    while at < body.len() {
        let end = body[at..]
            .find('\n')
            .map_or(body.len(), |length| at + length);
        let line = &body[at..end];
        let (block, next) = if let Some((code, next)) = fenced(body, at) {
            (Block::new(BlockKind::Code, code), next)
        } else if let Some(prefix) = list_prefix(line).filter(|prefix| prefix.len < line.len()) {
            let level = u8::try_from(prefix.indent / 2).unwrap_or(DEEPEST_LEVEL);
            let kind = BlockKind::Item {
                bullet: prefix.bullet,
                level: level.min(DEEPEST_LEVEL),
            };
            (Block::new(kind, line[prefix.len..].trim_end()), end + 1)
        } else {
            paragraph = Some(paragraph.map_or(at, |range| range.start)..end);
            at = end + 1;
            continue;
        };
        flush(&mut blocks, body, paragraph.take());
        blocks.push(block);
        at = next;
    }
    flush(&mut blocks, body, paragraph);
    if blocks.is_empty() {
        blocks.push(Block::new(BlockKind::Paragraph, body));
    }
    blocks
}

fn flush(blocks: &mut Vec<Block>, body: &str, paragraph: Option<Range<usize>>) {
    let text = paragraph.map_or("", |range| body[range].trim_matches(['\n', '\r']));
    if !text.trim().is_empty() {
        blocks.push(Block::new(BlockKind::Paragraph, text));
    }
}

/// Names people write after an opening fence. Other words there are kept,
/// because they may be code.
const LANGUAGES: [&str; 40] = [
    "bash",
    "c",
    "c#",
    "c++",
    "console",
    "cpp",
    "cs",
    "css",
    "csv",
    "dart",
    "diff",
    "go",
    "html",
    "ini",
    "java",
    "javascript",
    "js",
    "json",
    "jsx",
    "kotlin",
    "lua",
    "markdown",
    "md",
    "php",
    "python",
    "py",
    "ruby",
    "rust",
    "rs",
    "sh",
    "shell",
    "sql",
    "swift",
    "text",
    "toml",
    "ts",
    "tsx",
    "typescript",
    "xml",
    "yaml",
];

/// Code that starts with a fence on the line at `at`, and where the text goes
/// on after it. A fence that nobody closed is only text.
fn fenced(body: &str, at: usize) -> Option<(&str, usize)> {
    let opening = body[at..].split('\n').next()?;
    let first = opening.strip_prefix(FENCE)?;
    let start = at + FENCE.len();
    let mut line_start = at + opening.len() + 1;
    let found = |code: &'_ str| !code.trim().is_empty();
    if let Some(close) = first.find(FENCE) {
        let is_whole_line = first[close + FENCE.len()..].trim().is_empty();
        let code = &body[start..start + close];
        return (is_whole_line && found(code)).then(|| (code.trim(), line_start));
    }
    let code_start = if LANGUAGES.contains(&first.trim().to_lowercase().as_str()) {
        line_start
    } else {
        start
    };
    while line_start < body.len() {
        let line = body[line_start..].split('\n').next()?;
        let next = line_start + line.len() + 1;
        let trimmed = line.trim_end();
        if let Some(code) = trimmed.strip_suffix(FENCE) {
            // The start of other code on its own line.
            if code.trim_start().starts_with(FENCE) {
                return None;
            }
            let code = body[code_start..line_start + code.len()].trim_end();
            // Keeps the indent of the first line.
            let code = code.trim_start_matches(['\n', '\r']);
            return found(code).then_some((code, next));
        }
        if line.starts_with(FENCE) {
            return None;
        }
        line_start = next;
    }
    None
}

/// Where code between fences is: the whole block, and the code in it.
pub fn code_blocks(body: &str) -> Vec<(Range<usize>, Range<usize>)> {
    let mut blocks = Vec::new();
    let mut at = 0;
    while at < body.len() {
        if let Some((code, next)) = fenced(body, at) {
            // Both are parts of the same text.
            let start = code.as_ptr() as usize - body.as_ptr() as usize;
            blocks.push((at..(next - 1).min(body.len()), start..start + code.len()));
            at = next;
        } else {
            at = body[at..]
                .find('\n')
                .map_or(body.len(), |length| at + length + 1);
        }
    }
    blocks
}

/// The text without marks, for places that show a message in passing.
pub fn plain_text(body: &str) -> String {
    let mut plain = String::with_capacity(body.len());
    for block in parse(body) {
        if !plain.is_empty() {
            plain.push('\n');
        }
        match block.kind {
            BlockKind::Item {
                bullet: Bullet::Dot,
                ..
            } => plain.push_str("• "),
            BlockKind::Item {
                bullet: Bullet::Number(number),
                ..
            } => {
                plain.push_str(&number.to_string());
                plain.push_str(". ");
            }
            BlockKind::Paragraph | BlockKind::Code => {}
        }
        plain.push_str(&block.text);
    }
    plain
}

/// The same text for a place with room for only one line.
pub fn one_line(body: &str) -> String {
    let plain = plain_text(body);
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The styled parts, with a letter for each look.
    fn looks(body: &str) -> Vec<(String, String)> {
        let blocks = parse(body);
        let parts = blocks.iter().flat_map(|block| {
            block.looks.iter().map(|(range, look)| {
                let name = match look {
                    Look::Code => "c".to_owned(),
                    Look::Text(emphasis) => [
                        (emphasis.bold, 'b'),
                        (emphasis.italic, 'i'),
                        (emphasis.struck, 's'),
                    ]
                    .iter()
                    .filter_map(|(is_on, letter)| is_on.then_some(*letter))
                    .collect(),
                };
                (name, block.text[range.clone()].to_owned())
            })
        });
        parts.collect()
    }

    fn owned(parts: &[(&str, &str)]) -> Vec<(String, String)> {
        let parts = parts.iter();
        parts
            .map(|(look, text)| ((*look).to_owned(), (*text).to_owned()))
            .collect()
    }

    #[test]
    fn marks_become_looks() {
        let body = "*Penting:* baca _dulu_, ~batal~ `cargo *run*`.";
        assert_eq!(
            looks(body),
            owned(&[
                ("b", "Penting:"),
                ("i", "dulu"),
                ("s", "batal"),
                ("c", "cargo *run*"),
            ])
        );
        assert_eq!(plain_text(body), "Penting: baca dulu, batal cargo *run*.");
    }

    #[test]
    fn marks_can_be_inside_each_other() {
        assert_eq!(
            looks("*tebal _dan miring_ lagi*"),
            owned(&[("b", "tebal "), ("bi", "dan miring"), ("b", " lagi")])
        );
        assert_eq!(
            looks("*pakai `a*` ya*"),
            owned(&[("b", "pakai "), ("c", "a*"), ("b", " ya"),])
        );
        assert_eq!(looks("*buka ` ya*"), owned(&[("b", "buka ` ya")]));
    }

    #[test]
    fn ordinary_text_keeps_its_characters() {
        for body in [
            "5 * 3 * 2 dan 5*3*2",
            "nama_file_baru.txt",
            "*tidak ditutup",
            "a * * b",
            "**",
            "****",
            "``",
            "` `",
            "~",
            "https://contoh.id/_a_/*b*?c=~d~",
            "```tidak ditutup",
            "``````",
            "-",
            "- ",
            "2026. Tahun baru",
            "-5 derajat",
            "satu *dua\ntiga* empat",
            "",
            "é*",
            "scp ~/foto.zip server:~/backup",
            "\u{af}\\_(ツ)_/\u{af}",
            "Siap ^_^ makasih ^_^",
            "(*) wajib diisi, (*) opsional",
            "unggah (*.jpg/*.png)",
            "SELECT *, COUNT(*) FROM t",
            "(a+b)*(c+d)*(e+f)",
            "__init__ dan __main__",
            "sekitar ~5 orang, bukan ~6",
            "capek -_- banget -_-",
            "(-_-) hmm (-_-)",
            "Wah *_* keren *_*",
            "lucu *-* ya *-*",
        ] {
            assert_eq!(plain_text(body), body);
            assert_eq!(looks(body), [], "{body}");
        }
    }

    #[test]
    fn marks_work_around_punctuation_and_addresses() {
        assert_eq!(
            looks(
                "\u{201c}*(WIB)*\u{201d}, (_ya_)! *@Dewi?* *https://a.id/b_c*, _lihat https://a.id/a_/b_c dulu_"
            ),
            owned(&[
                ("b", "(WIB)"),
                ("i", "ya"),
                ("b", "@Dewi?"),
                ("b", "https://a.id/b_c"),
                ("i", "lihat https://a.id/a_/b_c dulu"),
            ])
        );
        assert_eq!(
            looks("*https://a.id/*, 👍*Siap*👍"),
            owned(&[("b", "https://a.id/"), ("b", "Siap")])
        );
        assert_eq!(
            looks("```a``` dan ```b*c*```"),
            owned(&[("c", "a"), ("c", "b*c*")])
        );
    }

    #[test]
    fn code_ends_at_its_own_fence() {
        let body = "```npm run dev``` untuk mulai\nlalu *cek*\n```npm test```";
        let blocks = parse(body);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].text, "npm run dev untuk mulai\nlalu cek");
        assert_eq!(blocks[1].kind, BlockKind::Code);
        assert_eq!(parse("```a\n```b\nc\n```")[0].text, "```a");

        assert_eq!(plain_text("```Rust\nfn main() {}\n```"), "fn main() {}");
        assert_eq!(plain_text("```\r\n  a\r\n```\r\nb"), "  a\nb");
        assert_eq!(plain_text("```halo\ndunia```"), "halo\ndunia");
        assert_eq!(plain_text("```rust\n```"), "```rust\n```");
        assert_eq!(one_line("cek:\n- *satu*\n- dua"), "cek: • satu • dua");
    }

    #[test]
    fn lines_become_blocks() {
        let body = "Agenda:\nbesok\n\n- satu\n  - *dua*\n3) tiga\n\nSelesai\n```\nfn main() {\n    a*b*c\n}\n```\nakhir";
        let blocks = parse(body);
        let kinds: Vec<_> = blocks
            .iter()
            .map(|block| (block.kind, block.text.as_str()))
            .collect();
        let item = |bullet, level| BlockKind::Item { bullet, level };
        assert_eq!(
            kinds,
            [
                (BlockKind::Paragraph, "Agenda:\nbesok"),
                (item(Bullet::Dot, 0), "satu"),
                (item(Bullet::Dot, 1), "dua"),
                (item(Bullet::Number(3), 0), "tiga"),
                (BlockKind::Paragraph, "Selesai"),
                (BlockKind::Code, "fn main() {\n    a*b*c\n}"),
                (BlockKind::Paragraph, "akhir"),
            ]
        );
        assert_eq!(parse("```satu baris```")[0].kind, BlockKind::Code);
    }

    #[test]
    fn looks_stay_on_character_boundaries() {
        let alphabet = [
            "*", "_", "~", "`", " ", "é", "a", "\n", "-", "1.", "```", "👍", "h", "\t",
        ];
        let mut seed = 7_usize;
        for _ in 0..20_000 {
            let mut body = String::new();
            for _ in 0..12 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                body.push_str(alphabet[(seed >> 16) % alphabet.len()]);
            }
            let blocks = parse(&body);
            assert_ne!(blocks, [], "{body:?}");
            for block in blocks {
                let mut end = 0;
                for (range, _) in block.looks {
                    assert!(range.start >= end && range.start < range.end, "{body:?}");
                    assert!(block.text.get(range.clone()).is_some(), "{body:?}");
                    end = range.end;
                }
            }
        }
    }

    #[test]
    fn a_long_line_of_marks_is_read_quickly() {
        let started = std::time::Instant::now();
        for part in [
            "*a ",
            "_a ",
            "`` ",
            "*a `",
            "*_~a ",
            "``` a ",
            "```a\n",
            "*https://a ",
            "```\na\n",
            "*- ",
            "*_ ",
        ] {
            parse(&part.repeat(20_000));
        }
        assert!(started.elapsed().as_secs() < 5);
    }
}
