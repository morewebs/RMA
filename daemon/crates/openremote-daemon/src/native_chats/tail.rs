use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};

pub(super) struct Record {
    pub offset: u64,
    pub value: Option<Value>,
}

pub(super) struct Page {
    pub records: Vec<Record>,
    pub before: Option<u64>,
    pub next: u64,
    pub more: bool,
}

pub(super) fn after(
    file: &mut (impl Read + Seek),
    start: u64,
    limit: usize,
    max_line: usize,
) -> io::Result<Page> {
    let end = file.seek(SeekFrom::End(0))?;
    forward(file, start, end, limit, max_line)
}

pub(super) fn latest(
    file: &mut (impl Read + Seek),
    before: Option<u64>,
    limit: usize,
    max_line: usize,
) -> io::Result<Page> {
    let len = file.seek(SeekFrom::End(0))?;
    let mut cursor = before.unwrap_or(len);
    if cursor > len {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut delimiters = 0;
    let mut end = 0;
    let mut block = [0; 8192];
    while cursor > 0 {
        let n = cursor.min(block.len() as u64) as usize;
        cursor -= n as u64;
        file.seek(SeekFrom::Start(cursor))?;
        file.read_exact(&mut block[..n])?;
        for (i, _) in block[..n]
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, b)| **b == b'\n')
        {
            let next = cursor + i as u64 + 1;
            if delimiters == 0 {
                end = next;
            } else if delimiters == limit {
                return forward(file, next, end, limit, max_line);
            }
            delimiters += 1;
        }
    }
    forward(file, 0, end, limit, max_line)
}

/// Whether a record starts at `offset`.
pub(super) fn starts_at(file: &mut (impl Read + Seek), offset: u64) -> io::Result<bool> {
    if offset == 0 {
        return Ok(true);
    }
    let mut last = [0];
    file.seek(SeekFrom::Start(offset - 1))?;
    file.read_exact(&mut last)?;
    Ok(last == *b"\n")
}

fn forward(
    file: &mut (impl Read + Seek),
    start: u64,
    end: u64,
    limit: usize,
    max_line: usize,
) -> io::Result<Page> {
    if start > end {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    file.seek(SeekFrom::Start(start))?;
    let mut reader = BufReader::new(Read::take(&mut *file, end - start));
    let mut records = Vec::new();
    let next = if limit == 0 {
        start
    } else {
        lines(&mut reader, start, max_line, |offset, line| {
            records.push(Record {
                offset,
                value: line.and_then(|line| serde_json::from_slice(line).ok()),
            });
            records.len() < limit
        })?
    };
    Ok(Page {
        more: records.len() == limit && next < end,
        records,
        before: (start > 0).then_some(start),
        next,
    })
}

/// Gives `each` every whole line from here on, with where it starts, until it
/// says to stop. A line longer than `max_line` comes as None. Returns where
/// the next line starts: half a line is one that is still being written.
pub(super) fn lines(
    reader: &mut impl BufRead,
    start: u64,
    max_line: usize,
    mut each: impl FnMut(u64, Option<&[u8]>) -> bool,
) -> io::Result<u64> {
    let mut next = start;
    let mut line = Vec::new();
    loop {
        let mut size = 0;
        line.clear();
        loop {
            let bytes = reader.fill_buf()?;
            if bytes.is_empty() {
                return Ok(next);
            }
            let newline = bytes.iter().position(|b| *b == b'\n');
            let n = newline.map_or(bytes.len(), |i| i + 1);
            size += n;
            if size <= max_line {
                line.extend_from_slice(&bytes[..n]);
            }
            reader.consume(n);
            if newline.is_some() {
                break;
            }
        }
        let offset = next;
        next += size as u64;
        if !each(offset, (size <= max_line).then_some(&line[..])) {
            return Ok(next);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn partial_utf8_commits_once_and_large_lines_are_bounded() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(b"{\"x\":\"\xc3").unwrap();
        let page = latest(&mut file.reopen().unwrap(), None, 8, 64).unwrap();
        assert_eq!(page.next, 0);
        assert!(page.records.is_empty());
        file.write_all(b"\xa9\"}\n").unwrap();
        let page = after(&mut file.reopen().unwrap(), page.next, 8, 64).unwrap();
        assert_eq!(page.records.len(), 1);
        assert_eq!(page.records[0].value.as_ref().unwrap()["x"], "é");
        assert!(
            after(&mut file.reopen().unwrap(), page.next, 8, 64)
                .unwrap()
                .records
                .is_empty()
        );
        file.write_all(&[b'x'; 100]).unwrap();
        file.write_all(b"\n{\"x\":1}\n").unwrap();
        let replay = after(&mut file.reopen().unwrap(), page.next, 8, 64).unwrap();
        assert_eq!(replay.records.len(), 2);
        assert!(replay.records[0].value.is_none());
        assert_eq!(replay.records[1].value.as_ref().unwrap()["x"], 1);
    }

    #[test]
    fn older_pages_do_not_repeat_records() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(b"0\n1\n2\n3\npartial").unwrap();
        let newest = latest(&mut file.reopen().unwrap(), None, 2, 64).unwrap();
        let older = latest(&mut file.reopen().unwrap(), newest.before, 2, 64).unwrap();
        assert_eq!(newest.records[0].value, Some(serde_json::json!(2)));
        assert_eq!(newest.next, 8);
        assert_eq!(older.records[1].value, Some(serde_json::json!(1)));
        assert_eq!(older.before, None);
    }
}
