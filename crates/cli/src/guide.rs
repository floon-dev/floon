//! The page of the guide that lists the commands, made from their help.
//! After a change of them: `mise run guide`.

use std::{fmt::Write as _, path::Path};

use clap::{Command, CommandFactory};

const PAGE: &str = "../../docs/guide/commands.md";

const INTRO: &str = "# Commands

<!-- Made from crates/cli/src/main.rs by src/guide.rs: do not edit. -->

`floon` alone opens the workspace. The commands below are for everything you
do from a shell, a script or a server. `--help` after any of them says the
same in your terminal.
";

#[test]
fn the_guide_lists_the_commands() {
    let mut command = crate::Cli::command();
    command.build();
    let mut page = INTRO.to_owned();
    for command in listed(&command) {
        let name = command.get_bin_name().unwrap();
        writeln!(page, "\n## {name}\n\n{}", about(command)).unwrap();
        let below: Vec<_> = listed(command).collect();
        if below.is_empty() {
            usage(&mut page, command);
        }
        for command in below {
            let name = command.get_bin_name().unwrap();
            writeln!(page, "\n### {name}\n\n{}", about(command)).unwrap();
            usage(&mut page, command);
        }
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(PAGE);
    if std::env::var_os("FLOON_WRITE_GUIDE").is_some() {
        std::fs::write(&path, &page).unwrap();
    }
    let there = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(there == page, "docs/guide/commands.md is out of date: mise run guide");
}

fn listed(of: &Command) -> impl Iterator<Item = &Command> {
    of.get_subcommands().filter(|command| !command.is_hide_set() && command.get_name() != "help")
}

fn about(of: &Command) -> String {
    let text = of.get_long_about().or(of.get_about()).unwrap_or_default().to_string();
    let parts = text.split("\n\n").map(|part| {
        let part = part.split_whitespace().collect::<Vec<_>>().join(" ");
        if part.ends_with(['.', ':', '`']) { part } else { format!("{part}.") }
    });
    parts.collect::<Vec<_>>().join("\n\n")
}

/// How it is typed, and what each word and option of it means.
fn usage(page: &mut String, of: &Command) {
    let usage = of.clone().render_usage().to_string();
    // The options are listed below it.
    let usage = usage.trim_start_matches("Usage:").trim().replace(" [OPTIONS]", "");
    writeln!(page, "\n```sh\n{usage}\n```").unwrap();
    let own = |id: &str| !matches!(id, "help" | "version");
    let args: Vec<_> =
        of.get_arguments().filter(|arg| own(arg.get_id().as_str()) && !arg.is_hide_set()).collect();
    if args.iter().all(|arg| arg.get_help().is_none()) {
        return;
    }
    page.push_str("\n| | |\n|---|---|\n");
    for arg in args {
        let Some(help) = arg.get_long_help().or(arg.get_help()) else { continue };
        let help = help.to_string().split_whitespace().collect::<Vec<_>>().join(" ");
        let help = help.replace('|', "\\|").replace('<', "&lt;");
        writeln!(page, "| `{}` | {help} |", arg.to_string().replace('|', "\\|")).unwrap();
    }
}
