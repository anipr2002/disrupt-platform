//! The app's accounts on platform servers: one per server, signed in by a code typed on
//! the server's sign-in page (RFC 8628's device flow, which the sign-in service serves
//! as Better Auth's `deviceAuthorization`), kept between runs in a [`Vault`], and
//! signed out of. The engine holds them; the window only ever sees where each stands
//! ([`Standing`]), never a session or a token.
//!
//! Every server reached is asked with the [`Client`] [`Accounts::client`] gives, signed
//! in when an account is. Whatever else must reach the server signed in, such as the
//! reader of its recordings, is told through the [`Reach`] given to [`Accounts::new`]:
//! of each origin as it is signed in to, and as it is signed out of.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::client::{Client, ClientError, Credential, DeviceCode, DevicePoll, normalise_address};

/// Where sessions are kept between runs, by server.
pub trait Vault: Send + Sync {
    /// The session kept for `server`, if any.
    fn read(&self, server: &str) -> Result<Option<String>, String>;
    /// Keeps `session` for `server`, in place of any kept before.
    fn keep(&self, server: &str, session: &str) -> Result<(), String>;
    /// Forgets what is kept for `server`; nothing kept is not an error.
    fn forget(&self, server: &str) -> Result<(), String>;
}

/// A vault that keeps sessions only while the program runs: for tests, and wherever no
/// system keychain is wanted.
#[derive(Debug, Default)]
pub struct MemoryVault(Mutex<HashMap<String, String>>);

impl Vault for MemoryVault {
    fn read(&self, server: &str) -> Result<Option<String>, String> {
        Ok(self.lock().get(server).cloned())
    }

    fn keep(&self, server: &str, session: &str) -> Result<(), String> {
        self.lock().insert(server.to_owned(), session.to_owned());
        Ok(())
    }

    fn forget(&self, server: &str) -> Result<(), String> {
        self.lock().remove(server);
        Ok(())
    }
}

impl MemoryVault {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Told of each origin as it is signed in to, with the client to ask for its tokens,
/// and as it is signed out of, with none.
pub type Reach = Box<dyn Fn(&str, Option<&Client>) + Send + Sync>;

/// Where the app stands with a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Standing {
    /// The server has no sign-in: it answers programs on its own computer, as anyone.
    Open,
    /// Not signed in.
    SignedOut {
        /// Why, when something ended or refused a sign-in.
        problem: Option<String>,
    },
    /// Waiting for a person to type a code on the sign-in service's page.
    Waiting {
        /// The code to type.
        code: String,
        /// The page to type it on, with the code filled in where the service allows.
        page: String,
        /// How many more seconds the code works.
        expires_in: u64,
    },
    /// Signed in as someone with a role in the server's organisation.
    SignedIn {
        /// Their role: `viewer`, `member` or `admin`.
        role: String,
        /// Their email, for a person.
        email: Option<String>,
        /// Their name, or an API key's.
        name: Option<String>,
        /// Something to know, such as that the session could not be kept for next time.
        problem: Option<String>,
    },
}

/// A code a person is to type, and what it is waited on with.
#[derive(Debug, Clone)]
struct Waiting {
    code: DeviceCode,
    service: String,
    until: Instant,
    /// Which wait this is: a poller whose ticket is no longer the server's stops.
    ticket: u64,
}

/// What is known of one server.
#[derive(Debug, Default)]
struct Account {
    /// Whether the vault was read for it.
    loaded: bool,
    /// Its client, signed in, when an account is.
    signed_in: Option<Client>,
    waiting: Option<Waiting>,
    /// Something that ended or refused a sign-in, or kept it from the vault.
    problem: Option<String>,
    /// Origins besides the server's own signed in to for it, such as its links'.
    origins: HashSet<String>,
}

/// The shortest wait between asks of a code, whatever the service says.
const LEAST_POLL: Duration = Duration::from_millis(200);
/// How much longer to wait between asks when the service says to slow down (RFC 8628).
const SLOWER: Duration = Duration::from_secs(5);

/// Every account of the app, by server.
pub struct Accounts {
    vault: Box<dyn Vault>,
    reach: Reach,
    accounts: Mutex<HashMap<String, Account>>,
    tickets: std::sync::atomic::AtomicU64,
}

impl std::fmt::Debug for Accounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Accounts").finish_non_exhaustive()
    }
}

/// `server` as its accounts are kept by, or why it is not a server's address.
fn key(server: &str) -> Result<String, ClientError> {
    normalise_address(server).ok_or_else(|| ClientError::Address {
        address: server.to_owned(),
    })
}

