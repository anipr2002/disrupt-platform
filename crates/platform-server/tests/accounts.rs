//! The app's accounts on a server with sign-in (`disrupt_platform_api::Accounts`), through
//! real sockets: signed in by a code a person lets in, kept in a vault between runs,
//! signed out of, refused, and ended elsewhere; and a recording read through the app's
//! reader with the account's token. The sign-in service is the API crate's stand-in,
//! which a test lets codes in on as a person would on its page.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests")]

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use disrupt_files::{Http, Recording, Topics};
use disrupt_platform_api::stand_in::{Person, StandIn};
use disrupt_platform_api::{
    Accounts, Client, ClientError, MemoryVault, RecordingQuery, Standing, UploadRequest, Vault,
};
use disrupt_platform_server::{Auth, Bucket};
use support::{SECOND, Server, T0, file, mcap_file};

const ORGANISATION: &str = "org_robots";

/// A vault the test can look into, and hand to the accounts of a later run.
#[derive(Clone, Default)]
struct Kept(Arc<MemoryVault>);

impl Vault for Kept {
    fn read(&self, server: &str) -> Result<Option<String>, String> {
        self.0.read(server)
    }
    fn keep(&self, server: &str, session: &str) -> Result<(), String> {
        self.0.keep(server, session)
    }
    fn forget(&self, server: &str) -> Result<(), String> {
        self.0.forget(server)
    }
}

/// What the accounts told of origins reached: each origin, and whether signed in.
type Told = Arc<Mutex<Vec<(String, bool)>>>;

struct Setup {
    stand_in: StandIn,
    server: Server,
    vault: Kept,
    told: Told,
    accounts: Arc<Accounts>,
}

/// A server whose sign-in is the stand-in, for `organisation`.
fn signed_in_server(stand_in: &StandIn, organisation: &str) -> Server {
    Server::start_on(
        "127.0.0.1:0",
        Bucket::Folder,
        Some(Auth {
            url: stand_in.url.clone(),
            public_url: stand_in.url.clone(),
            issuer: stand_in.url.clone(),
            organization: organisation.into(),
        }),
    )
}

/// Accounts kept in `vault`, which tell `disrupt-files` of each origin as the engine's
/// do, and `told` too.
fn accounts(vault: &Kept, told: &Told) -> Arc<Accounts> {
    let told = Arc::clone(told);
    Accounts::new(
        Box::new(vault.clone()),
        Box::new(move |origin, client| {
            told.lock()
                .unwrap()
                .push((origin.to_owned(), client.is_some()));
            match client {
                Some(client) => {
                    let client = client.clone();
                    disrupt_files::authorize_origin(
                        origin,
                        Arc::new(move |refused| client.bearer(refused).ok().flatten()),
                    );
                }
                None => disrupt_files::forget_origin(origin),
            }
        }),
    )
}

fn setup() -> Setup {
    let stand_in = StandIn::start(ORGANISATION);
    let server = signed_in_server(&stand_in, ORGANISATION);
    let vault = Kept::default();
    let told = Told::default();
    let accounts = accounts(&vault, &told);
    Setup {
        stand_in,
        server,
        vault,
        told,
        accounts,
    }
}

