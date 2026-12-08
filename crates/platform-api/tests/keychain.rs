//! The system's keychain as a vault of sessions, for real: on macOS the login Keychain,
//! on Linux the Secret Service. Only with the `keychain` feature
//! (`cargo test -p disrupt-platform-api --features keychain --test keychain`), since it
//! writes to the keychain of whoever runs it; under a server's address of its own, and
//! forgotten again.

#![cfg(feature = "keychain")]
#![allow(clippy::unwrap_used, reason = "tests")]

use disrupt_platform_api::{Keychain, Vault};

#[test]
fn a_session_kept_in_the_keychain_should_be_read_back_until_it_is_forgotten() {
    let server = format!("http://keychain-test-{}.invalid:4890", std::process::id());
    let vault = Keychain;

    let before = vault.read(&server);
    vault.keep(&server, "session-1").unwrap();
    vault.keep(&server, "session-2").unwrap();
    let kept = vault.read(&server);
    vault.forget(&server).unwrap();
    let after = vault.read(&server);
    let forgotten_again = vault.forget(&server);

    assert_eq!(before, Ok(None));
    assert_eq!(kept, Ok(Some("session-2".to_owned())));
    assert_eq!(after, Ok(None));
    assert_eq!(forgotten_again, Ok(()));
}
