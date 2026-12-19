//! Wisp's one OpenRouter generic credential, local to this Windows user and machine.
use windows::{
    core::{HRESULT, PCWSTR, PWSTR},
    Win32::{
        Foundation::ERROR_NOT_FOUND,
        Security::Credentials::{
            CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW,
            CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
        },
    },
};

const TARGET: &str = "com.wisp.desktop/OpenRouter";
const ERROR: &str = "vault";

pub fn load() -> Result<Option<String>, &'static str> {
    read(TARGET)
}

pub fn store(key: &str) -> Result<(), &'static str> {
    update(TARGET, key)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn absent(e: &windows::core::Error) -> bool {
    e.code() == HRESULT::from_win32(ERROR_NOT_FOUND.0)
}

struct Allocation(*mut CREDENTIALW);
impl Drop for Allocation {
    fn drop(&mut self) {
        // SAFETY: CredReadW returned one allocation, including the blob.
        unsafe { CredFree(self.0.cast()) };
    }
}

fn read(target: &str) -> Result<Option<String>, &'static str> {
    let name = wide(target);
    let mut ptr = std::ptr::null_mut();
    // SAFETY: name is terminated and lives through the call, ptr is writable.
    if let Err(e) = unsafe { CredReadW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None, &mut ptr) } {
        return if absent(&e) { Ok(None) } else { Err(ERROR) };
    }
    let owned = Allocation(ptr);
    // SAFETY: a successful read keeps the credential valid until CredFree.
    let entry = unsafe { &*owned.0 };
    let size = entry.CredentialBlobSize;
    if size == 0
        || size > CRED_MAX_CREDENTIAL_BLOB_SIZE
        || size % 2 != 0
        || entry.CredentialBlob.is_null()
    {
        return Err(ERROR);
    }
    // SAFETY: use the exact byte count supplied by Windows. No alignment or NUL assumption.
    let bytes = unsafe { std::slice::from_raw_parts(entry.CredentialBlob, size as usize) };
    let words: Vec<_> = bytes
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    let key = String::from_utf16(&words).map_err(|_| ERROR)?;
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(ERROR);
    }
    Ok(Some(key))
}

fn update(target: &str, key: &str) -> Result<(), &'static str> {
    let mut name = wide(target);
    if key.is_empty() {
        // SAFETY: this deletes only the named generic credential. Missing is already cleared.
        return match unsafe { CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(()),
            Err(e) if absent(&e) => Ok(()),
            Err(_) => Err(ERROR),
        };
    }
    if key.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize / 2
        || !key.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(ERROR);
    }
    let mut user = wide("OpenRouter");
    let mut blob: Vec<u16> = key.encode_utf16().collect();
    let entry = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        UserName: PWSTR(user.as_mut_ptr()),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        CredentialBlobSize: (blob.len() * 2) as u32,
        CredentialBlob: blob.as_mut_ptr().cast(),
        ..Default::default()
    };
    // SAFETY: all three buffers are live until the synchronous copy completes.
    unsafe { CredWriteW(&entry, 0) }.map_err(|_| ERROR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_credential_round_trip() {
        // Never use the production credential in a test.
        let name = format!("{TARGET}/test/{}", std::process::id());
        assert_eq!(read(&name).unwrap(), None);
        update(&name, "test-value").unwrap();
        assert_eq!(read(&name).unwrap().as_deref(), Some("test-value"));
        update(&name, "replacement").unwrap();
        assert!(update(&name, "invalid\nvalue").is_err());
        assert_eq!(read(&name).unwrap().as_deref(), Some("replacement"));
        update(&name, "").unwrap();
        update(&name, "").unwrap();
        assert_eq!(read(&name).unwrap(), None);
    }
}
