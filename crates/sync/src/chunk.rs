//! Cutting a file into pieces of about 1 MB where its content says, so
//! that a change moves no cuts but those near it: content-defined
//! chunking with a gear hash. Where the hash calls for a cut, the piece
//! ends at the next line end, so a line is never split while it can be
//! helped.
//!
//! The cuts are no part of the format: restoring only joins the pieces.
//! Other cuts would only store more again.

use std::ops::Range;

/// No piece is smaller, but the last.
const MIN: usize = 256 << 10;
/// No piece is larger.
const MAX: usize = 4 << 20;
/// The hash calls for a cut about once in this many bytes (2^20).
const MASK: u64 = !0 << (64 - 20);

/// The pieces of `bytes`, in order, covering all of it.
pub(crate) fn cut(bytes: &[u8]) -> Vec<Range<usize>> {
    let mut pieces = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        let end = next_cut(&bytes[start..]) + start;
        pieces.push(start..end);
        start = end;
    }
    pieces
}

/// The length of the piece at the start of `bytes`.
fn next_cut(bytes: &[u8]) -> usize {
    if bytes.len() <= MIN {
        return bytes.len();
    }
    let limit = bytes.len().min(MAX);
    let mut hash: u64 = 0;
    // The hash covers the 64 bytes before a cut: start it a little early.
    for (at, &byte) in bytes.iter().enumerate().take(limit).skip(MIN - 64) {
        hash = (hash << 1).wrapping_add(GEAR[usize::from(byte)]);
        if at >= MIN && hash & MASK == 0 {
            return line_end(bytes, at, limit);
        }
    }
    if limit == bytes.len() {
        return limit;
    }
    // No cut called for: at the last line end, else where it must.
    bytes[MIN..limit].iter().rposition(|&byte| byte == b'\n').map_or(limit, |at| MIN + at + 1)
}

/// Just after the first line end from `at`, else at `limit`.
fn line_end(bytes: &[u8], at: usize, limit: usize) -> usize {
    bytes[at..limit].iter().position(|&byte| byte == b'\n').map_or(limit, |offset| at + offset + 1)
}

/// A random number for each byte value, the same in every floon.
const GEAR: [u64; 256] = gear();

const fn gear() -> [u64; 256] {
    // SplitMix64, from a fixed seed.
    let mut table = [0; 256];
    let mut state: u64 = 0x666c_6f6f_6e00_0001;
    let mut at = 0;
    while at < 256 {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        table[at] = z ^ (z >> 31);
        at += 1;
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of varied text, like a session's: `count` of them, from `seed`.
    pub(crate) fn lines(count: usize, seed: u64) -> Vec<u8> {
        const WORDS: [&str; 16] = [
            "the", "file", "agent", "turn", "error", "fn", "let", "return", "session", "sync",
            "piece", "{", "}", "self", "value", "path",
        ];
        let mut state = seed | 1;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut out = Vec::new();
        for n in 0..count {
            out.extend_from_slice(format!("{{\"n\":{n},\"text\":\"").as_bytes());
            for _ in 0..(20 + next() % 60) {
                let word = WORDS[(next() % 16) as usize];
                out.extend_from_slice(word.as_bytes());
                out.extend_from_slice(format!(" {} ", next() % 1000).as_bytes());
            }
            out.extend_from_slice(b"\"}\n");
        }
        out
    }

    fn pieces(bytes: &[u8]) -> Vec<&[u8]> {
        cut(bytes).into_iter().map(|range| &bytes[range]).collect()
    }

    #[test]
    fn pieces_cover_the_file_and_end_at_line_ends() {
        let bytes = lines(40_000, 1);
        let ranges = cut(&bytes);
        assert_eq!(ranges.first().unwrap().start, 0);
        assert_eq!(ranges.last().unwrap().end, bytes.len());
        assert!(ranges.windows(2).all(|pair| pair[0].end == pair[1].start));
        for range in &ranges[..ranges.len() - 1] {
            assert!(range.len() >= MIN && range.len() <= MAX, "{}", range.len());
            assert_eq!(bytes[range.end - 1], b'\n');
        }
        let average = bytes.len() / ranges.len();
        assert!(average > 512 << 10 && average < 3 << 20, "{average}");
    }

    #[test]
    fn growing_changes_only_the_last_piece() {
        let mut bytes = lines(40_000, 2);
        let before = pieces(&bytes).iter().map(|p| p.to_vec()).collect::<Vec<_>>();
        bytes.extend(lines(500, 3));
        let after = pieces(&bytes);
        let kept = before.iter().zip(&after).take_while(|(a, b)| a == b).count();
        assert!(kept >= before.len() - 1, "{kept} of {}", before.len());
    }

    #[test]
    fn a_change_in_the_middle_moves_no_cuts_far_from_it() {
        let bytes = lines(40_000, 4);
        let mut changed = bytes.clone();
        let middle = changed.len() / 2;
        changed.splice(middle..middle, b"{\"inserted\":true}\n".iter().copied());
        let before: std::collections::HashSet<_> = pieces(&bytes).into_iter().collect();
        let after = pieces(&changed);
        let new = after.iter().filter(|piece| !before.contains(*piece)).count();
        assert!(new <= 2, "{new} new pieces of {}", after.len());
    }

    #[test]
    fn small_files_are_one_piece_and_long_lines_are_cut_at_the_most() {
        assert_eq!(cut(b"short\n"), vec![0..6]);
        assert_eq!(cut(b""), Vec::new());
        let one_line = vec![b'x'; 9 << 20];
        assert!(cut(&one_line).iter().all(|range| range.len() <= MAX));
    }
}
