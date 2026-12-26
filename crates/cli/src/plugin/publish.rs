//! `floon plugin publish`: asks for a plugin to be listed, with a pull
//! request that has its entry. GitHub's own program `gh` does what is done
//! on GitHub, as the user it is signed in as.

use std::{
    io::{IsTerminal, Write},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

use base64::{Engine, prelude::BASE64_STANDARD};
use miette::{IntoDiagnostic, miette};
use plugins::{ENTRIES, Folders, Publishing};
use protocol::ListedPlugin;
use serde_json::{Value, json};

use crate::ui;

/// How often a fork that was just made is asked for, a second apart.
const FORK_TRIES: u32 = 20;

pub async fn publish(
    folders: &Folders,
    list: &str,
    folder: &Path,
    yes: bool,
    print: bool,
) -> miette::Result<()> {
    if !print {
        super::check(folders, list, folder)?;
    }
    let Publishing { entry, before } =
        plugins::prepare(folders, list, folder).map_err(|why| miette!("{why}"))?;
    let text = serde_json::to_string_pretty(&entry).into_diagnostic()? + "\n";
    if print {
        print!("{text}");
        return Ok(());
    }
    ui::step("Fetched", &format!("{} at {}", entry.repository, &entry.commit[..7]));
    show(&entry, before.as_ref());
    let file = format!("{ENTRIES}/{}.json", entry.id);
    let Some(repository) = on_github(list) else {
        println!("{text}");
        ui::note(&format!("Add this to {list} as {file}."));
        return Ok(());
    };
    let user = match get("user") {
        Ok(user) => user["login"].as_str().unwrap_or_default().to_owned(),
        Err(why) => {
            ui::skip("gh", &why);
            by_hand(repository, &file, &text);
            return Ok(());
        }
    };
    if !yes && !std::io::stdin().is_terminal() {
        // A script or a coding agent: it is public, and in the user's name.
        ui::note(&format!(
            "All is right. Once the user agrees, `{} plugin publish --yes` opens the pull request, as {user}.",
            meta::APP_NAME
        ));
        return Ok(());
    }
    let question = format!("Open a pull request to {repository} as {user}");
    if !yes && !ui::ask(&question).await? {
        ui::note("Nothing was sent.");
        return Ok(());
    }
    ui::skip("Sending", &format!("to {repository}"));
    let link = open_pull_request(repository, &user, (&file, &text), &entry)
        .await
        .map_err(|why| miette!("GitHub refused it: {why}"))?;
    ui::step("Sent", &link);
    ui::note("It is checked there, and listed once it is merged.");
    Ok(())
}

/// Says what is to be listed.
fn show(entry: &ListedPlugin, before: Option<&ListedPlugin>) {
    let about = &entry.about;
    println!();
    let was = before.map(|before| format!(", {} until now", before.about.version));
    let was = was.unwrap_or_default();
    println!("  {}{} {}{}{was}", ui::bold(), about.name, about.version, ui::reset());
    println!("  {}", about.description);
    for line in entry.access.for_people(ui::short_path) {
        println!("  · {line}");
    }
    println!();
}

/// `owner/name` of a list that is on GitHub.
fn on_github(list: &str) -> Option<&str> {
    let name = list.strip_prefix("https://github.com/")?.trim_end_matches('/');
    let name = name.strip_suffix(".git").unwrap_or(name);
    (name.split('/').count() == 2).then_some(name)
}

/// Says how to go on in the browser, where GitHub makes the fork and the
/// pull request.
fn by_hand(repository: &str, file: &str, text: &str) {
    let filled: String = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("filename", file)
        .append_pair("value", text)
        .finish();
    ui::note("Sign in with `gh auth login` and try again, or open this and propose the file:");
    println!("  https://github.com/{repository}/new/main?{filled}");
}

// What is asked of GitHub.

fn get(path: &str) -> Result<Value, String> {
    call("GET", path, None)
}

fn call(method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let mut gh = Command::new("gh");
    gh.args(["api", "--method", method, path]).stdout(Stdio::piped()).stderr(Stdio::piped());
    if body.is_some() {
        gh.args(["--input", "-"]);
    }
    let mut gh = gh.stdin(Stdio::piped()).spawn().map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => "GitHub's program is not installed".to_owned(),
        _ => err.to_string(),
    })?;
    if let (Some(mut stdin), Some(body)) = (gh.stdin.take(), body) {
        stdin.write_all(body.to_string().as_bytes()).map_err(|err| err.to_string())?;
    }
    let done = gh.wait_with_output().map_err(|err| err.to_string())?;
    if !done.status.success() {
        // GitHub's own words are in the body, gh's in its last line.
        let told: Option<Value> = serde_json::from_slice(&done.stdout).ok();
        let told = told.and_then(|told| {
            let more = told["errors"][0]["message"].as_str();
            more.or(told["message"].as_str()).map(str::to_owned)
        });
        let said = String::from_utf8_lossy(&done.stderr).trim().to_owned();
        return Err(told.unwrap_or(said));
    }
    Ok(serde_json::from_slice(&done.stdout).unwrap_or_default())
}

