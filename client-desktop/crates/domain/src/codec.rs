//! How data becomes bytes and comes back. Every value of a record is written
//! with the name of its field, so a file outlives changes of the code: what a
//! file does not name gets its default, and what this version does not know is
//! skipped. [`stored!`](crate::codec::stored) lists the fields of a record
//! once, and does not compile when one is missing.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    hash::Hash,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The bytes make no sense.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Damage;

pub(crate) type Read<T> = Result<T, Damage>;

/// Threads and quotes go only a few levels deep, so more means damage.
const DEEPEST: usize = 64;
/// The bytes of all records around a value. Reading a record takes several
/// times its size of the stack, and a thread in the background has little of
/// it. Real data stays far below, also with a workspace in another one.
const MOST_AROUND: usize = 16 * 1024;

/// Lets tests read other numbers than a file has.
#[cfg(test)]
pub(crate) mod bend {
    use std::cell::RefCell;

    type Bend = Box<dyn FnMut(u64) -> u64>;

    thread_local! {
        static BEND: RefCell<Option<Bend>> = const { RefCell::new(None) };
    }

    pub fn bent(number: u64) -> u64 {
        BEND.with_borrow_mut(|bend| bend.as_mut().map_or(number, |bend| bend(number)))
    }

    /// Reads something while every number goes through `bend`.
    pub fn with<T>(bend: impl FnMut(u64) -> u64 + 'static, read: impl FnOnce() -> T) -> T {
        BEND.set(Some(Box::new(bend)));
        let value = read();
        BEND.set(None);
        value
    }
}

/// Something that can be kept in a file.
pub(crate) trait Stored: Sized {
    fn write(&self, out: &mut Writer);

    fn read(from: &mut Reader<'_>) -> Read<Self>;

    /// What a file means that does not mention it.
    fn blank() -> Option<Self> {
        None
    }

    /// Whether it is the same as [`Self::blank`], and needs no mention.
    fn is_blank(&self) -> bool {
        false
    }
}

/// Files that exist only in memory, by the name they get on the disk.
/// `None` means that the file is there already.
pub(crate) type Kept = BTreeMap<Arc<str>, Option<Arc<[u8]>>>;

pub(crate) struct Writer {
    bytes: Vec<u8>,
    /// By address, because every name is a constant of the program. The same
    /// name twice does no harm.
    ids: HashMap<(usize, usize), u32>,
    names: Vec<&'static str>,
    /// Where files belong that were pasted.
    files: PathBuf,
    pub kept: Kept,
}

impl Writer {
    pub fn new(files: &Path) -> Self {
        Self {
            bytes: Vec::new(),
            ids: HashMap::new(),
            names: Vec::new(),
            files: files.to_owned(),
            kept: Kept::new(),
        }
    }

    pub fn files(&self) -> &Path {
        &self.files
    }

    /// The names that were used, then everything else.
    pub fn finish(self) -> (Vec<u8>, Kept) {
        let mut head = Self::new(&self.files);
        head.number(self.names.len() as u64);
        for name in &self.names {
            head.raw(name.as_bytes());
        }
        head.bytes.extend(self.bytes);
        (head.bytes, self.kept)
    }

    pub fn number(&mut self, mut number: u64) {
        while number >= 0x80 {
            self.bytes.push(number.to_le_bytes()[0] | 0x80);
            number >>= 7;
        }
        self.bytes.push(number.to_le_bytes()[0]);
    }

    pub fn raw(&mut self, bytes: &[u8]) {
        self.number(bytes.len() as u64);
        self.bytes.extend_from_slice(bytes);
    }

    /// Writes the name of a field or a variant.
    pub fn name(&mut self, name: &'static str) {
        let names = &mut self.names;
        let key = (name.as_ptr().addr(), name.len());
        let id = *self.ids.entry(key).or_insert_with(|| {
            names.push(name);
            u32::try_from(names.len()).unwrap_or(u32::MAX)
        });
        self.number(id.into());
    }

    pub fn field<T: Stored>(&mut self, name: &'static str, value: &T) {
        if !value.is_blank() {
            self.always(name, value);
        }
    }

    pub fn always<T: Stored>(&mut self, name: &'static str, value: &T) {
        self.name(name);
        // Nearly every length fits into the one byte that waits for it.
        let start = self.bytes.len();
        self.bytes.push(0);
        value.write(self);
        let mut length = self.bytes.len() - start - 1;
        if let Ok(short) = u8::try_from(length)
            && short < 0x80
        {
            self.bytes[start] = short;
            return;
        }
        let mut digits = Vec::with_capacity(5);
        while length >= 0x80 {
            digits.push(length.to_le_bytes()[0] | 0x80);
            length >>= 7;
        }
        digits.push(length.to_le_bytes()[0]);
        self.bytes.splice(start..=start, digits);
    }