impl Accounts {
    /// Accounts kept in `vault`, telling `reach` of each origin signed in to or out of.
    pub fn new(vault: Box<dyn Vault>, reach: Reach) -> Arc<Self> {
        Arc::new(Self {
            vault,
            reach,
            accounts: Mutex::new(HashMap::new()),
            tickets: std::sync::atomic::AtomicU64::new(0),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Account>> {
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `server`'s account, read from the vault the first time it is wanted.
    fn account<'a>(
        &self,
        accounts: &'a mut HashMap<String, Account>,
        server: &str,
    ) -> &'a mut Account {
        let account = accounts.entry(server.to_owned()).or_default();
        if !account.loaded {
            account.loaded = true;
            match self.vault.read(server) {
                Ok(Some(session)) => {
                    let client =
                        Client::new(server).map(|c| c.signed_in_with(Credential::Session(session)));
                    if let Ok(client) = client {
                        (self.reach)(server, Some(&client));
                        account.signed_in = Some(client);
                    }
                }
                Ok(None) => {}
                Err(why) => {
                    account.problem = Some(format!("the keychain could not be read: {why}"));
                }
            }
        }
        account
    }

    /// The client to ask `server` with: signed in when an account is.
    pub fn client(&self, server: &str) -> Result<Client, ClientError> {
        let server = key(server)?;
        let mut accounts = self.lock();
        match &self.account(&mut accounts, &server).signed_in {
            Some(client) => Ok(client.clone()),
            None => Client::new(&server),
        }
    }

    /// `link`, a link `server` gave, is read signed in as the server is, when it is on
    /// another origin than the server.
    pub fn link(&self, server: &str, link: &str) {
        let Ok(server) = key(server) else { return };
        let mut accounts = self.lock();
        let account = self.account(&mut accounts, &server);
        if let Some(client) = &account.signed_in
            && account.origins.insert(link.to_owned())
        {
            (self.reach)(link, Some(client));
        }
    }

    /// Where the app stands with `server`. Asks it, and its sign-in service, so it blocks.
    pub fn standing(&self, server: &str) -> Result<Standing, ClientError> {
        let server = key(server)?;
        let (signed_in, waiting, problem) = {
            let mut accounts = self.lock();
            let account = self.account(&mut accounts, &server);
            (
                account.signed_in.clone(),
                account.waiting.clone(),
                account.problem.clone(),
            )
        };
        if let Some(waiting) = waiting {
            let left = waiting.until.saturating_duration_since(Instant::now());
            return Ok(Standing::Waiting {
                code: waiting.code.user_code,
                page: waiting
                    .code
                    .verification_uri_complete
                    .unwrap_or(waiting.code.verification_uri),
                expires_in: left.as_secs(),
            });
        }
        if let Some(client) = signed_in {
            return match client.holder() {
                Ok(Some(holder)) => Ok(Standing::SignedIn {
                    role: holder.role,
                    email: holder.email,
                    name: holder.name,
                    problem,
                }),
                Ok(None) => Ok(Standing::SignedOut { problem }),
                // The sign-in service refused the session: it ended, or was revoked.
                Err(ClientError::Refused {
                    address, message, ..
                }) if address != server => {
                    let problem = format!("the sign-in ended, so sign in again ({message})");
                    self.forget(&server, Some(problem.clone()));
                    Ok(Standing::SignedOut {
                        problem: Some(problem),
                    })
                }
                Err(other) => Err(other),
            };
        }
        let sign_in = Client::new(&server)?.sign_in()?;
        Ok(match sign_in.sign_in {
            None => Standing::Open,
            Some(_) => Standing::SignedOut { problem },
        })
    }

    /// Starts signing in to `server` by a code, answering the code and where to type
    /// it; the sign-in completes on a thread of its own once someone types it. Asking
    /// again while it waits answers the same code.
    pub fn sign_in(self: &Arc<Self>, server: &str) -> Result<Standing, ClientError> {
        let server = key(server)?;
        {
            let mut accounts = self.lock();
            let account = self.account(&mut accounts, &server);
            if account
                .waiting
                .as_ref()
                .is_some_and(|w| w.until > Instant::now())
            {
                drop(accounts);
                return self.standing(&server);
            }
        }
        let (service, code) = Client::new(&server)?.device_code()?;
        let ticket = 1 + self
            .tickets
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let waiting = Waiting {
            until: Instant::now() + Duration::from_secs(code.expires_in),
            code,
            service,
            ticket,
        };
        {
            let mut accounts = self.lock();
            let account = self.account(&mut accounts, &server);
            account.waiting = Some(waiting.clone());
            account.problem = None;
        }
        let accounts = Arc::clone(self);
        let polled = server.clone();
        std::thread::Builder::new()
            .name("platform-sign-in".into())
            .spawn(move || accounts.wait(&polled, waiting))
            .map_err(|error| ClientError::Unreachable {
                address: server.clone(),
                why: format!("waiting for the code could not start: {error}"),
            })?;
        self.standing(&server)
    }

    /// Asks whether `waiting`'s code was let in until it is, is refused, expires, or
    /// another wait or a sign-out takes its place. Blocks.
    fn wait(&self, server: &str, waiting: Waiting) {
        let current = || {
            self.lock()
                .get(server)
                .and_then(|a| a.waiting.as_ref())
                .is_some_and(|w| w.ticket == waiting.ticket)
        };
        let Ok(client) = Client::new(server) else {
            return;
        };
        let mut interval = Duration::from_secs(waiting.code.interval).max(LEAST_POLL);
        let ended = loop {
            std::thread::sleep(interval);
            if !current() {
                return;
            }
            if Instant::now() >= waiting.until {
                break Err("the code expired before it was typed, so sign in again".to_owned());
            }
            match client.device_poll(&waiting.service, &waiting.code.device_code) {
                Ok(DevicePoll::Waiting) => {}
                Ok(DevicePoll::SlowDown) => interval += SLOWER,
                Ok(DevicePoll::SignedIn(credential)) => break Ok(credential),
                Ok(DevicePoll::Refused) => break Err("the sign-in was refused on its page".into()),
                Ok(DevicePoll::Expired) => {
                    break Err("the code expired before it was typed, so sign in again".into());
                }
                // A service that stops answering for a moment is asked again.
                Err(ClientError::Unreachable { .. }) => {}
                Err(other) => break Err(other.to_string()),
            }
        };
        // Kept before it counts, so a session the app counts as signed in is kept too.
        let kept = match &ended {
            Ok(Credential::Session(session)) if current() => Some(self.vault.keep(server, session)),
            _ => None,
        };
        let mut accounts = self.lock();
        let Some(account) = accounts.get_mut(server) else {
            return;
        };
        if account.waiting.as_ref().map(|w| w.ticket) != Some(waiting.ticket) {
            // Signed out, or asked again, while the session was kept: it is not wanted.
            if kept.is_some() {
                let _ = self.vault.forget(server);
            }
            return;
        }
        account.waiting = None;
        match ended {
            Ok(credential) => {
                account.problem = kept.and_then(Result::err).map(|why| {
                    format!("signed in until the app quits: the keychain could not keep it ({why})")
                });
                let signed_in = client.signed_in_with(credential);
                (self.reach)(server, Some(&signed_in));
                account.signed_in = Some(signed_in);
            }
            Err(problem) => account.problem = Some(problem),
        }
    }

    /// Signs out of `server`: ends the session at its sign-in service, forgets it here
    /// and in the vault, and stops any wait for a code. Ends here even when the service
    /// cannot be reached, and says so.
    pub fn sign_out(&self, server: &str) -> Result<Standing, ClientError> {
        let server = key(server)?;
        let signed_in = {
            let mut accounts = self.lock();
            let account = self.account(&mut accounts, &server);
            account.waiting = None;
            account.signed_in.clone()
        };
        let ended = signed_in.map(|client| client.sign_out());
        let problem = match ended {
            Some(Err(error)) => Some(format!(
                "signed out here, but the sign-in could not be told, so the session may last until it expires ({error})"
            )),
            _ => None,
        };
        self.forget(&server, problem.clone());
        Ok(Standing::SignedOut { problem })
    }

    /// Forgets `server`'s session here and in the vault, saying `problem`.
    fn forget(&self, server: &str, problem: Option<String>) {
        let kept = self.vault.forget(server);
        let mut accounts = self.lock();
        let account = self.account(&mut accounts, server);
        let origins: Vec<String> = account.origins.drain().collect();
        account.signed_in = None;
        account.problem = match kept {
            Ok(()) => problem,
            Err(why) => Some(format!("the keychain could not forget the session: {why}")),
        };
        (self.reach)(server, None);
        for origin in origins {
            (self.reach)(&origin, None);
        }
    }
}

/// The system's keychain: the macOS Keychain, or the Secret Service on Linux (GNOME
/// Keyring, KWallet), each session kept under the service `disrupt-platform` and the
/// server's address.
#[cfg(feature = "keychain")]
#[derive(Debug, Default)]
pub struct Keychain;

#[cfg(feature = "keychain")]
mod keychain {
    use std::sync::LazyLock;

    use super::{Keychain, Vault};

    /// The service sessions are kept under.
    const SERVICE: &str = "disrupt-platform";

    /// The system's store, set once.
    static STORE: LazyLock<Result<(), String>> = LazyLock::new(|| {
        #[cfg(target_os = "macos")]
        let store = apple_native_keyring_store::keychain::Store::new();
        #[cfg(all(unix, not(target_os = "macos")))]
        let store = zbus_secret_service_keyring_store::Store::new();
        let store = store.map_err(|e| e.to_string())?;
        keyring_core::set_default_store(store);
        Ok(())
    });

    fn entry(server: &str) -> Result<keyring_core::Entry, String> {
        STORE.clone()?;
        keyring_core::Entry::new(SERVICE, server).map_err(|e| e.to_string())
    }

    impl Vault for Keychain {
        fn read(&self, server: &str) -> Result<Option<String>, String> {
            match entry(server)?.get_password() {
                Ok(session) => Ok(Some(session)),
                Err(keyring_core::Error::NoEntry) => Ok(None),
                Err(other) => Err(other.to_string()),
            }
        }

        fn keep(&self, server: &str, session: &str) -> Result<(), String> {
            entry(server)?
                .set_password(session)
                .map_err(|e| e.to_string())
        }

        fn forget(&self, server: &str) -> Result<(), String> {
            match entry(server)?.delete_credential() {
                Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
                Err(other) => Err(other.to_string()),
            }
        }
    }
}
