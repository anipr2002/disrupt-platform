//! A shell on a real viam-server through its built-in shell service: what is typed
//! runs, the terminal's size reaches it, and it ends when it exits, when it is closed,
//! and when the machine is let go of, taking what runs in it along.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_machine::{Connector, MachineError, SHELL, Shell, State, TermSize};
use support::{FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(20);
const SHELL_SERVICE: &str =
    r#"[ { "name": "shell", "api": "rdk:service:shell", "model": "rdk:builtin:builtin" } ]"#;
const SIZE: TermSize = TermSize { cols: 80, rows: 24 };

async fn connected(machine: &FakeMachine) -> Connector {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(10));
    connector.connect(&machine.address, None);
    assert!(
        eventually(SOON, || connector.status().state == State::Connected).await,
        "status is {:?}",
        connector.status()
    );
    connector
}

/// A machine with a shell service, connected to, and a shell opened on it.
async fn opened() -> (FakeMachine, Connector, Shell) {
    let machine = FakeMachine::start_with_services(SHELL_SERVICE, "[]");
    let connector = connected(&machine).await;
    assert!(
        eventually(SOON, || connector
            .status()
            .resources
            .iter()
            .any(|r| r.api == SHELL))
        .await,
        "resources {:?}",
        connector.status().resources
    );
    let shell = connector
        .open_shell("shell", SIZE)
        .await
        .expect("the shell opens");
    (machine, connector, shell)
}

/// Everything the shell writes until `done` says it is enough, or panics after `limit`.
async fn read_until(shell: &Shell, limit: Duration, done: impl Fn(&str) -> bool) -> String {
    let mut seen = String::new();
    let deadline = tokio::time::Instant::now() + limit;
    while !done(&seen) {
        let read = tokio::time::timeout_at(deadline, shell.read(64 * 1024))
            .await
            .unwrap_or_else(|_| panic!("not yet in {seen:?}"));
        seen.push_str(&read.text);
        assert!(
            read.ended.is_none() || done(&seen),
            "ended ({:?}) before it was in {seen:?}",
            read.ended
        );
    }
    seen
}

/// The number the shell wrote after `name=`, such as a process id, once something
/// follows it. What was typed shows as `name=$$`, which is passed over.
fn number_after(text: &str, name: &str) -> Option<u32> {
    text.match_indices(&format!("{name}="))
        .find_map(|(at, found)| {
            let after = &text[at + found.len()..];
            let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
            let ended = after[digits.len()..].starts_with(|c: char| !c.is_ascii_digit());
            if ended { digits.parse().ok() } else { None }
        })
}

/// How the shell ended, read for until it has.
async fn ending(shell: &Shell) -> String {
    tokio::time::timeout(SOON, async {
        loop {
            if let Some(ended) = shell.read(64 * 1024).await.ended {
                return ended;
            }
        }
    })
    .await
    .expect("the shell ends")
}

fn is_running(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_should_run_what_is_typed_and_give_back_what_it_writes() {
    let (_machine, _connector, shell) = opened().await;

    shell
        .write("echo dis$((1+1))rupt\r")
        .expect("the shell takes input");

    // The sum is worked out by the shell, so this is its output, not the echo of what
    // was typed.
    read_until(&shell, SOON, |seen| seen.contains("dis2rupt")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_should_end_up_the_last_size_it_was_given_however_fast_they_came() {
    let (_machine, _connector, shell) = opened().await;

    for (cols, rows) in [(100, 30), (120, 40), (132, 43)] {
        shell.resize(TermSize { cols, rows });
    }

    // Each change is spaced out, so ask until the last has arrived.
    let deadline = tokio::time::Instant::now() + SOON;
    let mut seen = String::new();
    while !seen.contains("43 132") {
        assert!(tokio::time::Instant::now() < deadline, "stty said {seen:?}");
        shell.write("stty size\r").expect("the shell takes input");
        if let Ok(read) =
            tokio::time::timeout(Duration::from_millis(500), shell.read(64 * 1024)).await
        {
            seen.push_str(&read.text);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_should_say_it_ended_when_it_exits_and_take_no_more_typing() {
    let (_machine, _connector, shell) = opened().await;

    shell.write("exit\r").expect("the shell takes input");

    assert_eq!(ending(&shell).await, "the shell exited");
    assert_eq!(shell.write("ls\r"), Err(MachineError::ShellEnded));
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_a_shell_should_end_it_and_what_runs_in_it() {
    let (_machine, _connector, shell) = opened().await;
    shell
        .write("echo shell=$$ ; sh -c 'echo sleeper=$$ ; exec sleep 300'\r")
        .expect("the shell takes input");
    let seen = read_until(&shell, SOON, |seen| {
        number_after(seen, "shell").is_some() && number_after(seen, "sleeper").is_some()
    })
    .await;
    let (Some(shell_pid), Some(sleeper)) =
        (number_after(&seen, "shell"), number_after(&seen, "sleeper"))
    else {
        unreachable!("read until both were there");
    };
    assert!(is_running(shell_pid) && is_running(sleeper));

    shell.close();

    assert_eq!(ending(&shell).await, "closed");
    assert!(
        eventually(SOON, || !is_running(shell_pid) && !is_running(sleeper)).await,
        "still running: shell {}, sleep {}",
        is_running(shell_pid),
        is_running(sleeper)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_should_end_when_the_machine_is_let_go_of() {
    let (_machine, connector, shell) = opened().await;
    shell
        .write("echo shell=$$ ;\r")
        .expect("the shell takes input");
    let seen = read_until(&shell, SOON, |seen| number_after(seen, "shell").is_some()).await;
    let shell_pid = number_after(&seen, "shell").expect("read until it was there");

    connector.disconnect();

    assert_eq!(ending(&shell).await, "lost the machine");
    assert!(
        eventually(SOON, || !is_running(shell_pid)).await,
        "the shell is still running"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_should_say_the_machine_was_lost_when_it_goes_away() {
    let (mut machine, _connector, shell) = opened().await;
    shell
        .write("echo shell=$$ ;\r")
        .expect("the shell takes input");
    read_until(&shell, SOON, |seen| number_after(seen, "shell").is_some()).await;

    machine.kill();

    assert_eq!(ending(&shell).await, "lost the machine");
}

#[tokio::test(flavor = "multi_thread")]
async fn open_shell_should_refuse_a_machine_with_no_shell_service() {
    let machine = FakeMachine::start("[]");
    let connector = connected(&machine).await;

    let opened = connector.open_shell("shell", SIZE).await;

    assert!(
        matches!(&opened, Err(MachineError::InvalidCommand { reason }) if reason.contains("no shell service")),
        "{opened:?}"
    );
}
