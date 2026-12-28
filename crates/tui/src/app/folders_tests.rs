//! Choosing the folder of a project, from what is typed to what is sent.

use crossterm::event::KeyCode;
use protocol::{
    Answer, Command, DiskReply, DiskRequest, Event, FoundFolder, FoundFolders, ViewCommand,
};

use super::testing::TestApp;
use crate::{actions::Action, hit::Hit};

/// Nothing sent.
const NOTHING: [Command; 0] = [];

fn found(paths: &[&str], create: Option<&str>) -> DiskReply {
    let folder = |path: &&str| FoundFolder {
        path: path.into(),
        shown: (*path).to_owned(),
        positions: Vec::new(),
        repository: false,
        changed: 0,
    };
    let folders = paths.iter().map(folder).collect();
    FoundFolders { folders, create: create.map(str::to_owned) }.into()
}

fn open() -> TestApp {
    let mut test = TestApp::new((150, 40), &[]);
    test.app.perform(Action::NewProject);
    test.settle();
    test
}

fn type_in(test: &mut TestApp, typed: &str) {
    for char in typed.chars() {
        test.key(KeyCode::Char(char));
    }
}

/// Answers the request about the disk asked `back` before the last.
fn answer(test: &mut TestApp, back: usize, reply: DiskReply) {
    let (request, _) = test.disk[test.disk.len() - 1 - back];
    test.app.on_engine_event(Event::Answer { request, answer: Answer::Disk(reply) });
    test.settle();
}

fn asked(test: &TestApp) -> &DiskRequest {
    &test.disk.last().expect("nothing was asked").1
}

#[test]
fn a_folder_found_becomes_a_project() {
    let mut test = open();
    assert_eq!(*asked(&test), DiskRequest::FindFolders { typed: String::new() });
    type_in(&mut test, "sho");
    assert_eq!(*asked(&test), DiskRequest::FindFolders { typed: "sho".into() });
    // What was found for something typed before does not show.
    answer(&mut test, 1, found(&["/early"], None));
    assert!(test.app.hits.area_of(Hit::PickerRow(0)).is_none());
    answer(&mut test, 0, found(&["/code/shop", "/code/shoes"], Some("/code/sho")));
    test.key(KeyCode::Down);
    test.key(KeyCode::Enter);
    let root = "/code/shoes".into();
    assert_eq!(test.sent, [Command::CreateProject { name: None, root }]);
    assert!(test.app.picker.is_none());
}

#[test]
fn enter_waits_for_what_is_typed() {
    let mut test = open();
    answer(&mut test, 0, found(&["/code/last"], None));
    type_in(&mut test, "shop");
    test.key(KeyCode::Enter);
    assert_eq!(test.sent, NOTHING);
    answer(&mut test, 0, found(&["/code/shop"], None));
    let root = "/code/shop".into();
    assert_eq!(test.sent, [Command::CreateProject { name: None, root }]);
    // A folder is made only once the user saw that it would be.
    let mut test = open();
    type_in(&mut test, "new");
    test.key(KeyCode::Enter);
    answer(&mut test, 0, found(&[], Some("~/code/new")));
    assert_eq!(test.sent, NOTHING);
    test.key(KeyCode::Enter);
    assert_eq!(*asked(&test), DiskRequest::CreateFolder { folder: "~/code/new".into() });
    assert!(test.app.picker.is_some());
    let root: std::path::PathBuf = "/home/me/code/new".into();
    answer(&mut test, 0, DiskReply::Folder { root: root.clone() });
    assert_eq!(test.sent, [Command::CreateProject { name: None, root }]);
    assert!(test.app.picker.is_none());
}

#[test]
fn a_folder_of_a_project_leads_there() {
    let mut test = open();
    answer(&mut test, 0, found(&["/two"], None));
    test.click(Hit::PickerRow(0));
    let two = test.app.workspace.projects[1].id;
    assert_eq!(test.sent, NOTHING);
    assert_eq!(test.done, [ViewCommand::SelectProject { project: two }]);
}

#[test]
fn looking_inside_goes_on_with_its_path() {
    let mut test = open();
    answer(&mut test, 0, found(&["~/code"], None));
    test.key(KeyCode::Tab);
    assert_eq!(*asked(&test), DiskRequest::FindFolders { typed: "~/code/".into() });
    answer(&mut test, 0, found(&["~/code", "~/code/a"], None));
    // Again it goes on to the first one there, whose row has the button.
    test.key(KeyCode::Tab);
    test.click(Hit::LookInside(1));
    assert_eq!(*asked(&test), DiskRequest::FindFolders { typed: "~/code/a/".into() });
    assert_eq!(test.sent, NOTHING);
}

#[test]
fn a_project_moves_to_another_folder() {
    let mut test = TestApp::new((150, 40), &[]);
    let project = test.app.workspace.projects[0].id;
    test.app.perform(Action::ChangeFolder(project));
    test.settle();
    // Its own changes nothing.
    answer(&mut test, 0, found(&["/one"], None));
    test.key(KeyCode::Enter);
    assert!(test.sent.is_empty() && test.done.is_empty() && test.app.picker.is_none());
    test.app.perform(Action::ChangeFolder(project));
    test.settle();
    answer(&mut test, 0, found(&["/other"], None));
    test.key(KeyCode::Enter);
    assert_eq!(test.sent, [Command::SetProjectRoot { project, root: "/other".into() }]);
}