    /// Ends the fields of a record or a variant.
    pub fn end(&mut self) {
        self.bytes.push(0);
    }
}

pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    names: Vec<&'a str>,
    depth: usize,
    /// See [`MOST_AROUND`].
    around: usize,
    /// See [`Writer::files`].
    files: &'a Path,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8], files: &'a Path) -> Read<Self> {
        let mut reader = Self {
            bytes,
            at: 0,
            names: Vec::new(),
            depth: 0,
            around: 0,
            files,
        };
        for _ in 0..reader.number()? {
            let name = str::from_utf8(reader.raw()?).map_err(|_| Damage)?;
            reader.names.push(name);
        }
        Ok(reader)
    }

    pub fn files(&self) -> &Path {
        self.files
    }

    #[cfg(test)]
    pub fn take_names(&mut self) -> Vec<&'a str> {
        std::mem::take(&mut self.names)
    }

    pub fn is_done(&self) -> bool {
        self.at == self.bytes.len()
    }

    fn byte(&mut self) -> Read<u8> {
        let byte = *self.bytes.get(self.at).ok_or(Damage)?;
        self.at += 1;
        Ok(byte)
    }

    pub fn number(&mut self) -> Read<u64> {
        let mut number = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            let part = u64::from(byte & 0x7F);
            if part << shift >> shift != part {
                return Err(Damage);
            }
            number |= part << shift;
            if byte < 0x80 {
                return Ok(number);
            }
        }
        Err(Damage)
    }

    /// A number that means something to the workspace, not to this file.
    pub fn value_number(&mut self) -> Read<u64> {
        let number = self.number()?;
        #[cfg(test)]
        let number = bend::bent(number);
        Ok(number)
    }

    fn length(&mut self) -> Read<usize> {
        usize::try_from(self.number()?).map_err(|_| Damage)
    }

    pub fn raw(&mut self) -> Read<&'a [u8]> {
        let end = self.end_after_length()?;
        let raw = &self.bytes[self.at..end];
        self.at = end;
        Ok(raw)
    }

    fn end_after_length(&mut self) -> Read<usize> {
        let length = self.length()?;
        let end = self.at.checked_add(length).ok_or(Damage)?;
        if end <= self.bytes.len() {
            Ok(end)
        } else {
            Err(Damage)
        }
    }

    /// The name that [`Writer::name`] wrote, or nothing at the end of a record.
    fn next_name(&mut self) -> Read<Option<&'a str>> {
        let id = self.length()?;
        let Some(ix) = id.checked_sub(1) else {
            return Ok(None);
        };
        self.names.get(ix).copied().map(Some).ok_or(Damage)
    }

    pub fn variant(&mut self) -> Read<&'a str> {
        self.next_name()?.ok_or(Damage)
    }

    /// The next field of a record, and where its value ends.
    pub fn next_field(&mut self) -> Read<Option<(&'a str, usize)>> {
        let Some(name) = self.next_name()? else {
            return Ok(None);
        };
        Ok(Some((name, self.end_after_length()?)))
    }

    /// Reads a value that has to end at a place.
    pub fn value<T: Stored>(&mut self, end: usize) -> Read<Option<T>> {
        let value = T::read(self)?;
        if self.at == end {
            Ok(Some(value))
        } else {
            Err(Damage)
        }
    }

    pub fn skip_to(&mut self, end: usize) {
        self.at = end;
    }

    /// Reads something that may hold others of its kind.
    pub fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> Read<T>) -> Read<T> {
        self.depth += 1;
        self.around += size_of::<T>();
        if self.depth > DEEPEST || self.around > MOST_AROUND {
            return Err(Damage);
        }
        let value = read(self)?;
        self.depth -= 1;
        self.around -= size_of::<T>();
        Ok(value)
    }
}

/// One value as letters and digits, for a file of plain lines.
pub(crate) fn to_line<T: Stored>(value: &T) -> String {
    let mut out = Writer::new(Path::new(""));
    value.write(&mut out);
    let (bytes, _) = out.finish();
    bytes.iter().fold(String::new(), |mut line, byte| {
        for half in [byte >> 4, byte & 0xF] {
            line.extend(char::from_digit(half.into(), 16));
        }
        line
    })
}

