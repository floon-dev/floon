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
use protocol::{Event, Right, Rights};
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
            let _ = said.send(serde_json::from_str(&line).expect("a message of the protocol"));
        }
    });

    let rights = Rights::of(&[Right::Workspace, Right::Agents]);
    let mut wire = WireClient::limited(handle, screens, rights, "1");
    let talk = async {
        loop {
            tokio::select! {
                message = hears.recv() => match message {
                    Some(message) => wire.receive(message),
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
    let answers = json!({ "rename": null, "type": refused, "find": refused, "stop": refused });
    assert_eq!(report["answers"], answers);
    let told: Vec<&str> =
        report["told"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(told.contains(&"model") && told.contains(&"overview"), "{told:?}");
    for kind in &told {
        let allowed = ["welcome", "model", "activity", "overview", "sessions", "error", "taken"];
        assert!(allowed.contains(kind), "told of {kind}");
    }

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
