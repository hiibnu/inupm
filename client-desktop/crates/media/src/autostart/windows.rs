//! The list of programs in the registry that Windows starts for a person. Task Manager
//! keeps beside it what they switched off there.

use std::{io, ptr::from_mut};

use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR},
        System::Registry::{
            HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
            RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

/// The key that both lists are below.
pub type Place = String;

const NAME: PCWSTR = w!("inupm");
/// Windows does not start a longer one, in units of UTF-16.
const LONGEST: usize = 260;

#[allow(clippy::unnecessary_wraps, reason = "as on the other systems")]
pub fn place() -> Option<Place> {
    Some(r"Software\Microsoft\Windows\CurrentVersion".into())
}

fn started(place: &str) -> HSTRING {
    HSTRING::from(format!(r"{place}\Run"))
}

fn allowed(place: &str) -> HSTRING {
    HSTRING::from(format!(r"{place}\Explorer\StartupApproved\Run"))
}

pub fn entry(program: &str, argument: &str) -> String {
    format!("\"{program}\" {argument}")
}

/// The entry, unless Task Manager switched it off: the first byte is odd then.
pub fn read(place: &str) -> io::Result<Option<String>> {
    let choice = value(&allowed(place), RRF_RT_REG_BINARY)?;
    if choice.is_some_and(|it| it.first().is_some_and(|it| it % 2 == 1)) {
        return Ok(None);
    }
    let entry = value(&started(place), RRF_RT_REG_SZ)?;
    Ok(entry.map(|bytes| {
        let (pairs, _) = bytes.as_chunks::<2>();
        let units = pairs.iter().map(|it| u16::from_le_bytes(*it));
        let units: Vec<_> = units.take_while(|it| *it != 0).collect();
        String::from_utf16_lossy(&units)
    }))
}

pub fn write(place: &str, entry: &str) -> io::Result<()> {
    let units: Vec<u16> = entry.encode_utf16().chain([0]).collect();
    if units.len() > LONGEST {
        return Err(io::ErrorKind::InvalidFilename.into());
    }
    let size = u32::try_from(size_of_val(units.as_slice())).map_err(io::Error::other)?;
    let data = Some(units.as_ptr().cast());
    // SAFETY: `data` has `size` bytes, and everything lives until it returns.
    #[expect(unsafe_code, reason = "the registry has no other way in")]
    let written = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &started(place),
            NAME,
            REG_SZ.0,
            data,
            size,
        )
    };
    check(written)?;
    // Otherwise what was switched off in Task Manager stays off.
    forget(&allowed(place))
}

pub fn remove(place: &str) -> io::Result<()> {
    forget(&started(place))?;
    forget(&allowed(place))
}

fn forget(key: &HSTRING) -> io::Result<()> {
    // SAFETY: Both names live until it returns.
    #[expect(unsafe_code, reason = "the registry has no other way in")]
    let forgotten = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, NAME) };
    if forgotten == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(forgotten)
}

fn value(key: &HSTRING, kind: REG_ROUTINE_FLAGS) -> io::Result<Option<Vec<u8>>> {
    let mut size = 0;
    // SAFETY: Without a place for the data it only says how long that is.
    #[expect(unsafe_code, reason = "the registry has no other way in")]
    let found = unsafe {
        let size = Some(from_mut(&mut size));
        RegGetValueW(HKEY_CURRENT_USER, key, NAME, kind, None, None, size)
    };
    if found == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    check(found)?;
    let mut bytes = vec![0_u8; usize::try_from(size).map_err(io::Error::other)?];
    // SAFETY: `bytes` has room for `size` bytes, and it writes no more than that.
    #[expect(unsafe_code, reason = "the registry has no other way in")]
    let read = unsafe {
        let (data, size) = (bytes.as_mut_ptr().cast(), from_mut(&mut size));
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            NAME,
            kind,
            None,
            Some(data),
            Some(size),
        )
    };
    check(read)?;
    bytes.truncate(usize::try_from(size).map_err(io::Error::other)?);
    Ok(Some(bytes))
}

fn check(told: WIN32_ERROR) -> io::Result<()> {
    if told.is_ok() {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(told.0.cast_signed()))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use windows::Win32::System::Registry::{REG_BINARY, RegDeleteTreeW};

    /// A key of this test alone, which Windows never looks at.
    pub fn place() -> Place {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or_default().replace("::", "-");
        format!(r"Software\inupm-test-{}-{name}", std::process::id())
    }

    pub fn switch_off_elsewhere(place: &str) {
        let choice = [3_u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let data = Some(choice.as_ptr().cast());
        // SAFETY: `data` has 12 bytes, and everything lives until it returns.
        #[expect(unsafe_code, reason = "the registry has no other way in")]
        let written = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &allowed(place),
                NAME,
                REG_BINARY.0,
                data,
                12,
            )
        };
        check(written).expect("writable");
    }

    pub fn clean(place: &str) {
        // SAFETY: The name lives until it returns.
        #[expect(unsafe_code, reason = "the registry has no other way in")]
        let cleaned = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(place)) };
        check(cleaned).expect("it is there");
    }

    #[test]
    fn windows_is_never_given_more_than_it_starts() {
        let long = entry(&"a".repeat(LONGEST), "--background");
        assert!(write(&place(), &long).is_err());
    }
}
