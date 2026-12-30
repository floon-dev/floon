//! Which tabs of an area have room for their names in its top line.

/// Columns of a name beside its own: a space before and after it, and the
/// frame's line up to the next one.
pub const AROUND: u16 = 3;

/// Columns of the sign of the list, and the space after it. The space before
/// it is that of the last name.
pub const SIGN: u16 = 2;

/// How an area's names share the columns there are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabLine {
    /// Those with room, from left to right.
    pub shown: Vec<usize>,
    /// How many have none: they are in the list.
    pub hidden: usize,
}

impl TabLine {
    /// The tabs with `names` of so many columns in `room` columns, with the
    /// sign of the list. The first ones keep their place, and the one that
    /// shows, `active`, always has one.
    #[must_use]
    pub fn fit(names: &[u16], active: usize, room: u16) -> Self {
        let taken = |at: usize| names.get(at).map_or(0, |name| name.saturating_add(AROUND));
        // No line follows the last one.
        let room = (room + 1).saturating_sub(SIGN);
        let all = (0..names.len()).fold(0_u16, |sum, at| sum.saturating_add(taken(at)));
        if all <= room {
            return Self { shown: (0..names.len()).collect(), hidden: 0 };
        }
        let mut left = room.saturating_sub(taken(active) + more_width(names.len()));
        let others = (0..names.len()).filter(|at| *at != active).take_while(|at| {
            let rest = left.checked_sub(taken(*at));
            left = rest.unwrap_or(left);
            rest.is_some()
        });
        let mut shown: Vec<_> = others.chain([active]).collect();
        shown.sort_unstable();
        Self { hidden: names.len().saturating_sub(shown.len()), shown }
    }

    /// How many tabs have no room, before the sign of the list.
    #[must_use]
    pub fn more(&self) -> String {
        if self.hidden == 0 { String::new() } else { format!("+{} ", self.hidden) }
    }
}

/// The columns [`TabLine::more`] has at most, with `count` tabs.
fn more_width(count: usize) -> u16 {
    if count > 10 { 4 } else { 3 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_make_do_with_the_room_there_is() {
        // " Files ─ Git ─ Database ─ CI ⌄ " has 31 columns.
        let names = [5, 3, 8, 2];
        let fit = |active, room| {
            let line = TabLine::fit(&names, active, room);
            (line.shown, line.hidden)
        };
        assert_eq!(fit(0, 31), (vec![0, 1, 2, 3], 0));
        assert_eq!(fit(0, 30), (vec![0, 1, 2], 1));
        assert_eq!(fit(0, 28), (vec![0, 1], 2));
        // The one that shows takes the place of the last ones.
        assert_eq!(fit(3, 30), (vec![0, 1, 3], 1));
        assert_eq!(fit(2, 30), (vec![0, 1, 2], 1));
        assert_eq!(fit(2, 16), (vec![2], 3));
        assert_eq!(fit(2, 0), (vec![2], 3));
    }

    #[test]
    fn what_shows_fits_as_soon_as_two_do() {
        for count in 1..14_u16 {
            let names: Vec<u16> = (0..count).map(|at| 2 + at * 7 % 11).collect();
            for (active, room) in (0..names.len()).flat_map(|at| (0..120).map(move |r| (at, r))) {
                let line = TabLine::fit(&names, active, room);
                assert!(line.shown.contains(&active) && line.shown.is_sorted());
                assert_eq!(line.shown.len() + line.hidden, names.len());
                let more = u16::try_from(line.more().len()).unwrap();
                let taken: u16 = line.shown.iter().map(|at| names[*at] + AROUND).sum();
                let fits = taken + SIGN + more <= room + 1;
                assert!(fits || line.shown.len() == 1, "{line:?} of {names:?} in {room}");
            }
        }
    }
}
