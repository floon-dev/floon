//! The side that connects to the relay, as floon and a guest's floon do:
//! the WebSocket, opened with the relay's limits, and the hello that proves
//! the connection's key ([`wire`]), until the relay says it is ready. What
//! is said afterwards is each side's own.

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{self, Message, protocol::WebSocketConfig},
};
use x25519_dalek::StaticSecret;

use crate::wire::{self, FromRelay, Key, MAX_FRAME, ToRelay};

/// A connection to the relay.
pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// How often a connection pings the relay, to notice that it is lost.
pub const PING_EVERY: Duration = Duration::from_secs(25);

/// A relay that says nothing for this long is gone: it pings every 25
/// seconds.
pub const SILENT_FOR: Duration = Duration::from_secs(75);

/// How long the relay has for each step of connecting: opening the
/// WebSocket, the challenge, and saying it is ready.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(10);

/// Why connecting to the relay failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Socket(#[from] tungstenite::Error),
    #[error("the relay did not answer")]
    Silent,
    #[error("the relay closed the connection")]
    Closed,
    #[error("the relay said what was not expected: {0}")]
    Unexpected(String),
    #[error("not let in: {0:?}")]
    Refused(FromRelay),
}

/// Connects to the relay at `url` and proves that the connection holds
/// `secret`'s key; returns the connection once the relay is ready for it.
pub async fn connect(url: &str, secret: &StaticSecret) -> Result<Socket, Error> {
    let address = format!("{}{}", url.trim_end_matches('/'), wire::PATH);
    // What the relay sends at most, as it takes at most.
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME));
    let connecting = tokio_tungstenite::connect_async_with_config(address, Some(config), true);
    let (mut socket, _) =
        tokio::time::timeout(ANSWER_WITHIN, connecting).await.map_err(|_| Error::Silent)??;
    let challenge = match next(&mut socket).await? {
        FromRelay::Challenge { relay } => relay,
        other => return Err(Error::Unexpected(format!("{other:?}"))),
    };
    let hello = ToRelay::Hello {
        key: Key::of(secret),
        proof: wire::prove(secret, &challenge, &wire::host::of_url(url)),
    };
    socket.send(text(&hello)).await?;
    match next(&mut socket).await? {
        FromRelay::Ready => Ok(socket),
        other => Err(Error::Refused(other)),
    }
}

/// A message to the relay, as it travels.
#[must_use]
pub fn text(message: &ToRelay) -> Message {
    Message::text(serde_json::to_string(message).expect("relay messages serialize"))
}

/// The relay's next message while connecting. Its pings, which may come at
/// any time, are not messages.
async fn next(socket: &mut Socket) -> Result<FromRelay, Error> {
    let message = async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                other => return other,
            }
        }
    };
    let next = tokio::time::timeout(ANSWER_WITHIN, message).await.map_err(|_| Error::Silent)?;
    match next {
        Some(Ok(Message::Text(text))) => {
            serde_json::from_str(&text).map_err(|err| Error::Unexpected(err.to_string()))
        }
        Some(Ok(other)) => Err(Error::Unexpected(format!("{other:?}"))),
        Some(Err(err)) => Err(err.into()),
        None => Err(Error::Closed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_ping_before_the_relay_is_ready_does_not_end_the_connection() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let relay = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let relay = Key::of(&wire::new_secret());
            let say = |message: &FromRelay| Message::text(serde_json::to_string(message).unwrap());
            let ping = || Message::Ping(tungstenite::Bytes::new());
            socket.send(ping()).await.unwrap();
            socket.send(say(&FromRelay::Challenge { relay })).await.unwrap();
            socket.next().await.unwrap().unwrap();
            socket.send(ping()).await.unwrap();
            socket.send(say(&FromRelay::Ready)).await.unwrap();
            socket
        };
        let secret = wire::new_secret();
        let (connected, _relay) = tokio::join!(connect(&url, &secret), relay);
        connected.expect("connected");
    }
}
