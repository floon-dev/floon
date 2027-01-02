//! Behaviour of the emulator backend and of complete sessions.

use std::{sync::mpsc, time::Duration};

use term::{
    Attrs, CellWidth, Color, Emulator, GhosttyEmulator, GridSize, KeyCode, KeyInput, Modifiers,
    ProgramStatus, Screen, Scroll, SpawnSpec, TerminalEvent, TerminalSession,
};

fn emulate(output: &[u8]) -> Screen {
    let mut emulator = GhosttyEmulator::new(GridSize::new(20, 4)).unwrap();
    emulator.feed(output, &mut Vec::new());
    emulator.snapshot().unwrap().expect("output changes the screen")
}

fn row_text(screen: &Screen, y: u16) -> String {
    screen
        .row(y)
        .unwrap()
        .iter()
        .map(|cell| if cell.symbol.is_empty() { " " } else { cell.symbol.as_str() })
        .collect::<String>()
        .trim_end()
        .to_owned()
}

#[test]
fn renders_text_and_cursor() {
    let screen = emulate(b"hello\r\nworld");
    assert_eq!(row_text(&screen, 0), "hello");
    assert_eq!(row_text(&screen, 1), "world");
    let cursor = screen.cursor().unwrap();
    assert_eq!((cursor.x, cursor.y), (5, 1));
}

#[test]
fn keeps_palette_colors_symbolic_and_rgb_exact() {
    let screen = emulate(b"\x1b[1;31mA\x1b[0m\x1b[38;2;1;2;3mB");
    let row = screen.row(0).unwrap();
    assert_eq!(row[0].fg, Color::Indexed(1));
    assert!(row[0].attrs.contains(Attrs::BOLD));
    assert_eq!(row[1].fg, Color::Rgb(1, 2, 3));
}

#[test]
fn wide_characters_occupy_two_cells() {
    let screen = emulate("界a".as_bytes());
    let row = screen.row(0).unwrap();
    assert_eq!(row[0].width, CellWidth::Wide);
    assert_eq!(row[1].width, CellWidth::Spacer);
    assert_eq!(row[2].symbol, "a");
}

#[test]
fn answers_device_attribute_queries() {
    let mut emulator = GhosttyEmulator::new(GridSize::new(20, 4)).unwrap();
    let mut replies = Vec::new();
    emulator.feed(b"\x1b[c", &mut replies);
    assert!(replies.starts_with(b"\x1b[?"), "unexpected reply {replies:?}");
}

#[test]
fn encodes_control_keys() {
    let mut emulator = GhosttyEmulator::new(GridSize::new(20, 4)).unwrap();
    let mut out = Vec::new();
    emulator.encode_key(KeyInput::new(KeyCode::Char('c'), Modifiers::CTRL), &mut out).unwrap();
    emulator.encode_key(KeyInput::new(KeyCode::Char('x'), Modifiers::empty()), &mut out).unwrap();
    emulator.encode_key(KeyInput::new(KeyCode::Enter, Modifiers::empty()), &mut out).unwrap();
    assert_eq!(out, b"\x03x\r");
}

#[test]
fn alt_reaches_programs_on_every_system() {
    let mut emulator = GhosttyEmulator::new(GridSize::new(10, 2)).unwrap();
    let mut out = Vec::new();
    for code in [KeyCode::Char('t'), KeyCode::Enter] {
        emulator.encode_key(KeyInput::new(code, Modifiers::ALT), &mut out).unwrap();
    }
    assert_eq!(out, b"\x1bt\x1b\r");
}

#[test]
fn encodes_long_key_sequences_after_others() {
    // Programs that ask for every key reported (the kitty keyboard
    // protocol, as Claude Code does) get sequences of a dozen bytes; keys
    // typed together are encoded one after the other into one buffer.
    let mut emulator = GhosttyEmulator::new(GridSize::new(20, 4)).unwrap();
    emulator.feed(b"\x1b[>31u", &mut Vec::new());
    let key = KeyInput::new(KeyCode::Down, Modifiers::CTRL | Modifiers::SHIFT);
    for before in 0..32 {
        for room in 0..8 {
            let mut out = Vec::with_capacity(before + room);
            out.resize(before, b'x');
            emulator.encode_key(key, &mut out).unwrap();
            assert!(out.len() > before, "nothing encoded after {before} bytes");
        }
    }
}

