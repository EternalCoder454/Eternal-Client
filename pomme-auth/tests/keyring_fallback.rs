//! Eternal: with no Secret Service to reach, the keyring store keeps keys
//! in its private fallback file and reads them back. Its own test binary:
//! it changes the process's environment and data folder.
#![cfg(all(feature = "keyring", target_os = "linux"))]

use pomme_auth::{KeyringStore, SecretStore};

#[test]
fn a_refused_keyring_falls_back_to_the_file() {
    let root = std::env::temp_dir().join(format!("pomme-auth-fallback-{}", std::process::id()));
    pomme_dirs::set_root(root.clone());
    // SAFETY: this binary's only test, before any thread reads the
    // environment.
    unsafe {
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent");
    }
    KeyringStore.write("eternal-test-key", "value");
    assert_eq!(KeyringStore.read("eternal-test-key").as_deref(), Some("value"));
    assert!(root.join("accounts-fallback.json").is_file());
    std::fs::remove_dir_all(root).unwrap();
}
