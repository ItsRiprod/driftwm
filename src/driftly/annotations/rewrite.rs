use std::ops::Range;

pub type Position = (usize, usize);

#[derive(Debug, PartialEq, Eq)]
pub struct Rewrite {
    pub text: String,
    pub cursor: Position,
    pub anchor: Option<Position>,
}

pub struct Lines {
    pub starts: Vec<usize>,
    len: usize,
}

impl Lines {
    pub fn of(text: &str) -> Self {
        let breaks = text.match_indices('\n').map(|(at, _)| at + 1);
        Self {
            starts: std::iter::once(0).chain(breaks).collect(),
            len: text.len(),
        }
    }

    pub fn range(&self, line: usize) -> Option<Range<usize>> {
        let start = *self.starts.get(line)?;
        let end = self.starts.get(line + 1).map_or(self.len, |next| next - 1);
        Some(start..end)
    }

    pub fn line(&self, at: usize) -> usize {
        self.starts.partition_point(|start| *start <= at) - 1
    }

    pub fn column(&self, at: usize) -> usize {
        at - self.starts[self.line(at)]
    }
}

pub struct Shift {
    pub line: usize,
    pub at: usize,
    pub removed: usize,
    pub inserted: String,
}

pub fn shifted(shifts: &[Shift], (line, index): Position) -> Position {
    let mut moved = index;
    for shift in shifts.iter().filter(|shift| shift.line == line) {
        if index >= shift.at + shift.removed {
            moved = moved + shift.inserted.len() - shift.removed;
        } else if index > shift.at {
            moved = moved + shift.at + shift.inserted.len() - index;
        }
    }
    (line, moved)
}

pub fn applied(text: &str, shifts: &[Shift]) -> String {
    let lines = Lines::of(text);
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for shift in shifts {
        let at = lines.starts[shift.line] + shift.at;
        out.push_str(&text[copied..at]);
        out.push_str(&shift.inserted);
        copied = at + shift.removed;
    }
    out.push_str(&text[copied..]);
    out
}

pub fn blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

pub fn leading(text: &str, keep: impl Fn(u8) -> bool) -> usize {
    text.bytes().take_while(|byte| keep(*byte)).count()
}
