//! Whether a port really answers. A tunnel can go on listening here with
//! nothing behind it, so where the other side is a known database it is
//! asked something it answers without a password: that crosses the tunnel.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const CONNECT: Duration = Duration::from_secs(3);
const ANSWER: Duration = Duration::from_secs(8);
/// A tunnel whose other side refused closes the connection it had taken.
const CLOSED: Duration = Duration::from_millis(400);

/// Postgres's `GSSENCRequest`: one byte back from any version, and, unlike
/// `SSLRequest`, no complaint in its log when nothing follows.
const POSTGRES: [u8; 8] = [0, 0, 0, 8, 0x04, 0xd2, 0x16, 0x30];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Up,
    /// Nothing listens here.
    Closed,
    /// It listens, and what is behind it does not answer.
    Silent,
}

pub async fn ask(port: u16, remote_port: Option<u16>) -> Answer {
    let connect = TcpStream::connect(("127.0.0.1", port));
    let Ok(Ok(mut stream)) = tokio::time::timeout(CONNECT, connect).await else {
        return Answer::Closed;
    };
    let mut byte = [0u8; 1];
    // MySQL speaks first; Postgres answers a question.
    let speaks = match remote_port.unwrap_or(port) {
        5432 => stream.write_all(&POSTGRES).await.is_ok(),
        3306 => true,
        _ => {
            return match tokio::time::timeout(CLOSED, stream.read(&mut byte)).await {
                Ok(Ok(0) | Err(_)) => Answer::Silent,
                _ => Answer::Up,
            };
        }
    };
    match tokio::time::timeout(ANSWER, stream.read(&mut byte)).await {
        Ok(Ok(1)) if speaks => Answer::Up,
        _ => Answer::Silent,
    }
}

/// Whether a program could listen on `port` here now.
pub fn free(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    async fn listener() -> (TcpListener, u16) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        (listener, port)
    }

    #[tokio::test]
    async fn a_port_answers_only_when_what_is_behind_it_does() {
        let (listener, port) = listener().await;
        assert!(!free(port));
        tokio::spawn(async move {
            // Answers the first, takes and closes the second.
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut question = [0u8; 8];
            stream.read_exact(&mut question).await.unwrap();
            assert_eq!(question, POSTGRES);
            stream.write_all(b"N").await.unwrap();
            drop(listener.accept().await.unwrap());
        });
        assert_eq!(ask(port, Some(5432)).await, Answer::Up);
        assert_eq!(ask(port, Some(5432)).await, Answer::Silent);
    }

    #[tokio::test]
    async fn a_port_nothing_listens_on_is_closed() {
        // Held without listening, so no other test takes it meanwhile.
        let held = tokio::net::TcpSocket::new_v4().unwrap();
        held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = held.local_addr().unwrap().port();
        assert_eq!(ask(port, Some(5432)).await, Answer::Closed);
        // One just let go is free, unless another program took it.
        let mut let_go = Vec::new();
        for _ in 0..10 {
            let_go.push(listener().await.1);
        }
        assert!(let_go.into_iter().any(free));
    }

    #[tokio::test]
    async fn any_other_service_only_has_to_keep_the_connection() {
        let (listener, port) = listener().await;
        let kept = tokio::spawn(async move {
            let first = listener.accept().await.unwrap();
            drop(listener.accept().await.unwrap());
            first
        });
        assert_eq!(ask(port, None).await, Answer::Up);
        assert_eq!(ask(port, None).await, Answer::Silent);
        drop(kept);
    }
}
