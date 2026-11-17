//! A shell on the machine, through viam-server's own shell service.
//!
//! viam-server's built-in shell service (`rdk:service:shell`, model
//! `rdk:builtin:builtin`) starts the shell of the user viam-server runs as, in a
//! terminal of its own, for each call to `Shell`: one gRPC stream each way. What is
//! typed goes in as text; what the shell writes, escape sequences and all, comes back
//! as text. A change of the terminal's size travels beside the typing, in the
//! request's `extra`, and viam-server ignores one that comes within 200 ms of the one
//! before, so changes are spaced out here and the last is sent twice.
//!
//! Nothing typed is kept or logged anywhere in this app: it may hold a password.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tokio_stream::wrappers::UnboundedReceiverStream;

use crate::MachineError;
use crate::client::Client;
use crate::proto::viam::service::shell::v1 as shell;

/// The kind of resource viam-server's shell service is.
pub const SHELL: &str = "rdk:service:shell";

/// The most text sent to the shell in one message: a paste is cut into pieces of this
/// size, far under the 4 MB viam-server accepts in one.
const PIECE: usize = 16 * 1024;
/// How many pieces of output are held, waiting to be read, before the machine is made
/// to wait. viam-server reads its terminal 4 kB at a time.
const HELD: usize = 64;
/// The least time between two changes of size sent. viam-server ignores a change that
/// comes within 200 ms of the one before.
const RESIZE_GAP: Duration = Duration::from_millis(300);
/// How long viam-server is given to start a shell. Starting one runs the user's shell
/// start-up files, which can be slow.
const OPEN_PATIENCE: Duration = Duration::from_secs(10);

/// A terminal's size, in characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TermSize {
    /// Characters across.
    pub cols: u16,
    /// Lines down.
    pub rows: u16,
}

/// What a shell wrote since it was last read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShellOutput {
    /// The text, with the escape sequences a terminal acts on, as the shell wrote it.
    pub text: String,
    /// Set once the shell has ended, saying how: `the shell exited`, `lost the
    /// machine`, `closed`, or what viam-server said.
    pub ended: Option<String>,
}

/// What the task driving the call passes on.
#[derive(Debug)]
enum Event {
    Text(String),
    Ended(String),
}

/// A shell open on the machine. Ends when the shell exits, when the connection to the
/// machine is lost or let go of, or when [`Shell::close`] is called or it is dropped.
///
/// viam-server never ends a shell itself: when the call ends it only types Ctrl-D into
/// it, and on macOS a shell whose output nobody reads can never finish exiting. So a
/// shell is closed from this side by typing Ctrl-C, to stop what runs in the
/// foreground, then ending the input, on which viam-server types Ctrl-D, while still
/// reading what the shell writes until it has gone. A program that ignores both, such
/// as an editor, is given [`CLOSE_PATIENCE`] and then left running.
pub struct Shell {
    service: String,
    /// What is typed, on its way to the task driving the call. Taken on closing.
    typed: Mutex<Option<mpsc::UnboundedSender<String>>>,
    size: watch::Sender<TermSize>,
    output: tokio::sync::Mutex<mpsc::Receiver<Event>>,
    /// How it ended, once a read has seen it end.
    ended: Mutex<Option<String>>,
}

impl std::fmt::Debug for Shell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shell")
            .field("service", &self.service)
            .field("ended", &self.ended_how())
            .finish_non_exhaustive()
    }
}

impl Shell {
    /// Opens a shell through the shell service called `service`, in a terminal of
    /// `size`. It ends by itself when `connection` changes, which the connector does
    /// when the machine is lost or let go of.
    pub(crate) async fn open(
        client: &Client,
        service: &str,
        size: TermSize,
        mut connection: watch::Receiver<u64>,
    ) -> Result<Self, MachineError> {
        connection.borrow_and_update();
        let (input, requests) = mpsc::unbounded_channel();
        // viam-server takes the first message's size before it starts the shell.
        let first = request(
            service,
            String::new(),
            Some(extra(
                serde_json::json!({ "messages": [window_change(size)] }),
            )),
        );
        // Cannot fail: the receiving end is held just above.
        let _ = input.send(first);
        let replies = client
            .clone()
            .with_timeout(OPEN_PATIENCE)
            .streaming(
                "/viam.service.shell.v1.ShellService/Shell",
                UnboundedReceiverStream::new(requests),
            )
            .await?;
        let (said, output) = mpsc::channel(HELD);
        let (typed, typing) = mpsc::unbounded_channel();
        let (sizes, changes) = watch::channel(size);
        tokio::spawn(
            Call {
                service: service.to_owned(),
                input: Some(input),
                replies,
                said,
                listening: true,
                connection,
                typing,
                changes,
            }
            .drive(),
        );
        Ok(Self {
            service: service.to_owned(),
            typed: Mutex::new(Some(typed)),
            size: sizes,
            output: tokio::sync::Mutex::new(output),
            ended: Mutex::new(None),
        })
    }