/// Where the accounts stand with the server once they stop waiting, within five seconds.
fn settled(setup: &Setup) -> Standing {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let standing = setup.accounts.standing(&setup.server.url()).unwrap();
        if !matches!(standing, Standing::Waiting { .. }) || Instant::now() > until {
            return standing;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Signs in as `person`, letting the code in as they would on the page.
fn sign_in_as(setup: &Setup, person: &Person) -> Standing {
    let Standing::Waiting { code, .. } = setup.accounts.sign_in(&setup.server.url()).unwrap()
    else {
        panic!("no code to type");
    };
    assert!(setup.stand_in.approve(&code, person));
    settled(setup)
}

fn ada() -> Person {
    Person::new("ada", "admin")
}

#[test]
fn a_server_without_sign_in_should_stand_open() {
    let server = Server::start();
    let accounts = accounts(&Kept::default(), &Told::default());

    assert_eq!(accounts.standing(&server.url()), Ok(Standing::Open));
}

#[test]
fn a_server_with_sign_in_should_stand_signed_out_until_signed_in() {
    let setup = setup();

    assert_eq!(
        setup.accounts.standing(&setup.server.url()),
        Ok(Standing::SignedOut { problem: None })
    );
}

#[test]
fn signing_in_should_give_a_code_to_type_on_the_sign_in_page() {
    let setup = setup();

    let standing = setup.accounts.sign_in(&setup.server.url()).unwrap();

    let Standing::Waiting {
        code,
        page,
        expires_in,
    } = standing
    else {
        panic!("{standing:?}");
    };
    assert_eq!(setup.stand_in.codes(), std::slice::from_ref(&code));
    assert_eq!(
        page,
        format!("{}/device?user_code={code}", setup.stand_in.url)
    );
    assert!((590..=600).contains(&expires_in), "{expires_in}");
}

#[test]
fn asking_to_sign_in_again_while_a_code_waits_should_give_the_same_code() {
    let setup = setup();

    let first = setup.accounts.sign_in(&setup.server.url()).unwrap();
    let again = setup.accounts.sign_in(&setup.server.url()).unwrap();

    assert!(matches!(
        (&first, &again),
        (Standing::Waiting { code: a, .. }, Standing::Waiting { code: b, .. }) if a == b
    ));
    assert_eq!(setup.stand_in.codes().len(), 1);
}

#[test]
fn a_code_let_in_should_sign_in_as_that_person_and_keep_the_session() {
    let setup = setup();

    let standing = sign_in_as(&setup, &ada());

    assert_eq!(
        standing,
        Standing::SignedIn {
            role: "admin".into(),
            email: Some("ada@example.com".into()),
            name: Some("ada".into()),
            problem: None,
        }
    );
    let server = setup.server.url();
    assert!(setup.vault.read(&server).unwrap().is_some());
    assert_eq!(*setup.told.lock().unwrap(), [(server.clone(), true)]);
    let client = setup.accounts.client(&server).unwrap();
    assert_eq!(
        client.recordings(&RecordingQuery::default()),
        Ok(Vec::new())
    );
}

#[test]
fn the_session_kept_should_sign_in_again_when_the_app_starts_again() {
    let setup = setup();
    sign_in_as(&setup, &ada());

    let later = accounts(&setup.vault, &Told::default());

    assert!(matches!(
        later.standing(&setup.server.url()),
        Ok(Standing::SignedIn { ref role, .. }) if role == "admin"
    ));
    assert_eq!(setup.stand_in.codes().len(), 1, "no second code");
}

#[test]
fn a_code_refused_should_leave_the_app_signed_out_saying_so() {
    let setup = setup();
    let Standing::Waiting { code, .. } = setup.accounts.sign_in(&setup.server.url()).unwrap()
    else {
        panic!("no code");
    };

    setup.stand_in.refuse(&code);

    assert!(matches!(
        settled(&setup),
        Standing::SignedOut { problem: Some(ref p) } if p.contains("refused")
    ));
    assert!(setup.vault.read(&setup.server.url()).unwrap().is_none());
}

#[test]
fn signing_out_should_end_the_session_and_forget_it_everywhere() {
    let setup = setup();
    sign_in_as(&setup, &ada());
    let server = setup.server.url();

    let standing = setup.accounts.sign_out(&server).unwrap();

    assert_eq!(standing, Standing::SignedOut { problem: None });
    assert_eq!(setup.stand_in.sessions(), 0);
    assert!(setup.vault.read(&server).unwrap().is_none());
    assert_eq!(
        setup.told.lock().unwrap().last(),
        Some(&(server.clone(), false))
    );
    let refused = setup.accounts.client(&server).unwrap().devices();
    assert!(
        matches!(refused, Err(ClientError::Refused { status: 401, .. })),
        "{refused:?}"
    );
}

#[test]
fn a_link_on_another_origin_should_be_read_with_the_accounts_token_until_signed_out() {
    let setup = setup();
    sign_in_as(&setup, &ada());
    let server = setup.server.url();
    let link = "http://bytes.example:9000/v1/recordings/rec_1/bytes/abc";
    setup.told.lock().unwrap().clear();

    setup.accounts.link(&server, link);
    setup.accounts.link(&server, link);

    assert_eq!(
        *setup.told.lock().unwrap(),
        [(link.to_owned(), true)],
        "told once, signed in"
    );
    setup.accounts.sign_out(&server).unwrap();
    assert!(
        setup
            .told
            .lock()
            .unwrap()
            .contains(&(link.to_owned(), false)),
        "{:?}",
        setup.told.lock().unwrap()
    );
}

#[test]
fn a_link_given_while_signed_out_should_be_read_without_a_token() {
    let setup = setup();
    let server = setup.server.url();

    setup.accounts.link(
        &server,
        "http://bytes.example:9000/v1/recordings/rec_1/bytes/abc",
    );

    assert!(setup.told.lock().unwrap().is_empty());
}

#[test]
fn a_session_ended_at_the_sign_in_should_stand_signed_out_saying_so() {
    let setup = setup();
    sign_in_as(&setup, &ada());
    // A new run, whose first token is asked for after the session ended.
    let later = accounts(&setup.vault, &Told::default());

    setup.stand_in.end_sessions();

    assert!(matches!(
        later.standing(&setup.server.url()),
        Ok(Standing::SignedOut { problem: Some(ref p) }) if p.contains("sign-in ended")
    ));
    assert!(setup.vault.read(&setup.server.url()).unwrap().is_none());
}

#[test]
fn a_person_of_another_organisation_should_be_signed_out_saying_why() {
    let stand_in = StandIn::start(ORGANISATION);
    let server = signed_in_server(&stand_in, "org_elsewhere");
    let vault = Kept::default();
    let accounts = accounts(&vault, &Told::default());
    let Standing::Waiting { code, .. } = accounts.sign_in(&server.url()).unwrap() else {
        panic!("no code");
    };
    stand_in.approve(&code, &ada());
    let until = Instant::now() + Duration::from_secs(5);
    let mut standing = accounts.standing(&server.url());
    while matches!(standing, Ok(Standing::Waiting { .. })) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
        standing = accounts.standing(&server.url());
    }

    assert!(
        matches!(&standing, Ok(Standing::SignedOut { problem: Some(p) }) if p.contains("not a member")),
        "{standing:?}"
    );
}

#[test]
fn a_token_refused_should_be_renewed_once_whoever_asks() {
    let setup = setup();
    sign_in_as(&setup, &ada());
    let client = setup.accounts.client(&setup.server.url()).unwrap();
    let first = client.bearer(None).unwrap().unwrap();
    let given = setup.stand_in.given();

    let renewed = client.bearer(Some(&first)).unwrap().unwrap();
    let again = client.bearer(Some(&first)).unwrap().unwrap();

    assert_ne!(renewed, first);
    assert_eq!(again, renewed, "a refusal of an old token renews nothing");
    assert_eq!(setup.stand_in.given(), given + 1);
}

/// Uploads a recording of two seconds as `client`, answering its ID.
fn upload(server: &Server, client: &Client) -> String {
    let path = file(
        server.folder.path(),
        "drive.mcap",
        &mcap_file(T0, 2, SECOND),
    );
    client
        .upload(
            &path,
            &UploadRequest {
                filename: "drive.mcap".into(),
                device_name: Some("rover-1".into()),
                ..UploadRequest::default()
            },
        )
        .unwrap()
        .id
}

#[test]
fn a_recording_should_be_read_signed_in_and_refused_once_signed_out() {
    let setup = setup();
    sign_in_as(&setup, &ada());
    let server = setup.server.url();
    let client = setup.accounts.client(&server).unwrap();
    let id = upload(&setup.server, &client);
    let link = client.stream_link(&id).unwrap();

    let read =
        Recording::open_url(&link, &Http::default()).map(|r| r.messages(&Topics::All, ..).count());
    setup.accounts.sign_out(&server).unwrap();
    let refused = Recording::open_url(&link, &Http::default());

    assert_eq!(read.ok(), Some(200));
    assert!(
        matches!(&refused, Err(disrupt_files::FileError::Http { what, .. }) if what.contains("401")),
        "{:?}",
        refused.err()
    );
}

#[test]
fn a_token_about_to_expire_should_be_renewed_before_a_read() {
    let setup = setup();
    setup.stand_in.token_lifetime(2);
    sign_in_as(&setup, &ada());
    let client = setup.accounts.client(&setup.server.url()).unwrap();
    let id = upload(&setup.server, &client);
    let link = client.stream_link(&id).unwrap();
    let given = setup.stand_in.given();

    std::thread::sleep(Duration::from_millis(2500));
    let read =
        Recording::open_url(&link, &Http::default()).map(|r| r.messages(&Topics::All, ..).count());

    assert_eq!(read.ok(), Some(200));
    assert_eq!(
        setup.stand_in.given(),
        given + 1,
        "renewed before it expired, not after a refusal"
    );
}