/// Reads what [`to_line`] wrote.
pub(crate) fn from_line<T: Stored>(line: &str) -> Option<T> {
    let digits: Option<Vec<_>> = line.chars().map(|it| it.to_digit(16)).collect();
    let digits = digits?;
    let (pairs, rest) = digits.as_chunks::<2>();
    let bytes = pairs
        .iter()
        .map(|[high, low]| u8::try_from(high << 4 | low).ok());
    let bytes: Vec<u8> = bytes.collect::<Option<_>>().filter(|_| rest.is_empty())?;
    let mut reader = Reader::new(&bytes, Path::new("")).ok()?;
    let value = T::read(&mut reader).ok()?;
    reader.is_done().then_some(value)
}

/// Keeps records and enums, given the names of all their fields and variants.
/// The fields of a tuple get a name here. A field can say what it is in a file
/// that does not mention it (`name = value`), and what follows `except` is
/// never written. A value that fails the check after `if`
/// is damaged.
macro_rules! stored {
    (@default $field:ident) => {
        $crate::codec::Stored::blank().ok_or($crate::codec::Damage)?
    };
    (@default $field:ident $default:expr) => {
        $default
    };
    (@sound) => {
        |_| true
    };
    (@sound $is_sound:expr) => {
        $is_sound
    };
    (@write $out:ident $field:ident) => {
        $out.field(stringify!($field), $field)
    };
    // Nothing would mean the default, so also a blank value has to be written.
    (@write $out:ident $field:ident $default:expr) => {
        $out.always(stringify!($field), $field)
    };
    (@read $from:ident, $($field:ident $(= $default:expr)?),*) => {
        $(let mut $field = None;)*
        while let Some((name, end)) = $from.next_field()? {
            _ = name;
            $(
                if name == stringify!($field) {
                    $field = $from.value(end)?;
                    continue;
                }
            )*
            $from.skip_to(end);
        }
        $(
            let $field = match $field {
                Some(value) => value,
                None => $crate::codec::stored!(@default $field $($default)?),
            };
        )*
    };
    ($(struct $name:ident {
        $($field:ident $(= $default:expr)?),* $(,)?
    } $(except { $($left:ident = $value:expr),* $(,)? })? $(if ($is_sound:expr))?)*) => {$(
        impl $crate::codec::Stored for $name {
            fn write(&self, out: &mut $crate::codec::Writer) {
                // Without `..`, so that a new field has to be listed.
                let Self { $($field,)* $($($left: _,)*)? } = self;
                $($crate::codec::stored!(@write out $field $($default)?);)*
                out.end();
            }

            fn read(from: &mut $crate::codec::Reader<'_>) -> $crate::codec::Read<Self> {
                from.nested(|from| {
                    $crate::codec::stored!(@read from, $($field $(= $default)?),*);
                    let is_sound: fn(&Self) -> bool = $crate::codec::stored!(@sound $($is_sound)?);
                    let record = Self { $($field,)* $($($left: $value,)*)? };
                    is_sound(&record).then_some(record).ok_or($crate::codec::Damage)
                })
            }
        }
    )*};
    ($(enum $name:ident {
        $($variant:ident
            $(($($part:ident),* $(,)?))?
            $({ $($field:ident),* $(,)? })?),* $(,)?
    } $(if ($is_sound:expr))?)*) => {$(
        impl $crate::codec::Stored for $name {
            fn write(&self, out: &mut $crate::codec::Writer) {
                // Without `_`, so that a new variant has to be listed.
                match self {
                    $(Self::$variant $(($($part),*))? $({ $($field),* })? => {
                        out.name(stringify!($variant));
                        $($(out.field(stringify!($part), $part);)*)?
                        $($(out.field(stringify!($field), $field);)*)?
                    })*
                }
                out.end();
            }

            fn read(from: &mut $crate::codec::Reader<'_>) -> $crate::codec::Read<Self> {
                from.nested(|from| {
                    let variant = from.variant()?;
                    let is_sound: fn(&Self) -> bool = $crate::codec::stored!(@sound $($is_sound)?);
                    $(
                        if variant == stringify!($variant) {
                            $crate::codec::stored!(@read from, $($($part),*)? $($($field),*)?);
                            let value = Self::$variant $(($($part),*))? $({ $($field),* })?;
                            return is_sound(&value).then_some(value).ok_or($crate::codec::Damage);
                        }
                    )*
                    Err($crate::codec::Damage)
                })
            }
        }
    )*};
}
pub(crate) use stored;

macro_rules! numbers {
    ($($type:ty),*) => {$(
        impl Stored for $type {
            fn write(&self, out: &mut Writer) {
                out.number((*self).into());
            }

            fn read(from: &mut Reader<'_>) -> Read<Self> {
                from.value_number()?.try_into().map_err(|_| Damage)
            }

            fn blank() -> Option<Self> {
                Some(0)
            }

            fn is_blank(&self) -> bool {
                *self == 0
            }
        }
    )*};
}

