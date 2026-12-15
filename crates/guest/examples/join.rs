//! A guest on the command line, to try sharing by hand:
//!
//! `cargo run -p guest --example join -- <link> <name> [key file]`
//!
//! Then type `write` to ask to write, `give` to give it back, `type
//! <text>` to type into the session, `leave` to leave. With a key file,
//! the guest keeps its key there and comes back later with
//! `back <relay> <floon key> <name> <key file>` in place of the link.

use std::path::PathBuf;

use e2e::{hello::DeviceHello, link::Link};
use guest::{Connection, GuestKey, Incoming, RelayLink, To};
use protocol::{
    Command, Event, PaneInput, RequestId,
    wire::{ClientMessage, ServerMessage},
};
use tokio::io::{AsyncBufReadExt, BufReader};

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (relay, to, name, key) = match args.as_slice() {
        [back, relay, floon, name, key] if back == "back" => {
            let floon = relay::wire::Key::from_text(floon).expect("a floon key");
            (relay.clone(), To::Back { floon }, name, Some(PathBuf::from(key)))
        }
        [link, name, rest @ ..] => {
            let link = Link::read(link).expect("a join link");
            (link.relay.clone(), To::Join(link), name, rest.first().map(PathBuf::from))
        }
        _ => panic!(
            "join <link> <name> [key file] | join back <relay> <floon key> <name> <key file>"
        ),
    };
    let key = match key {
        Some(path) => GuestKey::load_or_create(&path).expect("the key file"),
        None => GuestKey::new(relay::wire::new_secret()),
    };
    let hello = DeviceHello {
        name: "terminal".into(),
        platform: "linux".into(),
        person: Some(name.clone()),
        syncs: false,
    };
    let mut connection = Connection::start(&RelayLink::start(relay, key), to, hello);
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut pane = None;
    let mut id = 0;
    loop {
        tokio::select! {
            incoming = connection.incoming.recv() => {
                let Some(incoming) = incoming else { return };
                match incoming {
                    Incoming::Asking { code } => println!("asking · code {code}"),
                    Incoming::Welcome { floon } => println!("in · {floon}"),
                    Incoming::Tunnel(_) => {}
                    Incoming::Ended(end) => {
                        println!("ended · {end:?}");
                        return;
                    }
                    Incoming::Message(message) => match *message {
                        ServerMessage::Event(Event::Shared { sessions }) => {
                            pane = sessions.first().map(|session| session.pane);
                            for session in sessions.iter() {
                                let guests: Vec<String> = session
                                    .guests
                                    .iter()
                                    .map(|g| format!("{}{}{}", g.name, if g.writes { " (writes)" } else { "" }, if g.you { " (you)" } else { "" }))
                                    .collect();
                                println!("shared · {} · writes {} · asked {} · {}", session.label, session.writes, session.asked, guests.join(", "));
                            }
                        }
                        ServerMessage::Event(Event::Unshared { pane, why }) => println!("unshared · {pane} · {why:?}"),
                        ServerMessage::Event(Event::Error { message, .. }) => println!("error · {message}"),
                        ServerMessage::Event(_) | ServerMessage::Screen { .. } => {}
                        other => println!("{other:?}"),
                    },
                }
            }
            line = lines.next_line() => {
                let Ok(Some(line)) = line else { return };
                let Some(pane) = pane else { continue };
                let command = match line.split_once(' ').map_or((line.as_str(), ""), |(a, b)| (a, b)) {
                    ("write", _) => Command::AskToWrite { pane },
                    ("give", _) => Command::GiveBackWriting { pane },
                    ("leave", _) => Command::Leave { pane },
                    ("type", text) => Command::Pane { pane, input: PaneInput::Paste(format!("{text}\n")) },
                    _ => continue,
                };
                id += 1;
                connection.send(ClientMessage::Request { id: RequestId(id), command });
            }
        }
    }
}
