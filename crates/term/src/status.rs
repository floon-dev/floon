//! Program status reports (OSC 7501): a program that knows its own state
//! tells the terminal, e.g. Claude Code whether it works on a turn, waits
//! for the user or is done.
//!
//! The program first asks `ESC ] 7501 ; ? ST`, and reports only when the
//! terminal answers. A report is `ESC ] 7501 ; state=<state>:app=<name>…
//! ST`, with `key=value` fields separated by `:`; `state=clear` withdraws
//! it. Reports with an `id` field are about the program's helpers (e.g.
//! subagents) and are left out: the program's own state is the one
//! without.

/// The state a program reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramStatus {
    /// Working on what it was asked.
    Working,
    /// Waiting for the user: a permission, a question, a sign-in.
    Blocked,
    /// Finished what it was asked.
    Done,
    /// Nothing to do.
    Idle,
    /// Its last task failed.
    Error,
    /// Reports no state (any more), e.g. when it ends.
    Clear,
}

/// What a program's output said about its status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusMessage {
    /// Whether the terminal takes reports.
    Query,
    Report(ProgramStatus),
}

/// The answer to [`StatusMessage::Query`]: reports are welcome.
pub(crate) const QUERY_REPLY: &[u8] = b"\x1b]7501;?\x1b\\";

const INTRODUCER: &[u8] = b"\x1b]7501;";

/// Longer sequences are not status reports; they are dropped unread.
const MAX_SEQUENCE: usize = 4096;

/// Finds status sequences in a program's output, also where they are split
/// across reads. The output itself goes to the emulator unchanged.
#[derive(Debug, Default)]
pub(crate) struct StatusScanner {
    /// The start of a sequence whose end has not arrived yet.
    pending: Vec<u8>,
}

impl StatusScanner {
    pub(crate) fn scan(&mut self, output: &[u8], found: &mut Vec<StatusMessage>) {
        // Cheap for the usual output, which holds no sequence at all.
        if self.pending.is_empty() && !output.contains(&0x1b) {
            return;
        }
        let joined;
        let mut data = output;
        if !self.pending.is_empty() {
            let mut buffer = std::mem::take(&mut self.pending);
            buffer.extend_from_slice(output);
            joined = buffer;
            data = &joined;
        }
        let mut at = 0;
        while let Some(start) = find_escape(data, at) {
            let rest = &data[start..];
            if rest.len() < INTRODUCER.len() {
                // Maybe the beginning of one.
                if INTRODUCER.starts_with(rest) {
                    self.pending = rest.to_vec();
                }
                return;
            }
            if !rest.starts_with(INTRODUCER) {
                at = start + 1;
                continue;
            }
            let body = &rest[INTRODUCER.len()..];
            let Some((end, length)) = terminator(body) else {
                if rest.len() <= MAX_SEQUENCE {
                    self.pending = rest.to_vec();
                }
                return;
            };
            if let Some(message) = parse(&body[..end]) {
                found.push(message);
            }
            at = start + INTRODUCER.len() + end + length;
        }
    }
}

fn find_escape(data: &[u8], from: usize) -> Option<usize> {
    data.get(from..)?.iter().position(|byte| *byte == 0x1b).map(|offset| from + offset)
}

/// Where the body ends, and the length of what ends it: BEL or `ESC \`.
fn terminator(body: &[u8]) -> Option<(usize, usize)> {
    let position = body.iter().position(|byte| *byte == 0x07 || *byte == 0x1b)?;
    if body[position] == 0x07 {
        return Some((position, 1));
    }
    match body.get(position + 1) {
        Some(b'\\') => Some((position, 2)),
        // Another sequence starts: this one was cut off.
        Some(_) => Some((position, 0)),
        None => None,
    }
}

fn parse(body: &[u8]) -> Option<StatusMessage> {
    let body = std::str::from_utf8(body).ok()?;
    if body.starts_with('?') {
        return Some(StatusMessage::Query);
    }
    let mut state = None;
    for field in body.split(':') {
        let (key, value) = field.split_once('=').unwrap_or((field, ""));
        match key {
            "state" => state = Some(value),
            "id" => return None,
            _ => {}
        }
    }
    let status = match state? {
        "working" => ProgramStatus::Working,
        "blocked" => ProgramStatus::Blocked,
        "done" => ProgramStatus::Done,
        "idle" => ProgramStatus::Idle,
        "error" => ProgramStatus::Error,
        "clear" => ProgramStatus::Clear,
        _ => return None,
    };
    Some(StatusMessage::Report(status))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(chunks: &[&[u8]]) -> Vec<StatusMessage> {
        let mut scanner = StatusScanner::default();
        let mut found = Vec::new();
        for chunk in chunks {
            scanner.scan(chunk, &mut found);
        }
        found
    }

    #[test]
    fn reports_and_queries_are_read() {
        let output = b"text\x1b]7501;?\x1b\\more\x1b]7501;state=working:app=claude-code\x07\
            \x1b]7501;state=blocked:app=claude-code:kind=permission:msg=YQ==\x1b\\";
        assert_eq!(
            scan(&[output]),
            [
                StatusMessage::Query,
                StatusMessage::Report(ProgramStatus::Working),
                StatusMessage::Report(ProgramStatus::Blocked),
            ]
        );
    }

    #[test]
    fn sequences_split_across_reads_are_read() {
        let output = b"a\x1b]7501;state=done:app=claude-code\x1b\\b";
        for split in 1..output.len() {
            let (first, second) = output.split_at(split);
            assert_eq!(
                scan(&[first, second]),
                [StatusMessage::Report(ProgramStatus::Done)],
                "split at {split}"
            );
        }
    }

    #[test]
    fn helpers_and_other_sequences_are_left_out() {
        let output = b"\x1b]7501;state=working:app=claude-code:id=agent-1\x07\
            \x1b]0;title\x07\x1b[31mred\x1b]9;4;3;\x07\x1b]7501;state=sleeping\x07";
        assert_eq!(scan(&[output]), []);
    }

    #[test]
    fn a_withdrawn_report_is_read() {
        assert_eq!(
            scan(&[b"\x1b]7501;state=clear\x1b\\"]),
            [StatusMessage::Report(ProgramStatus::Clear)]
        );
    }

    #[test]
    fn an_unended_sequence_does_not_grow_forever() {
        let mut scanner = StatusScanner::default();
        let mut found = Vec::new();
        scanner.scan(b"\x1b]7501;state=", &mut found);
        scanner.scan(&vec![b'x'; MAX_SEQUENCE * 2], &mut found);
        assert_eq!(scanner.pending, b"");
        assert_eq!(found, []);
    }
}