numbers!(u8, u32, u64);

impl Stored for usize {
    fn write(&self, out: &mut Writer) {
        out.number(*self as u64);
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        usize::try_from(from.value_number()?).map_err(|_| Damage)
    }

    fn blank() -> Option<Self> {
        Some(0)
    }

    fn is_blank(&self) -> bool {
        *self == 0
    }
}

impl Stored for i64 {
    fn write(&self, out: &mut Writer) {
        // Small numbers stay short, also below zero.
        out.number(((self << 1) ^ (self >> 63)).cast_unsigned());
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        let number = from.value_number()?;
        Ok((number >> 1).cast_signed() ^ -(number & 1).cast_signed())
    }

    fn blank() -> Option<Self> {
        Some(0)
    }

    fn is_blank(&self) -> bool {
        *self == 0
    }
}

impl Stored for f32 {
    fn write(&self, out: &mut Writer) {
        out.number(self.to_bits().into());
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        let number = Self::from_bits(u32::read(from)?);
        number.is_finite().then_some(number).ok_or(Damage)
    }
}

impl Stored for bool {
    fn write(&self, out: &mut Writer) {
        out.number((*self).into());
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        match from.number()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Damage),
        }
    }

    fn blank() -> Option<Self> {
        Some(false)
    }

    fn is_blank(&self) -> bool {
        !self
    }
}

impl Stored for Arc<str> {
    fn write(&self, out: &mut Writer) {
        out.raw(self.as_bytes());
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        let words = str::from_utf8(from.raw()?).map_err(|_| Damage)?;
        Ok(words.into())
    }

    fn blank() -> Option<Self> {
        Some("".into())
    }

    fn is_blank(&self) -> bool {
        self.is_empty()
    }
}

impl Stored for String {
    fn write(&self, out: &mut Writer) {
        out.raw(self.as_bytes());
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        let words = str::from_utf8(from.raw()?).map_err(|_| Damage)?;
        Ok(words.into())
    }

    fn blank() -> Option<Self> {
        Some(Self::new())
    }

    fn is_blank(&self) -> bool {
        self.is_empty()
    }
}

impl Stored for Arc<[u8]> {
    fn write(&self, out: &mut Writer) {
        out.raw(self);
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        Ok(from.raw()?.into())
    }
}

macro_rules! pointers {
    ($($pointer:ident),*) => {$(
        impl<T: Stored> Stored for $pointer<T> {
            fn write(&self, out: &mut Writer) {
                T::write(self, out);
            }

            fn read(from: &mut Reader<'_>) -> Read<Self> {
                T::read(from).map(Self::new)
            }
        }
    )*};
}

pointers!(Arc, Box);

impl<T: Stored> Stored for Option<T> {
    fn write(&self, out: &mut Writer) {
        self.is_some().write(out);
        if let Some(value) = self {
            value.write(out);
        }
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        bool::read(from)?.then(|| T::read(from)).transpose()
    }

    fn blank() -> Option<Self> {
        Some(None)
    }

    fn is_blank(&self) -> bool {
        self.is_none()
    }
}

impl<T: Stored, E: Stored> Stored for Result<T, E> {
    fn write(&self, out: &mut Writer) {
        self.is_ok().write(out);
        match self {
            Ok(value) => value.write(out),
            Err(error) => error.write(out),
        }
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        if bool::read(from)? {
            T::read(from).map(Ok)
        } else {
            E::read(from).map(Err)
        }
    }
}

macro_rules! lists {
    ($($list:ident),*) => {$(
        impl<T: Stored> Stored for $list<T> {
            fn write(&self, out: &mut Writer) {
                self.len().write(out);
                for item in self {
                    item.write(out);
                }
            }

            fn read(from: &mut Reader<'_>) -> Read<Self> {
                // Not made as long as it says before anything was read, because
                // that number may be damaged.
                (0..from.length()?).map(|_| T::read(from)).collect()
            }

            fn blank() -> Option<Self> {
                Some(Self::new())
            }

            fn is_blank(&self) -> bool {
                self.is_empty()
            }
        }
    )*};
}

lists!(Vec, VecDeque);

