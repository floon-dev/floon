//! Brings two changes of the same text together: that of the user, who
//! types, and that of someone else, such as an agent that adds a line. What
//! the user typed is never lost.

use super::markdown::{task, ticked};

/// Lines compared with lines, at most: beyond, a part that changed counts as
/// changed as a whole.
const MOST_COMPARED: usize = 1_000_000;

/// A line of what comes out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Merged {
    pub text: String,
    /// The user's line it is, if it is one of theirs.
    pub from: Option<usize>,
}

/// Both `ours` and `theirs` were `base` before.
pub(super) fn merge<S: AsRef<str>>(base: &[S], ours: &[S], theirs: &[S]) -> Vec<Merged> {
    let (in_ours, in_theirs) = (kept(base, ours), kept(base, theirs));
    let mut all = Vec::new();
    let (mut b, mut o, mut t) = (0, 0, 0);
    loop {
        // Up to the next line that both kept.
        let next = (b..base.len()).find_map(|at| Some((at, in_ours[at]?, in_theirs[at]?)));
        let (to_b, to_o, to_t) = next.unwrap_or((base.len(), ours.len(), theirs.len()));
        part(&base[b..to_b], (&ours[o..to_o], o), &theirs[t..to_t], &mut all);
        if next.is_none() {
            return all;
        }
        all.push(Merged { text: ours[to_o].as_ref().to_owned(), from: Some(to_o) });
        (b, o, t) = (to_b + 1, to_o + 1, to_t + 1);
    }
}

/// A part in which one of them changed something, or both.
fn part<S: AsRef<str>>(base: &[S], (ours, at): (&[S], usize), theirs: &[S], all: &mut Vec<Merged>) {
    let same = |a: &[S], b: &[S]| a.iter().map(S::as_ref).eq(b.iter().map(S::as_ref));
    if same(ours, base) {
        let from = |index: usize| (ours.len() == theirs.len()).then_some(at + index);
        let line = |(index, line): (usize, &S)| Merged {
            text: line.as_ref().to_owned(),
            from: from(index),
        };
        all.extend(theirs.iter().enumerate().map(line));
        return;
    }
    let start = all.len();
    let line = |(index, line): (usize, &S)| Merged {
        text: line.as_ref().to_owned(),
        from: Some(at + index),
    };
    all.extend(ours.iter().enumerate().map(line));
    if same(theirs, base) {
        return;
    }
    // Both changed it: the user's lines stay, with what is new in the others.
    let by_line = base.len() == ours.len() && base.len() == theirs.len();
    let known = |line: &S| base.iter().chain(ours).any(|one| one.as_ref() == line.as_ref());
    for (index, line) in theirs.iter().enumerate().filter(|(_, line)| !known(line)) {
        let line = line.as_ref();
        let done = task(line).map(|task| task.done);
        let same_task =
            |one: &str| done.is_some_and(|done| task(one).is_some() && ticked(one, done) == line);
        let of_base = base.iter().position(|one| same_task(one.as_ref()));
        // The one ticked off, also where the user changed what it says.
        let theirs_now = all[start..].iter().position(|one| same_task(&one.text));
        let in_place = || of_base.filter(|_| base.len() == ours.len());
        match (theirs_now.or_else(in_place), done) {
            (Some(of), Some(done)) => {
                let text = &mut all[start + of].text;
                *text = ticked(text, done);
            }
            // The user took it out.
            _ if of_base.is_some() => {}
            _ if by_line && ours[index].as_ref() == base[index].as_ref() => {
                line.clone_into(&mut all[start + index].text);
            }
            // Changed by both: the user's counts. On an empty line both wrote
            // something new.
            _ if by_line && !base[index].as_ref().trim().is_empty() => {}
            _ => all.push(Merged { text: line.to_owned(), from: None }),
        }
    }
}

