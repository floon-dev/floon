//! Records the raw output of a program for replay tests.
//!
//! ```sh
//! cargo run -p term --example record -- tests/recordings/name.bin COLS ROWS program [args…]
//! ```
//!
//! Recordings end up in the public repository: never record sessions that
//! show private paths, account data or tokens.

use std::{io::Read, time::Duration};

use portable_pty::{CommandBuilder, PtySize, native_pty_system};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, cols, rows, program, rest @ ..] = args.as_slice() else {
        return Err("usage: record OUT COLS ROWS PROGRAM [ARGS…]".into());
    };
    let size =
        PtySize { rows: rows.parse()?, cols: cols.parse()?, pixel_width: 0, pixel_height: 0 };
    let pair = native_pty_system().openpty(size)?;
    let mut cmd = CommandBuilder::new(program);
    cmd.args(rest);
    cmd.env("TERM", "xterm-256color");
    let mut child = pair.slave.spawn_command(cmd)?;
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = reader.read_to_end(&mut bytes);
        let _ = tx.send(bytes);
    });
    child.wait()?;
    drop(pair.master);
    let bytes = rx.recv_timeout(Duration::from_secs(5))?;
    std::fs::write(out, &bytes)?;
    eprintln!("recorded {} bytes to {out}", bytes.len());
    Ok(())
}