impl<K, V> Stored for HashMap<K, V>
where
    K: Stored + Copy + Eq + Hash + Ord,
    V: Stored,
{
    fn write(&self, out: &mut Writer) {
        // In the same order every time, so that the same data is the same file.
        let mut entries: Vec<_> = self.iter().collect();
        entries.sort_unstable_by_key(|(key, _)| **key);
        entries.len().write(out);
        for (key, value) in entries {
            key.write(out);
            value.write(out);
        }
    }

    fn read(from: &mut Reader<'_>) -> Read<Self> {
        (0..from.length()?).map(|_| <(K, V)>::read(from)).collect()
    }

    fn blank() -> Option<Self> {
        Some(Self::new())
    }

    fn is_blank(&self) -> bool {
        self.is_empty()
    }
}

macro_rules! tuples {
    ($(($($part:ident $ix:tt),*)),*) => {$(
        impl<$($part: Stored),*> Stored for ($($part,)*) {
            fn write(&self, out: &mut Writer) {
                $(self.$ix.write(out);)*
            }

            fn read(from: &mut Reader<'_>) -> Read<Self> {
                Ok(($($part::read(from)?,)*))
            }
        }
    )*};
}

tuples!((A 0, B 1), (A 0, B 1, C 2));

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    struct Old {
        name: Arc<str>,
        gone: Vec<Kind>,
        size: i64,
    }

    #[derive(Clone, Debug, PartialEq)]
    struct New {
        size: i64,
        name: Arc<str>,
        kind: Kind,
        inner: Option<Box<New>>,
        is_open: bool,
        seen: usize,
    }

    #[derive(Clone, Debug, PartialEq)]
    enum Kind {
        Plain,
        Pair(u32, bool),
        Named { at: u64, words: String },
    }

    stored! {
        struct Old { name, gone, size }
        struct New { size, name, kind = Kind::Plain, inner, is_open = true } except { seen = 7 }
    }

    stored! {
        enum Kind { Plain, Pair(first, second), Named { at, words } }
    }

    fn encode<T: Stored>(value: &T) -> Vec<u8> {
        let mut out = Writer::new(Path::new("/files"));
        value.write(&mut out);
        out.finish().0
    }

    fn decode<T: Stored>(bytes: &[u8]) -> Read<T> {
        let mut from = Reader::new(bytes, Path::new("/files"))?;
        let value = T::read(&mut from)?;
        from.is_done().then_some(value).ok_or(Damage)
    }

    fn deep(levels: usize) -> New {
        let mut value = New {
            size: -3,
            name: "dalam".repeat(60).into(),
            kind: Kind::Pair(300, true),
            inner: None,
            is_open: false,
            seen: 7,
        };
        for _ in 0..levels {
            value = New {
                inner: Some(Box::new(value.clone())),
                kind: Kind::Named {
                    at: u64::MAX,
                    words: "héé".into(),
                },
                ..value
            };
        }
        value
    }

    #[test]
    fn values_come_back() {
        assert_eq!(decode(&encode(&deep(20))), Ok(deep(20)));
        let numbers = vec![(i64::MIN, u64::MAX), (i64::MAX, 0), (-1, 127), (0, 128)];
        assert_eq!(decode(&encode(&numbers)), Ok(numbers));
        let results: Vec<Result<bool, f32>> = vec![Ok(true), Err(-0.5)];
        assert_eq!(decode(&encode(&results)), Ok(results));
        let map: HashMap<u64, Option<u32>> = (0..300).map(|it| (it, None)).collect();
        assert_eq!(decode(&encode(&map)), Ok(map));
    }

    #[test]
    fn a_file_outlives_changes_of_the_code() {
        let old = Old {
            name: "lama".into(),
            gone: vec![Kind::Pair(1, false)],
            size: 12,
        };
        let new = decode::<New>(&encode(&old)).expect("an old file opens");
        let expected = New {
            size: 12,
            name: "lama".into(),
            kind: Kind::Plain,
            inner: None,
            is_open: true,
            seen: 7,
        };
        assert_eq!(new, expected);
    }

    #[test]
    fn damage_is_noticed_and_never_panics() {
        let bytes = encode(&deep(5));
        for length in 0..bytes.len() {
            assert_eq!(decode::<New>(&bytes[..length]), Err(Damage));
        }
        for at in 0..bytes.len() {
            for flip in [0x01, 0x80, 0xFF] {
                let mut bytes = bytes.clone();
                bytes[at] ^= flip;
                // Some changes still make sense here. The sum of the file
                // finds those.
                _ = decode::<New>(&bytes);
            }
        }
        assert_eq!(
            decode::<Vec<u64>>(&[0, 0xFF, 0xFF, 0xFF, 0x7F]),
            Err(Damage)
        );
        assert_eq!(decode::<New>(&encode(&deep(DEEPEST))), Err(Damage));
    }
}
