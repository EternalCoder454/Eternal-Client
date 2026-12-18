//! Where accounts and refresh tokens are kept: string values by key.

use std::collections::HashMap;
use std::path::PathBuf;

pub trait SecretStore: Send + Sync {
    fn read(&self, key: &str) -> Option<String>;
    fn write(&self, key: &str, value: &str);
}

/// The OS credential store, under the old launcher's service name so the
/// accounts it saved still load.
#[cfg(feature = "keyring")]
pub struct KeyringStore;

#[cfg(feature = "keyring")]
const KEYRING_SERVICE: &str = "pomme-launcher";

/// Eternal: where a key goes when the credential store refuses it: Linux
/// without a Secret Service (minimal window managers, KWallet off), or
/// Windows Credential Manager's 2560-byte limit, which a second account's
/// tokens pass. Ignoring the refusal signed the player out at every start.
/// In the data folder, so the launcher and the game share it.
#[cfg(feature = "keyring")]
fn fallback() -> FileStore {
    FileStore {
        path: pomme_dirs::layout().root().join("accounts-fallback.json"),
    }
}

#[cfg(feature = "keyring")]
impl SecretStore for KeyringStore {
    fn read(&self, key: &str) -> Option<String> {
        keyring::Entry::new(KEYRING_SERVICE, key)
            .ok()
            .and_then(|entry| entry.get_password().ok())
            .or_else(|| fallback().read(key))
    }

    fn write(&self, key: &str, value: &str) {
        let entry = keyring::Entry::new(KEYRING_SERVICE, key);
        let stored = match &entry {
            Ok(entry) => entry.set_password(value).map_err(|e| e.to_string()),
            Err(error) => Err(error.to_string()),
        };
        match stored {
            Ok(()) => fallback().remove(key),
            Err(error) => {
                tracing::warn!(
                    "The system's credential store refused the sign-in ({error}); keeping it in a private file"
                );
                // An older value left there would be read first.
                if let Ok(entry) = entry {
                    let _ = entry.delete_credential();
                }
                fallback().write(key, value);
            }
        }
    }
}

/// A JSON file of every key, for platforms without an OS credential store
/// (Android, inside the app's private storage).
pub struct FileStore {
    pub path: PathBuf,
}

impl FileStore {
    /// Drops `key`, if the file has it.
    pub fn remove(&self, key: &str) {
        let mut entries = self.entries();
        if entries.remove(key).is_some() {
            self.save(&entries);
        }
    }

    fn entries(&self) -> HashMap<String, String> {
        let Ok(bytes) = std::fs::read(&self.path) else {
            return HashMap::new();
        };
        let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
        match serde_json::from_slice(json) {
            Ok(entries) => entries,
            Err(error) => {
                // Eternal: the next sign-in saves over this file, so the
                // accounts it held are copied aside first.
                let mut kept = self.path.as_os_str().to_owned();
                kept.push(".unreadable");
                let kept = PathBuf::from(kept);
                if !kept.exists() {
                    let _ = std::fs::copy(&self.path, &kept);
                }
                tracing::warn!(
                    "The account file is unreadable ({error}); kept as {}",
                    kept.display()
                );
                HashMap::new()
            }
        }
    }
}

impl SecretStore for FileStore {
    fn read(&self, key: &str) -> Option<String> {
        self.entries().remove(key)
    }

    fn write(&self, key: &str, value: &str) {
        let mut entries = self.entries();
        entries.insert(key.to_owned(), value.to_owned());
        self.save(&entries);
    }
}

impl FileStore {
    fn save(&self, entries: &HashMap<String, String>) {
        if let Ok(json) = serde_json::to_vec(entries) {
            if let Some(dir) = self.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // Through a temp file, so a crash mid-write can't lose every
            // account.
            // Eternal: a name per process, as the launcher shares this file,
            // and the rename retried while an antivirus holds the new file.
            let mut tmp = self.path.as_os_str().to_owned();
            tmp.push(format!(".{}.part", std::process::id()));
            let tmp = PathBuf::from(tmp);
            if write_private(&tmp, &json).is_ok() {
                for attempt in 0..25 {
                    match std::fs::rename(&tmp, &self.path) {
                        Ok(()) => return,
                        Err(_) if attempt < 24 => {
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                        Err(e) => {
                            tracing::warn!("Couldn't save the account file: {e}");
                            let _ = std::fs::remove_file(&tmp);
                        }
                    }
                }
            }
        }
    }
}

/// Eternal: `bytes` into a new `path` only this user can read, as it holds
/// tokens; made so from the start, not changed after writing.
fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let _ = std::fs::remove_file(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::{FileStore, SecretStore};

    #[test]
    fn file_store_removes_a_key_and_stays_private() {
        let dir = std::env::temp_dir().join(format!("pomme-auth-rm-{}", std::process::id()));
        let store = FileStore {
            path: dir.join("accounts.json"),
        };
        store.write("a", "1");
        store.write("b", "2");
        store.remove("a");
        assert_eq!(store.read("a"), None);
        assert_eq!(store.read("b").as_deref(), Some("2"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&store.path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn file_store_keeps_each_key() {
        let dir = std::env::temp_dir().join(format!("pomme-auth-{}", std::process::id()));
        let store = FileStore {
            path: dir.join("accounts.json"),
        };
        assert_eq!(store.read("a"), None);
        store.write("a", "1");
        store.write("b", "2");
        store.write("a", "3");
        assert_eq!(store.read("a").as_deref(), Some("3"));
        assert_eq!(store.read("b").as_deref(), Some("2"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
