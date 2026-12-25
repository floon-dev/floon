//! What plugins will stand on: a program in a process of its own, written in
//! another language, with a few rights. It does what these allow, is refused
//! the rest, and is told nothing it has no right to know.

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

use engine::WireClient;
use protocol::{
    Attention, Event, Right, Rights,
    wire::{Notification, ServerMessage},
};
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn a_program_does_and_hears_only_what_its_rights_allow() {
    let folder = tempfile::tempdir().unwrap();
    let engine::Started { handle, mut client, screens, .. } =
        engine::start(store::Saved::default(), None, folder.path());

    let mut plugin = Command::new("python3")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/plugin.py"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("python3");
    let (mut input, output) = (plugin.stdin.take().unwrap(), plugin.stdout.take().unwrap());
    let (said, mut hears) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            let _ = said.send(line);
        }
    });

    let rights = Rights::of(&[Right::Workspace, Right::Agents]);
    let mut wire = WireClient::limited(handle, screens, rights, "1");
    let talk = async {
        loop {
            tokio::select! {
                message = hears.recv() => match message {
                    Some(message) => wire.receive(message.as_bytes()),
                    None => return,
                },
                message = wire.next() => {
                    let line = serde_json::to_string(&message.expect("floon runs")).unwrap();
                    // Gone once it has told what it saw.
                    let _ = writeln!(input, "{line}");
                }
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), talk).await.expect("the plugin ends");
    let mut report = String::new();
    plugin.stderr.take().unwrap().read_to_string(&mut report).unwrap();
    assert!(plugin.wait().unwrap().success(), "{report}");
    let report: Value = serde_json::from_str(&report).unwrap();

    let refused = json!("not_allowed");
    let answers = json!({
        "rename": {}, "watch": refused, "type": refused, "find": refused, "stop": refused,
    });
    assert_eq!(report["answers"], answers);
    assert_eq!(report["rights"], json!(["workspace", "agents"]));
    // Told of all it asked for and may know, and of nothing else.
    let may = json!(["workspace.changed", "workspace.overview", "agent.sessions"]);
    assert_eq!(report["may"], may);
    let told = json!(["agent.sessions", "workspace.changed", "workspace.overview"]);
    assert_eq!(report["told"], told);
    // What it opened, it can go on with.
    assert!(report["opened"]["pane"].is_string(), "{report}");

    // What it did is done, for all to see.
    let renamed = async {
        loop {
            if let Event::Model { workspace, .. } = client.events.recv().await.unwrap()
                && workspace.projects[0].tabs[0].name.as_deref() == Some("By a plugin")
            {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), renamed).await.expect("the tab is renamed");
    client.connection.send(protocol::Command::Shutdown);
}

/// The client `docs/develop/protocol.md` shows, as it is there.
#[tokio::test(flavor = "multi_thread")]
async fn the_client_in_the_docs_works() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/develop/protocol.md");
    let docs = std::fs::read_to_string(docs).unwrap();
    let program = docs.split("```python\n").nth(1).unwrap().split("```").next().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let engine::Started { handle, client, screens, .. } =
        engine::start(store::Saved::default(), None, folder.path());

    let mut shown = Command::new("python3")
        .args(["-c", program])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("python3");
    let mut input = shown.stdin.take().unwrap();
    let mut said = BufReader::new(shown.stdout.take().unwrap()).lines();
    let mut wire = WireClient::limited(handle, screens, Rights::of(&[Right::Agents]), "1");
    let mut tell = |message: &ServerMessage| {
        writeln!(input, "{}", serde_json::to_string(message).unwrap()).unwrap();
    };
    // Who it is, and what it wants to be told.
    for _ in 0..2 {
        wire.receive(said.next().unwrap().unwrap().as_bytes());
        let answer = tokio::time::timeout(Duration::from_secs(10), wire.next()).await;
        tell(&answer.expect("an answer").expect("floon runs"));
    }
    let pane = model::PaneId::new();
    let attention = Event::Attention { pane, attention: Attention::NeedsYou };
    tell(&ServerMessage::Notification(Notification::Event(attention)));
    drop(input);
    let ended = shown.wait_with_output().unwrap();
    let told = String::from_utf8(ended.stderr).unwrap();
    assert!(ended.status.success(), "{told}");
    assert_eq!(told, format!("{pane}: needs_you\n"));
    client.connection.send(protocol::Command::Shutdown);
}
