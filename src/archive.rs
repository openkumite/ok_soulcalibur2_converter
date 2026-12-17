//! Range-checked OLK, section table and AFS readers.
use crate::{Region, take, word};
use anyhow::{Context, Result, ensure};
use ok_converter_common::disc::Iso;
use std::ops::Range;
#[derive(Debug, Clone)]
pub struct Entry {
    pub group: usize,
    pub slot: usize,
    pub bytes: Range<usize>,
}

fn olk_index(data: &[u8], length: usize) -> Result<Vec<Range<usize>>> {
    let n = word(data, 0)?;
    ensure!(n <= 8192 && take(data, 4, 4)? == b"olnk", "bad OLK header");
    let base = word(data, 16)?;
    ensure!(
        base >= 32 + n * 16 && base <= length && data.len() >= base && base.is_multiple_of(2048),
        "bad OLK table"
    );
    let mut last = base;
    (0..n)
        .map(|i| {
            let row = 32 + 16 * i;
            let start = base
                .checked_add(word(data, row)?)
                .context("offset overflow")?;
            let len = word(data, row + 4)?;
            let end = start.checked_add(len).context("size overflow")?;
            ensure!(
                end <= length && (len == 0 || start >= last),
                "overlap or overrun in OLK slot {i}"
            );
            if len > 0 {
                last = end;
            }
            Ok(start..end)
        })
        .collect()
}
fn directory(iso: &mut Iso, root: &Region, part: Range<usize>) -> Result<Vec<Range<usize>>> {
    let len = part.len();
    ensure!(len >= 2048, "short OLK directory");
    let prefix = root.read(iso, part.start..part.start + 2048)?;
    let size = word(&prefix, 16)?;
    ensure!(
        (2048..=0x21000).contains(&size) && size <= len,
        "bad OLK directory size"
    );
    let buf = if size == 2048 {
        prefix
    } else {
        root.read(iso, part.start..part.start + size)?
    };
    let mut entries = olk_index(&buf, len)?;
    for e in &mut entries {
        e.start += part.start;
        e.end += part.start;
    }
    Ok(entries)
}
pub fn olk(iso: &mut Iso, root: &Region) -> Result<Vec<Entry>> {
    let dirs = directory(iso, root, 0..root.len)?;
    ensure!(dirs.len() == 5, "unsupported ROOT.OLK layout");
    let mut out = Vec::new();
    for (group, part) in dirs.into_iter().enumerate() {
        for (slot, bytes) in directory(iso, root, part)?.into_iter().enumerate() {
            if !bytes.is_empty() {
                out.push(Entry { group, slot, bytes });
            }
        }
    }
    Ok(out)
}
/// Empty slots keep their indices. A plain resource is returned as one section.
pub fn sections(data: &[u8]) -> Vec<&[u8]> {
    let one = || vec![data];
    let Ok(n @ 1..=256) = word(data, 0) else {
        return one();
    };
    if data.len() < 8 + 4 * n {
        return one();
    }
    let offsets: Vec<_> = data[4..8 + n * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .collect();
    if offsets[0] < 8 + 4 * n
        || offsets[0] > 2048
        || !offsets[0].is_multiple_of(16)
        || offsets[n] != data.len()
    {
        return one();
    }
    offsets
        .windows(2)
        .map(|w| data.get(w[0]..w[1]))
        .collect::<Option<_>>()
        .unwrap_or_else(one)
}
#[derive(Debug)]
pub struct Stream {
    pub bytes: Range<usize>,
    /// The original AFS label is metadata only and is never used as a path.
    pub label: String,
}
pub fn afs(iso: &mut Iso, root: &Region) -> Result<Vec<Stream>> {
    let header = root.read(iso, 0..2048)?;
    let n = word(&header, 4)?;
    ensure!(
        &header[..4] == b"AFS\0" && (1..=254).contains(&n),
        "bad AFS header"
    );
    let mut names = word(&header, 8 + 8 * n)?;
    let first = word(&header, 8)?;
    if names == 0 {
        ensure!(
            first >= 16 + 8 * n && first <= root.len,
            "bad AFS payload offset"
        );
        names = word(&root.read(iso, first - 8..first)?, 0)?;
    }
    ensure!(
        names <= root.len && root.len - names >= 48 * n,
        "bad AFS name table"
    );
    let labels = root.read(iso, names..names + 48 * n)?;
    let mut last = 8 + 8 * n;
    (0..n)
        .map(|i| {
            let start = word(&header, 8 + i * 8)?;
            let end = start
                .checked_add(word(&header, 12 + i * 8)?)
                .context("AFS size overflow")?;
            ensure!(
                start >= last && end > start && end <= names,
                "invalid AFS entry {i}"
            );
            last = end;
            let raw = &labels[i * 48..i * 48 + 32];
            let label = String::from_utf8_lossy(raw.split(|b| *b == 0).next().unwrap_or_default())
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or_default()
                .to_owned();
            Ok(Stream {
                bytes: start..end,
                label,
            })
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_bad_offsets_and_truncated_headers() {
        let mut b = vec![0; 2048];
        b[0] = 1;
        b[4..8].copy_from_slice(b"olnk");
        b[17] = 8;
        b[36] = 4;
        assert!(olk_index(&b, 2052).is_ok());
        assert!(olk_index(&b, 2051).is_err());
        assert!(olk_index(&b[..16], 2052).is_err());
        b[32..36].fill(255);
        assert!(olk_index(&b, 2052).is_err());
    }
    #[test]
    fn keeps_section_numbers() {
        let mut b = vec![0; 80];
        b[0] = 3;
        b[4] = 32;
        b[8] = 48;
        b[12] = 48;
        b[16] = 80;
        assert_eq!(
            sections(&b).iter().map(|v| v.len()).collect::<Vec<_>>(),
            vec![16, 0, 32]
        );
        b[12] = 47;
        assert_eq!(sections(&b), vec![b.as_slice()]);
    }
}
