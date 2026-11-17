//! Whether something answers at a machine's address, without connecting to it.
//!
//! The home screen lists machines connected to before and says which are up. Opening a
//! viam-server session to each would be slow and would count as a client on the
//! machine, so this only asks whether anything accepts a connection at the address.

use std::time::Duration;

/// How long an address is given to answer before it counts as down.
pub const ANSWER_WITHIN: Duration = Duration::from_millis(800);

/// Whether anything accepts a TCP connection at `address` (`host:port`) within
/// `within`. A blank address, a name that does not resolve and a refused connection all
/// count as no answer. Something else listening on the port counts as an answer.
pub async fn answers(address: &str, within: Duration) -> bool {
    let address = address.trim();
    if address.is_empty() {
        return false;
    }
    matches!(
        tokio::time::timeout(within, tokio::net::TcpStream::connect(address)).await,
        Ok(Ok(_))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn answers_should_be_true_where_something_listens() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port");
        let address = listener.local_addr().expect("bound").to_string();

        assert!(answers(&address, ANSWER_WITHIN).await);
    }

    #[tokio::test]
    async fn answers_should_be_false_where_nothing_listens() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port");
        let address = listener.local_addr().expect("bound").to_string();
        drop(listener);

        assert!(!answers(&address, ANSWER_WITHIN).await);
    }

    #[tokio::test]
    async fn answers_should_be_false_for_a_blank_address_or_a_name_that_does_not_resolve() {
        assert!(!answers("  ", ANSWER_WITHIN).await);
        assert!(!answers("nothing-here.invalid:8080", ANSWER_WITHIN).await);
    }

    #[tokio::test]
    async fn answers_should_give_up_once_the_time_is_over() {
        // A documentation address: nothing routes there, so the connection hangs.
        let started = tokio::time::Instant::now();

        let answered = answers("192.0.2.1:8080", Duration::from_millis(200)).await;

        assert!(!answered);
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
