//! Encrypts saved voices with a key that stays in Windows Credential Manager (PRD 12).

use std::sync::Mutex;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use kural_engine::VoiceLock;

use crate::kural::lock;

const NONCE: usize = 12;

#[derive(Default)]
pub struct VoiceKey(Mutex<Option<[u8; 32]>>);

impl VoiceLock for VoiceKey {
    fn seal(&self, plain: Vec<u8>) -> Option<Vec<u8>> {
        seal(&self.key(true)?, &plain)
    }

    fn unseal(&self, sealed: Vec<u8>) -> Option<Vec<u8>> {
        unseal(&self.key(false)?, &sealed)
    }
}

impl VoiceKey {
    fn key(&self, create: bool) -> Option<[u8; 32]> {
        let mut known = lock(&self.0);
        if known.is_none() {
            *known = match store::read() {
                store::Found::Key(key) => Some(key),
                store::Found::Nothing if create => {
                    let mut key = [0; 32];
                    getrandom::fill(&mut key).ok()?;
                    store::write(&key).then_some(key)
                }
                // A new key would make the saved voices unreadable.
                store::Found::Nothing | store::Found::Refused => None,
            };
        }
        *known
    }
}

fn seal(key: &[u8; 32], plain: &[u8]) -> Option<Vec<u8>> {
    let mut nonce = [0; NONCE];
    getrandom::fill(&mut nonce).ok()?;
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key));
    let mut out = nonce.to_vec();
    out.extend(cipher.encrypt(&Nonce::from(nonce), plain).ok()?);
    Some(out)
}

fn unseal(key: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
    let (nonce, rest) = sealed.split_first_chunk::<NONCE>()?;
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key));
    cipher.decrypt(&Nonce::from(*nonce), rest).ok()
}

#[cfg(windows)]
mod store {
    use windows::Win32::Foundation::ERROR_NOT_FOUND;
    use windows::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW, CredWriteW,
    };
    use windows::core::{PWSTR, w};

    pub enum Found {
        Key([u8; 32]),
        Nothing,
        Refused,
    }

    pub fn read() -> Found {
        let mut found = std::ptr::null_mut();
        // Safety: on success `found` is ours until `CredFree`, and it says its own size.
        unsafe {
            let name = w!("Kural saved voices");
            if let Err(error) = CredReadW(name, CRED_TYPE_GENERIC, None, &mut found) {
                return if error.code() == ERROR_NOT_FOUND.to_hresult() {
                    Found::Nothing
                } else {
                    Found::Refused
                };
            }
            let (data, size) = (
                (*found).CredentialBlob,
                (*found).CredentialBlobSize as usize,
            );
            let key = if data.is_null() {
                None
            } else {
                std::slice::from_raw_parts(data, size).try_into().ok()
            };
            CredFree(found.cast());
            key.map_or(Found::Refused, Found::Key)
        }
    }

    pub fn write(key: &[u8; 32]) -> bool {
        let mut name: Vec<u16> = "Kural saved voices\0".encode_utf16().collect();
        let mut key = *key;
        let item = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(name.as_mut_ptr()),
            CredentialBlobSize: key.len() as u32,
            CredentialBlob: key.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // Safety: everything `item` points to lives through the call.
        unsafe { CredWriteW(&item, 0).is_ok() }
    }
}

/// Kural for Windows is only used on Windows. Elsewhere, no voice is saved.
#[cfg(not(windows))]
mod store {
    #[allow(dead_code)]
    pub enum Found {
        Key([u8; 32]),
        Nothing,
        Refused,
    }
    pub fn read() -> Found {
        Found::Refused
    }
    pub fn write(_: &[u8; 32]) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_with_the_same_key() {
        let sealed = seal(&[1; 32], b"a voice").unwrap();
        assert!(!sealed.windows(7).any(|x| x == b"a voice"));
        assert_eq!(unseal(&[1; 32], &sealed).unwrap(), b"a voice");
        assert!(unseal(&[2; 32], &sealed).is_none());
        assert!(unseal(&[1; 32], b"short").is_none());
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(unseal(&[1; 32], &changed).is_none());
        assert_ne!(seal(&[1; 32], b"a voice").unwrap(), sealed);
    }

    /// Only on GitHub's PC, so that a test never makes a key on someone's own computer.
    #[cfg(windows)]
    #[test]
    fn keeps_the_key_in_windows() {
        if std::env::var_os("CI").is_none() {
            return;
        }
        let sealed = VoiceKey::default().seal(b"a voice".to_vec()).unwrap();
        assert_eq!(VoiceKey::default().unseal(sealed).unwrap(), b"a voice");
    }
}