#[test]
fn brackets_paste_when_the_program_asks_for_it() {
    let mut emulator = GhosttyEmulator::new(GridSize::new(20, 4)).unwrap();
    emulator.feed(b"\x1b[?2004h", &mut Vec::new());
    let mut out = Vec::new();
    emulator.encode_paste("hi", &mut out).unwrap();
    assert_eq!(out, b"\x1b[200~hi\x1b[201~");
}

#[test]
fn tells_of_the_focus_only_a_program_that_asks() {
    let mut emulator = GhosttyEmulator::new(GridSize::new(20, 4)).unwrap();
    let mut out = Vec::new();
    emulator.encode_focus(false, &mut out).unwrap();
    assert_eq!(out, b"");
    emulator.feed(b"\x1b[?1004h", &mut Vec::new());
    emulator.encode_focus(false, &mut out).unwrap();
    emulator.encode_focus(true, &mut out).unwrap();
    assert_eq!(out, b"\x1b[O\x1b[I");
}

#[test]
fn session_runs_a_program_and_reports_its_exit() {
    let (tx, rx) = mpsc::channel();
    let spec = SpawnSpec {
        program: Some("sh".into()),
        args: vec!["-c".into(), "printf 'from child'; exit 3".into()],
        ..SpawnSpec::default()
    };
    let handle = TerminalSession::spawn(
        &spec,
        GridSize::new(40, 5),
        GhosttyEmulator::factory(),
        Box::new(move |event| {
            let _ = tx.send(event);
        }),
    )
    .unwrap();

    let exit = loop {
        match rx.recv_timeout(Duration::from_secs(10)).expect("session event") {
            TerminalEvent::Exited { code } => break code,
            TerminalEvent::ScreenChanged { .. } | TerminalEvent::Status(_) => {}
        }
    };
    assert_eq!(exit, 3);
    assert_eq!(row_text(&handle.screen(), 0), "from child");
}

#[test]
fn reports_and_moves_the_scroll_position() {
    let mut emulator = GhosttyEmulator::new(GridSize::new(20, 4)).unwrap();
    let lines = (0..10).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\r\n") + "\r\n";
    emulator.feed(lines.as_bytes(), &mut Vec::new());
    let screen = emulator.snapshot().unwrap().unwrap();
    let scroll = screen.info().scroll;
    assert!(scroll.scrollable());
    assert!(!scroll.scrolled_back());
    assert_eq!(scroll.visible, 4);

    emulator.scroll(Scroll::To(2));
    let screen = emulator.snapshot().unwrap().unwrap();
    assert_eq!(screen.info().scroll.offset, 2);
    assert_eq!(row_text(&screen, 0), "line 2");
    assert!(screen.info().scroll.scrolled_back());
}

#[test]
fn programs_that_ask_may_report_their_status() {
    let (tx, rx) = mpsc::channel();
    // Asks, shows the answer it read, then reports that it works.
    let script = r#"stty raw -echo
printf '\033]7501;?\033\\'
IFS= read -r -d '\' answer
printf 'got %s|' "${answer:1:7}"
printf '\033]7501;state=working:app=test\007'
sleep 0.2"#;
    let spec = SpawnSpec {
        program: Some("bash".into()),
        args: vec!["-c".into(), script.into()],
        ..SpawnSpec::default()
    };
    let handle = TerminalSession::spawn(
        &spec,
        GridSize::new(40, 5),
        GhosttyEmulator::factory(),
        Box::new(move |event| {
            let _ = tx.send(event);
        }),
    )
    .unwrap();

    let mut statuses = Vec::new();
    loop {
        match rx.recv_timeout(Duration::from_secs(10)).expect("session event") {
            TerminalEvent::Exited { .. } => break,
            TerminalEvent::Status(status) => statuses.push(status),
            TerminalEvent::ScreenChanged { .. } => {}
        }
    }
    assert_eq!(statuses, [ProgramStatus::Working]);
    assert_eq!(row_text(&handle.screen(), 0), "got ]7501;?|");
}

