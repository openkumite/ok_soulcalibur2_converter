//! Portable disc and resource readers. The caller supplies all game data.
pub mod archive;
pub mod font;
pub mod model;
pub mod pack;
pub mod profile;
pub mod texture;
use anyhow::{Context, Result, ensure};
use ok_converter_common::disc::Iso;
use std::ops::Range;

pub const SERIAL: &str = "SLUS-20643";

pub(crate) fn take(b: &[u8], p: usize, n: usize) -> Result<&[u8]> {
    b.get(p..p.checked_add(n).context("range overflow")?)
        .context("truncated record")
}
pub(crate) fn word(b: &[u8], p: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(take(b, p, 4)?.try_into()?) as usize)
}
pub(crate) fn half(b: &[u8], p: usize) -> Result<usize> {
    Ok(u16::from_le_bytes(take(b, p, 2)?.try_into()?) as usize)
}
#[derive(Debug, Clone)]
pub struct Region {
    pub file: &'static str,
    pub lba: u32,
    pub len: usize,
}
impl Region {
    pub fn find(iso: &Iso, file: &'static str) -> Result<Self> {
        let (lba, n) = iso.find(file).with_context(|| format!("missing {file}"))?;
        ensure!(n != 0 && n <= 1024 * 1024 * 1024, "invalid {file} length");
        Ok(Self {
            file,
            lba,
            len: n as usize,
        })
    }
    /// Sector-aligned reads keep the working set bounded to one record at a time.
    pub fn read(&self, iso: &mut Iso, range: Range<usize>) -> Result<Vec<u8>> {
        ensure!(
            range.start <= range.end && range.end <= self.len,
            "range outside {}",
            self.file
        );
        if range.is_empty() {
            return Ok(vec![]);
        }
        let first = range.start / 2048;
        let prefix = range.start % 2048;
        let length = range.len();
        ensure!(length <= 192 * 1024 * 1024, "record is too large");
        let lba = self
            .lba
            .checked_add(first as u32)
            .context("invalid sector")?;
        ensure!(
            lba.checked_add(((length + prefix) / 2048) as u32).is_some(),
            "invalid last sector"
        );
        let mut data = iso.read_file(lba, (length + prefix) as u32)?;
        ensure!(data.len() == length + prefix, "short read of {}", self.file);
        if prefix > 0 {
            data.copy_within(prefix.., 0);
            data.truncate(length);
        }
        Ok(data)
    }
}

pub fn check(iso: &mut Iso) -> Result<()> {
    let cfg = Region::find(iso, "SYSTEM.CNF")?;
    ensure!(cfg.len <= 4096, "invalid SYSTEM.CNF");
    let boot = cfg.read(iso, 0..cfg.len)?;
    ensure!(
        std::str::from_utf8(&boot)?.lines().any(|line| line
            .split_once('=')
            .is_some_and(|(key, path)| key.trim().eq_ignore_ascii_case("BOOT2")
                && path.trim().eq_ignore_ascii_case(r"cdrom0:\SLUS_206.43;1"))),
        "expected the US PS2 disc ({SERIAL})"
    );
    let exe = Region::find(iso, "SLUS_206.43")?;
    ensure!(
        exe.len == 3897416 && &exe.read(iso, 0..4)? == b"\x7fELF",
        "unsupported executable revision"
    );
    Ok(())
}

#[derive(Debug, Clone)]
pub struct Fighter {
    pub id: u8,
    pub name: String,
}
pub fn roster(iso: &mut Iso) -> Result<Vec<Fighter>> {
    let table = Region::find(iso, "SLUS_206.43")?.read(iso, 0x3536b8..0x3536b8 + 24 * 34)?;
    let mut mask = 0u64;
    let mut fighters = table
        .as_chunks::<34>()
        .0
        .iter()
        .map(|row| {
            let id = row[0];
            ensure!(
                (1..=32).contains(&id) && mask & (1 << id) == 0,
                "invalid fighter id"
            );
            mask |= 1 << id;
            let name =
                std::str::from_utf8(row[1..].split(|b| *b == 0).next().context("fighter name")?)?;
            ensure!(
                !name.is_empty() && name.bytes().all(|b| b.is_ascii_uppercase() || b == b' '),
                "invalid name"
            );
            Ok(Fighter {
                id,
                name: name.to_string(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    fighters.sort_by_key(|f| FIGHTER_IDS.iter().position(|v| *v == f.id));
    ensure!(
        fighters.iter().map(|f| f.id).eq(FIGHTER_IDS),
        "unexpected fighter table"
    );
    Ok(fighters)
}
/// The PS2 weapon table uses menu order. ROOT.OLK uses character order.
pub const FIGHTER_IDS: [u8; 24] = [
    1, 2, 3, 4, 5, 6, 11, 12, 13, 15, 17, 18, 20, 21, 22, 23, 25, 26, 24, 19, 30, 31, 32, 28,
];
/// The 39 records of a fighter begin here. Inferno's come before Charade's.
pub const fn fighter_slot(index: usize) -> usize {
    46 + 39 * place(index)
}
/// A fighter's place among the bodies, and the fighter at a place.
const fn place(index: usize) -> usize {
    match index {
        18 => 19,
        19 => 18,
        _ => index,
    }
}
pub fn owner(slot: usize) -> Option<(usize, usize)> {
    let n = slot.checked_sub(46)?;
    (n / 39 < FIGHTER_IDS.len()).then_some((place(n / 39), n % 39))
}
pub const fn portrait_slot(index: usize) -> Option<usize> {
    match index {
        0..=15 => Some(403 + index),
        16 => Some(420),
        17 => Some(421),
        18 => Some(419),
        23 => Some(423),
        _ => None,
    }
}
pub mod audio;
pub mod motion;