    /// Types `text` into the shell: what a key sends, such as `\r` for Return and
    /// `\u{3}` for Ctrl-C, or a whole paste. Fails once the shell has ended.
    pub fn write(&self, text: &str) -> Result<(), MachineError> {
        if self.ended_how().is_some() {
            return Err(MachineError::ShellEnded);
        }
        let typed = self.typed.lock().unwrap_or_else(PoisonError::into_inner);
        typed
            .as_ref()
            .ok_or(MachineError::ShellEnded)?
            .send(text.to_owned())
            .map_err(|_| MachineError::ShellEnded)
    }

    /// Tells the shell its terminal is now `size`. Changes that come quickly are sent
    /// spaced out, the last of them twice, so the shell ends up with the last.
    pub fn resize(&self, size: TermSize) {
        self.size.send_if_modified(|now| {
            let changed = *now != size;
            *now = size;
            changed
        });
    }

    /// Waits for the shell to write something, then gives back all it has written by
    /// then, about `most` bytes at most, and whether it has ended. Once it has, says so
    /// at once every time.
    pub async fn read(&self, most: usize) -> ShellOutput {
        if let Some(ended) = self.ended_how() {
            return ShellOutput {
                text: String::new(),
                ended: Some(ended),
            };
        }
        let mut output = self.output.lock().await;
        let mut read = ShellOutput::default();
        match output.recv().await {
            Some(Event::Text(text)) => read.text = text,
            Some(Event::Ended(why)) => read.ended = Some(why),
            None => read.ended = Some(CLOSED.to_owned()),
        }
        while read.ended.is_none() && read.text.len() < most {
            match output.try_recv() {
                Ok(Event::Text(text)) => read.text.push_str(&text),
                Ok(Event::Ended(why)) => read.ended = Some(why),
                Err(mpsc::error::TryRecvError::Empty) => break,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    read.ended = Some(CLOSED.to_owned());
                }
            }
        }
        if let Some(why) = &read.ended {
            *self.ended.lock().unwrap_or_else(PoisonError::into_inner) = Some(why.clone());
        }
        read
    }

    /// Ends the shell: stops what runs in its foreground, as Ctrl-C would, then ends
    /// the shell itself. Reads go on giving what it writes until it has ended, which
    /// they then say with `closed`.
    pub fn close(&self) {
        self.typed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }

    /// Whether [`Shell::close`] was called, or the shell has ended.
    pub fn is_closing(&self) -> bool {
        self.ended_how().is_some()
            || self
                .typed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_none()
    }

    fn ended_how(&self) -> Option<String> {
        self.ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// How a shell closed from this side ended.
const CLOSED: &str = "closed";
/// How a shell ended by the machine going out of reach, or being let go of.
const LOST: &str = "lost the machine";
/// What Ctrl-C types.
const INTERRUPT: &str = "\u{3}";
/// How long after Ctrl-C the input is ended, so the shell is back at its prompt when
/// viam-server types Ctrl-D: typed into a program, Ctrl-D would only reach that.
const INTERRUPT_PAUSE: Duration = Duration::from_millis(200);
/// How long a shell being closed is given to exit before the call is dropped.
const CLOSE_PATIENCE: Duration = Duration::from_secs(3);

/// One call to viam-server's `Shell`, driven by one task: typing and changes of size
/// go out, what the shell writes comes back, until the shell has ended.
struct Call {
    service: String,
    /// The requests on their way to viam-server; dropping it ends the input.
    input: Option<mpsc::UnboundedSender<shell::ShellRequest>>,
    replies: tonic::Streaming<shell::ShellResponse>,
    said: mpsc::Sender<Event>,
    /// False once nobody holds the shell to read what it writes.
    listening: bool,
    connection: watch::Receiver<u64>,
    typing: mpsc::UnboundedReceiver<String>,
    changes: watch::Receiver<TermSize>,
}

impl Call {
    async fn drive(mut self) {
        // Opening the shell set its size.
        let mut sent_size = Instant::now();
        // When to send the newest size, and whether that would be sending the last one
        // sent again.
        let mut size_due: Option<(Instant, bool)> = None;
        // Why the shell is being closed, and when the input ends and the call is given up.
        let mut closing: Option<(&'static str, Instant, Instant)> = None;
        let far = Instant::now() + Duration::from_secs(60 * 60 * 24 * 365);
        let why = loop {
            let (end_input_at, give_up_at) = closing.map_or((far, far), |(_, a, b)| (a, b));
            tokio::select! {
                reply = self.replies.message() => match reply {
                    Ok(Some(reply)) => {
                        let mut text = reply.data_out;
                        text.push_str(&reply.data_err);
                        self.pass_on(Event::Text(text)).await;
                        if reply.eof {
                            break None;
                        }
                    }
                    Ok(None) => break None,
                    // One with a cause beneath it came from the connection breaking,
                    // not from viam-server.
                    Err(status) if std::error::Error::source(&status).is_some() => {
                        break Some(LOST.to_owned());
                    }
                    Err(status) => {
                        break Some(format!("viam-server ended the shell: {}", status.message()));
                    }
                },
                typed = self.typing.recv(), if closing.is_none() => match typed {
                    Some(text) => self.send_text(&text),
                    None => closing = Some(self.start_closing(CLOSED)),
                },
                _ = self.connection.changed(), if closing.is_none() => {
                    closing = Some(self.start_closing(LOST));
                }
                changed = self.changes.changed(), if closing.is_none() && size_due.is_none() => {
                    if changed.is_ok() {
                        size_due = Some((sent_size + RESIZE_GAP, false));
                    }
                }
                () = tokio::time::sleep_until(size_due.map_or(far, |(at, _)| at)), if size_due.is_some() && closing.is_none() => {
                    let repeat = size_due.is_some_and(|(_, repeat)| repeat);
                    let fresh = self.changes.has_changed().unwrap_or(false);
                    if repeat && !fresh {
                        // Changes have stopped: the last goes once more, in case
                        // viam-server ignored it for coming too soon after the one before.
                        let size = *self.changes.borrow();
                        self.send_size(size);
                        size_due = None;
                    } else {
                        let size = *self.changes.borrow_and_update();
                        self.send_size(size);
                        size_due = Some((Instant::now() + RESIZE_GAP, true));
                    }
                    sent_size = Instant::now();
                }
                () = tokio::time::sleep_until(end_input_at), if self.input.is_some() && closing.is_some() => {
                    self.input = None;
                }
                () = tokio::time::sleep_until(give_up_at), if closing.is_some() => break None,
            }
        };
        let why = match (closing, why) {
            (Some((closed, ..)), _) => closed.to_owned(),
            (None, Some(why)) => why,
            (None, None) => "the shell exited".to_owned(),
        };
        self.pass_on(Event::Ended(why)).await;
    }

    /// Passes `event` on to whoever reads the shell, waiting while they are behind.
    /// Once nobody holds the shell, what it writes is read and dropped, which it needs
    /// to be to finish exiting.
    async fn pass_on(&mut self, event: Event) {
        if matches!(&event, Event::Text(text) if text.is_empty()) || !self.listening {
            return;
        }
        if self.said.send(event).await.is_err() {
            self.listening = false;
        }
    }

    fn send_text(&self, text: &str) {
        if let Some(input) = &self.input {
            for piece in pieces(text, PIECE) {
                let _ = input.send(request(&self.service, piece.to_owned(), None));
            }
        }
    }

    fn send_size(&self, size: TermSize) {
        if let Some(input) = &self.input {
            let change = extra(window_change(size));
            let _ = input.send(request(&self.service, String::new(), Some(change)));
        }
    }

    /// Types Ctrl-C, and says when to end the input and when to give up.
    fn start_closing(&self, why: &'static str) -> (&'static str, Instant, Instant) {
        self.send_text(INTERRUPT);
        let now = Instant::now();
        (why, now + INTERRUPT_PAUSE, now + CLOSE_PATIENCE)
    }
}

fn request(
    service: &str,
    data_in: String,
    extra: Option<prost_types::Struct>,
) -> shell::ShellRequest {
    shell::ShellRequest {
        name: service.to_owned(),
        data_in,
        extra,
    }
}

/// The message viam-server's shell takes as a change of the terminal's size.
fn window_change(size: TermSize) -> serde_json::Value {
    serde_json::json!({ "message": "window-change", "cols": size.cols, "rows": size.rows })
}

fn extra(json: serde_json::Value) -> prost_types::Struct {
    // Only ever given objects built above.
    crate::command::to_struct(&json).unwrap_or_default()
}

/// `text` cut into pieces of at most `most` bytes, never inside a character.
fn pieces(text: &str, most: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while rest.len() > most {
        let mut cut = most;
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        let (piece, after) = rest.split_at(cut);
        pieces.push(piece);
        rest = after;
    }
    if !rest.is_empty() {
        pieces.push(rest);
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_should_leave_short_text_whole() {
        assert_eq!(pieces("ls\r", 16), ["ls\r"]);
    }

    #[test]
    fn pieces_should_be_none_for_nothing_typed() {
        assert!(pieces("", 16).is_empty());
    }

    #[test]
    fn pieces_should_cut_long_text_at_the_size_given() {
        assert_eq!(pieces("abcdefg", 3), ["abc", "def", "g"]);
    }

    #[test]
    fn pieces_should_never_cut_inside_a_character() {
        // "é" is two bytes; a cut at three would split the second one.
        assert_eq!(pieces("ééé", 3), ["é", "é", "é"]);
    }

    #[test]
    fn window_change_should_be_what_viam_server_reads() {
        let change = extra(window_change(TermSize {
            cols: 120,
            rows: 40,
        }));

        let field = |name: &str| change.fields.get(name).and_then(|v| v.kind.clone());
        use prost_types::value::Kind;
        assert_eq!(
            field("message"),
            Some(Kind::StringValue("window-change".to_owned()))
        );
        assert_eq!(field("cols"), Some(Kind::NumberValue(120.0)));
        assert_eq!(field("rows"), Some(Kind::NumberValue(40.0)));
    }
}