#[test]
fn a_cursor_that_only_moves_is_shown() {
    let mut emulator = GhosttyEmulator::new(GridSize::new(20, 4)).unwrap();
    emulator.feed(b"one two", &mut Vec::new());
    assert!(emulator.snapshot().unwrap().is_some());
    // Like a prompt's cursor jumping back a word, without writing anything.
    emulator.feed(b"\x1b[3D", &mut Vec::new());
    let screen = emulator.snapshot().unwrap().expect("the cursor moved");
    let cursor = screen.cursor().unwrap();
    assert_eq!((cursor.x, cursor.y), (4, 0));
    // And when it was hidden and shows again.
    emulator.feed(b"\x1b[?25l", &mut Vec::new());
    assert!(emulator.snapshot().unwrap().expect("the cursor hid").cursor().is_none());
    emulator.feed(b"\x1b[?25h", &mut Vec::new());
    assert!(emulator.snapshot().unwrap().expect("the cursor showed").cursor().is_some());
}

#[test]
fn snapshots_after_partial_redraws_match_a_fresh_emulator() {
    // A status block redrawn in place, line by line, like agents do; then
    // scrolling, colors and a resize.
    let steps: [&[u8]; 6] = [
        b"one\r\ntwo\r\nthree\r\nfour",
        b"\x1b[2A\r\x1b[2K\x1b[31mTWO\x1b[0m",
        b"\x1b[1B\r\x1b[2Kthree again",
        b"\r\n\r\nfive\r\nsix",
        b"\x1b[H\x1b[2Ktop",
        b"\x1b[2J\x1b[Hcleared",
    ];
    let mut live = GhosttyEmulator::new(GridSize::new(20, 4)).unwrap();
    let mut fed = Vec::new();
    for step in steps {
        live.feed(step, &mut Vec::new());
        fed.extend_from_slice(step);
        let screen = live.snapshot().unwrap().expect("each step changes the screen");
        assert_eq!(screen, emulate(&fed), "after {:?}", String::from_utf8_lossy(step));
    }
    live.resize(GridSize::new(12, 3)).unwrap();
    live.feed(b"!", &mut Vec::new());
    let mut fresh = GhosttyEmulator::new(GridSize::new(20, 4)).unwrap();
    fresh.feed(&fed, &mut Vec::new());
    fresh.resize(GridSize::new(12, 3)).unwrap();
    fresh.feed(b"!", &mut Vec::new());
    assert_eq!(live.snapshot().unwrap(), fresh.snapshot().unwrap());
}

/// Starts `script` in `sh`; returns the session and its events.
fn start(script: &str) -> (term::TerminalHandle, mpsc::Receiver<TerminalEvent>) {
    let (tx, rx) = mpsc::channel();
    let spec = SpawnSpec {
        program: Some("sh".into()),
        args: vec!["-c".into(), script.into()],
        ..SpawnSpec::default()
    };
    let events = Box::new(move |event| {
        let _ = tx.send(event);
    });
    let handle =
        TerminalSession::spawn(&spec, GridSize::new(40, 5), GhosttyEmulator::factory(), events)
            .unwrap();
    (handle, rx)
}

fn exited(rx: &mpsc::Receiver<TerminalEvent>) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(TerminalEvent::Exited { .. }) => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    false
}

#[test]
fn a_program_that_reads_no_input_does_not_hold_up_its_session() {
    // Far more than the terminal buffers for a program's input.
    let (handle, rx) = start("stty raw -echo; sleep 30");
    std::thread::sleep(Duration::from_millis(200));
    handle.paste("x".repeat(1024 * 1024)).unwrap();
    handle.kill().unwrap();
    assert!(exited(&rx), "the session did not end");
}

#[test]
fn a_program_that_writes_without_end_can_be_stopped() {
    let (handle, rx) = start("yes 'a long line of output from a busy program'");
    let mut screens = 0;
    while screens < 3 {
        if let TerminalEvent::ScreenChanged { .. } =
            rx.recv_timeout(Duration::from_secs(10)).expect("screens while it writes")
        {
            screens += 1;
        }
    }
    handle.kill().unwrap();
    assert!(exited(&rx), "the session did not end");
}
