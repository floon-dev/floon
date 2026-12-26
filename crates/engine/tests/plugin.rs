//! What plugins will stand on: a program in a process of its own, written in
//! another language, with a few rights. It does what these allow, is refused
//! the rest, and is told nothing it has no right to know.

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

use engine::{OfPlugin, WireClient};
use protocol::{
    Attention, Event, PluginId, Right, Rights,
    wire::{Notification, ServerMessage},
};
use serde_json::{Value, json};

/// A plugin that is to see nothing in `floons`.
fn of_plugin<const N: usize>(floons: [PathBuf; N]) -> OfPlugin {
    OfPlugin { id: PluginId("test".into()), projects_but: Arc::from(floons) }
}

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
    let mut wire = WireClient::plugin(handle, screens, of_plugin([]), rights, "1");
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
    assert_eq!(report["rights"], json!(["workspace", "agents", "ui"]));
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
    let mut wire =
        WireClient::plugin(handle, screens, of_plugin([]), Rights::of(&[Right::Agents]), "1");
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

/// Has floon watch, find, compare and check `path`, and says which of these
/// it refused.
async fn refused(wire: &mut WireClient, project: &Path, path: &Path) -> Vec<&'static str> {
    let asks = [
        ("files.watch", json!({"folders": [path]})),
        ("files.find", json!({"roots": [path], "query": "x"})),
        ("git.diff", json!({"source": {"of": "work_tree", "repository": project, "path": path}})),
        ("git.outgoing", json!({"repository": path})),
    ];
    let mut refused = Vec::new();
    for (id, (method, params)) in asks.into_iter().enumerate() {
        let ask = json!({"jsonrpc": "2.0", "id": id + 10, "method": method, "params": params});
        wire.receive(ask.to_string().as_bytes());
        loop {
            let message = tokio::time::timeout(Duration::from_secs(10), wire.next()).await;
            let message = serde_json::to_value(message.unwrap().unwrap()).unwrap();
            if message["id"] == id + 10 {
                if message["error"]["data"]["kind"] == "not_allowed" {
                    refused.push(method);
                }
                break;
            }
        }
    }
    refused
}

/// A plugin reaches files through floon in projects alone, wherever links
/// lead, and never floon's own, even if a project holds them.
#[tokio::test(flavor = "multi_thread")]
async fn a_limited_client_stays_in_the_projects() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    // The repository begins above the project.
    let (project, floons) = (root.join("repo/app"), root.join("repo/app/floons"));
    for folder in [&project.join("src"), &floons, &root.join("outside")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(root.join("outside/secret"), "x").unwrap();
    std::os::unix::fs::symlink(root.join("outside"), project.join("link")).unwrap();
    let engine::Started { handle, client, screens, .. } =
        engine::start(store::Saved::default(), None, &project);

    let rights = Rights::of(&[Right::FilesRead, Right::GitRead]);
    let mut wire = WireClient::plugin(handle, screens, of_plugin([floons.clone()]), rights, "1");
    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocol": 3, "client": {"name": "x", "version": "1"}}});
    wire.receive(hello.to_string().as_bytes());

    let all = ["files.watch", "files.find", "git.diff", "git.outgoing"];
    for path in ["outside", "repo/app/link", "repo/app/floons", "repo/app/../../outside", "gone"] {
        assert_eq!(refused(&mut wire, &project, &root.join(path)).await, all, "{path}");
    }
    let none: [&str; 0] = [];
    assert_eq!(refused(&mut wire, &project, &project.join("src")).await, none);
    // The repository around the project is there for git, its files not.
    assert_eq!(refused(&mut wire, &project, &root.join("repo")).await, all[..3]);
    client.connection.send(protocol::Command::Shutdown);
}
