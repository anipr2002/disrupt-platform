//! A socket left behind by a copy of the app that has gone.
//!
//! On its own, because on macOS a socket is made and marked close-on-exec in two steps:
//! a test beside it that starts viam-server can hand the old listener to that child,
//! which keeps it answering. The app makes its socket before it starts any viam-server.

#[tokio::test(flavor = "multi_thread")]
async fn listen_should_replace_a_socket_left_by_a_copy_that_has_gone() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let path = folder.path().join("agent.sock");
    drop(std::os::unix::net::UnixListener::bind(&path).expect("binds"));
    assert!(path.exists(), "the old socket file is left behind");

    let listener = disrupt_agent::listen(&path).await;

    assert!(listener.is_ok(), "{listener:?}");
}
