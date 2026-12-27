use std::collections::BTreeMap;
use std::ffi::OsString;
use std::ops::RangeInclusive;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use crate::changes::error::ChangesError;
use crate::modules::spelling::spelled_as_on_disk;

const NO_FILE: &[u8] = b"/dev/null";

#[derive(Debug, PartialEq, Eq)]
pub enum ChangedLines {
    All,
    Ranges(Vec<RangeInclusive<usize>>),
}

impl ChangedLines {
    pub fn intersects(&self, lines: &RangeInclusive<usize>) -> bool {
        match self {
            Self::All => true,
            Self::Ranges(ranges) => ranges
                .iter()
                .any(|range| range.start() <= lines.end() && lines.start() <= range.end()),
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ChangedFiles(BTreeMap<PathBuf, ChangedLines>);

impl ChangedFiles {
    pub fn parse(repository: &Path, patch: &[u8], new_files: &[u8]) -> Result<Self, ChangesError> {
        let path_of = |name: Vec<u8>| {
            let path = repository.join(OsString::from_vec(name));
            spelled_as_on_disk(&path)
        };
        let mut files = BTreeMap::new();
        let mut current: Option<PathBuf> = None;
        let mut content_lines_left = 0;
        for line in patch.split(|&byte| byte == b'\n') {
            let unreadable = || ChangesError::Output(String::from_utf8_lossy(line).into());
            if content_lines_left > 0 && matches!(line.first(), Some(b'-' | b'+')) {
                content_lines_left -= 1;
            } else if line.starts_with(b"diff --git ") {
                current = None;
            } else if let Some(name) = line.strip_prefix(b"+++ ") {
                let name = parse_name(name).ok_or_else(unreadable)?;
                current = (name != NO_FILE).then(|| path_of(name));
            } else if line.starts_with(b"@@ ") {
                let hunk = Hunk::parse(line).ok_or_else(unreadable)?;
                content_lines_left = hunk.old_count + hunk.new_count;
                if let (Some(file), Some(lines)) = (&current, hunk.new_lines()) {
                    let changed = files
                        .entry(file.clone())
                        .or_insert(ChangedLines::Ranges(vec![]));
                    if let ChangedLines::Ranges(ranges) = changed {
                        ranges.push(lines);
                    }
                }
            }
        }
        for name in new_files.split(|&byte| byte == 0) {
            if !name.is_empty() {
                files.insert(path_of(name.into()), ChangedLines::All);
            }
        }
        Ok(Self(files))
    }

    pub fn of_file(&self, file: &Path) -> Option<&ChangedLines> {
        self.0.get(file)
    }

    pub fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.0.keys()
    }
}

struct Hunk {
    old_count: usize,
    new_start: usize,
    new_count: usize,
}

impl Hunk {
    fn parse(line: &[u8]) -> Option<Self> {
        let line = str::from_utf8(line.split(|&byte| byte == b'@').nth(2)?).ok()?;
        let mut sides = line.split_whitespace();
        let (_, old_count) = parse_side(sides.next()?.strip_prefix('-')?)?;
        let (new_start, new_count) = parse_side(sides.next()?.strip_prefix('+')?)?;
        Some(Self {
            old_count,
            new_start,
            new_count,
        })
    }

    fn new_lines(&self) -> Option<RangeInclusive<usize>> {
        let last = (self.new_start + self.new_count).checked_sub(1)?;
        (self.new_count > 0).then_some(self.new_start..=last)
    }
}

fn parse_side(side: &str) -> Option<(usize, usize)> {
    match side.split_once(',') {
        Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
        None => Some((side.parse().ok()?, 1)),
    }
}

fn parse_name(name: &[u8]) -> Option<Vec<u8>> {
    let Some(quoted) = name.strip_prefix(b"\"") else {
        return Some(name.strip_suffix(b"\t").unwrap_or(name).into());
    };
    let quoted = quoted.strip_suffix(b"\t").unwrap_or(quoted);
    let mut bytes = quoted.strip_suffix(b"\"")?.iter().copied();
    let mut parsed = vec![];
    while let Some(byte) = bytes.next() {
        parsed.push(match byte {
            b'\\' => match bytes.next()? {
                b'a' => 7,
                b'b' => 8,
                b't' => b'\t',
                b'n' => b'\n',
                b'v' => 11,
                b'f' => 12,
                b'r' => b'\r',
                first @ b'0'..=b'3' => {
                    let digit = |byte: u8| (b'0'..=b'7').contains(&byte).then(|| byte - b'0');
                    digit(first)? * 64 + digit(bytes.next()?)? * 8 + digit(bytes.next()?)?
                }
                escaped => escaped,
            },
            byte => byte,
        });
    }
    Some(parsed)
}