/// Where each line of `base` is in `other`, if it is still there: the
/// longest that they have in common.
fn kept<S: AsRef<str>>(base: &[S], other: &[S]) -> Vec<Option<usize>> {
    let same = |a: &S, b: &S| a.as_ref() == b.as_ref();
    let first = base.iter().zip(other).take_while(|(a, b)| same(a, b)).count();
    let (rest, others) = (&base[first..], &other[first..]);
    let last = rest.iter().rev().zip(others.iter().rev()).take_while(|(a, b)| same(a, b)).count();
    let mut kept: Vec<_> = (0..first).map(Some).collect();
    let (middle, others) = (&rest[..rest.len() - last], &others[..others.len() - last]);
    kept.extend(in_common(middle, others, first));
    kept.extend((other.len() - last..other.len()).map(Some));
    kept
}

fn in_common<S: AsRef<str>>(base: &[S], other: &[S], from: usize) -> Vec<Option<usize>> {
    let mut kept = vec![None; base.len()];
    if base.is_empty() || other.is_empty() || base.len() * other.len() > MOST_COMPARED {
        return kept;
    }
    let wide = other.len() + 1;
    let mut longest = vec![0u32; (base.len() + 1) * wide];
    for (b, line) in base.iter().enumerate().rev() {
        for (o, one) in other.iter().enumerate().rev() {
            longest[b * wide + o] = if line.as_ref() == one.as_ref() {
                longest[(b + 1) * wide + o + 1] + 1
            } else {
                longest[(b + 1) * wide + o].max(longest[b * wide + o + 1])
            };
        }
    }
    let (mut b, mut o) = (0, 0);
    while b < base.len() && o < other.len() {
        if base[b].as_ref() == other[o].as_ref() {
            kept[b] = Some(from + o);
            (b, o) = (b + 1, o + 1);
        } else if longest[(b + 1) * wide + o] >= longest[b * wide + o + 1] {
            b += 1;
        } else {
            o += 1;
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged(base: &str, ours: &str, theirs: &str) -> String {
        let lines = |text: &'static str| text.split('\n').collect::<Vec<_>>();
        let (base, ours, theirs) = (base.to_owned(), ours.to_owned(), theirs.to_owned());
        let (base, ours, theirs) = (base.leak(), ours.leak(), theirs.leak());
        let all = merge(&lines(base), &lines(ours), &lines(theirs));
        all.into_iter().map(|line| line.text).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn both_changes_stay() {
        assert_eq!(merged("a\nb", "a!\nb", "a\nb\nc"), "a!\nb\nc");
        assert_eq!(merged("a\nb", "a\nb!", "a\nb\nc"), "a\nb!\nc", "beside each other");
        assert_eq!(merged("a\nb\nc", "a\nc", "a\nb\nc\nd"), "a\nc\nd", "one was taken out");
        assert_eq!(merged("a", "a", "b"), "b");
        assert_eq!(merged("a", "b", "a"), "b");
        assert_eq!(merged("a", "b", "b"), "b", "the same change");
        assert_eq!(merged("", "typed", "theirs"), "typed\ntheirs", "both are new");
        assert_eq!(merged("a", "b", "c"), "b", "the user's counts");
        assert_eq!(merged("a\nb", "A\nb", "a\nB"), "A\nB");
    }

    #[test]
    fn a_task_ticked_off_stays_the_one_it_is() {
        let base = "- [ ] a\n- [ ] b";
        assert_eq!(merged(base, "- [ ] a!\n- [ ] b", "- [x] a\n- [ ] b"), "- [x] a!\n- [ ] b");
        let split = "- [ ] a\n- [ ] b1\n- [ ] b2";
        assert_eq!(merged(base, split, "- [x] a\n- [ ] b"), "- [x] a\n- [ ] b1\n- [ ] b2");
        assert_eq!(merged(base, "- [ ] b!", "- [x] a\n- [ ] b"), "- [ ] b!", "taken out");
    }

    #[test]
    fn what_the_user_typed_is_never_lost() {
        // Every pair of changes of a short text.
        let texts = ["", "a", "a\nb", "b\na", "x\na\nb", "a\nx\nb", "a\nb\nx", "ax\nb", "a\nbx"];
        for base in texts {
            for ours in texts {
                for theirs in texts {
                    let all = merged(base, ours, theirs);
                    let is_new = |line: &&str| line.contains('x') && !base.contains('x');
                    for line in ours.split('\n').filter(is_new) {
                        assert!(all.contains(line), "{base:?} {ours:?} {theirs:?}: {all:?}");
                    }
                }
            }
        }
    }
}