/// Opens a pull request to `repository` that has `file` say `text`; one
/// for the same version that is open gets the new text. Returns its
/// address.
async fn open_pull_request(
    repository: &str,
    user: &str,
    (file, text): (&str, &str),
    entry: &ListedPlugin,
) -> Result<String, String> {
    let there = get(&format!("repos/{repository}"))?;
    let main = there["default_branch"].as_str().unwrap_or("main");
    let tip = get(&format!("repos/{repository}/git/ref/heads/{main}"))?;
    let tip = &tip["object"]["sha"];

    // Who may write there needs no copy of it.
    let may_write = there["permissions"]["push"].as_bool() == Some(true);
    let from = if may_write { repository.to_owned() } else { fork(repository, main).await? };
    let branch = format!("{}-{}", entry.id, entry.about.version);
    let made = json!({ "ref": format!("refs/heads/{branch}"), "sha": tip });
    if let Err(why) = call("POST", &format!("repos/{from}/git/refs"), Some(&made)) {
        if !why.contains("already exists") {
            return Err(why);
        }
        let again = json!({ "sha": tip, "force": true });
        let path = format!("repos/{from}/git/refs/heads/{branch}");
        call("PATCH", &path, Some(&again))?;
    }

    let path = format!("repos/{from}/contents/{file}");
    let title = format!("{} {}", entry.about.name, entry.about.version);
    let content = BASE64_STANDARD.encode(text);
    let mut put = json!({ "message": title, "content": content, "branch": branch });
    if let Ok(old) = get(&format!("{path}?ref={branch}")) {
        put["sha"] = old["sha"].clone();
    }
    call("PUT", &path, Some(&put))?;

    let owner = from.split('/').next().unwrap_or(user);
    let head = format!("{owner}:{branch}");
    let body = format!("{}\n\n{}", entry.about.description, entry.repository);
    let asked = json!({ "title": title, "head": head, "base": main, "body": body });
    match call("POST", &format!("repos/{repository}/pulls"), Some(&asked)) {
        Ok(opened) => Ok(opened["html_url"].as_str().unwrap_or_default().to_owned()),
        Err(why) if why.contains("already exists") => {
            let open = get(&format!("repos/{repository}/pulls?head={head}"))?;
            Ok(open[0]["html_url"].as_str().unwrap_or_default().to_owned())
        }
        Err(why) => Err(why),
    }
}

/// The user's fork of `repository`, up to date with it; GitHub makes it
/// a moment after it was asked to.
async fn fork(repository: &str, main: &str) -> Result<String, String> {
    let fork = call("POST", &format!("repos/{repository}/forks"), None)?;
    let name = fork["full_name"].as_str().ok_or("There is no fork")?.to_owned();
    let sync = json!({ "branch": main });
    let mut tried = Err("There is no fork".to_owned());
    for _ in 0..FORK_TRIES {
        tried = call("POST", &format!("repos/{name}/merge-upstream"), Some(&sync));
        if tried.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    tried.map(|_| name)
}

#[test]
fn a_list_on_github_is_told_from_others() {
    for list in ["https://github.com/a/b", "https://github.com/a/b.git", "https://github.com/a/b/"]
    {
        assert_eq!(on_github(list), Some("a/b"));
    }
    for list in ["https://gitlab.com/a/b", "file:///a/b", "https://github.com/a"] {
        assert_eq!(on_github(list), None);
    }
}
