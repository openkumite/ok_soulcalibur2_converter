//! Character profile text from the US disc, OLK 2/503, section zero.
//! This is display metadata. Never use a localized height to scale a rig.
use crate::{portrait_slot, word};
use anyhow::{Context, Result, ensure};

/// The profile records follow the portrait order, including two other consoles'
/// guest slots. The last fifteen records describe arenas.
pub fn height(section: &[u8], fighter: usize) -> Result<Option<&str>> {
    let Some(row) = portrait_slot(fighter).and_then(|slot| slot.checked_sub(403)) else {
        return Ok(None);
    };
    const COUNT: usize = 37;
    ensure!(
        word(section, 0)? == 1 && word(section, 4)? == COUNT,
        "unexpected profile table"
    );
    let text = section
        .get(8 + COUNT * 4..)
        .context("truncated profile offsets")?;
    let start = word(section, 8 + row * 4)?;
    let end = word(section, 8 + (row + 1) * 4)?;
    let bytes = text.get(start..end).context("invalid profile span")?;
    let end = bytes
        .iter()
        .position(|&b| b == 0)
        .context("unterminated profile")?;
    // Other parts of the biography can contain non-UTF-8 bytes.
    for line in bytes[..end].split(|&b| b == b'\n') {
        if let Some(value) = line.strip_prefix(b"Height: ") {
            let value = std::str::from_utf8(value)?.trim();
            ensure!(
                !value.is_empty()
                    && value.len() <= 32
                    && value.bytes().all(|b| b.is_ascii_graphic() || b == b' '),
                "invalid profile height"
            );
            return Ok(Some(value));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        let mut header = Vec::from(1u32.to_le_bytes());
        header.extend(37u32.to_le_bytes());
        let mut text = Vec::<u8>::new();
        for i in 0..37 {
            header.extend((text.len() as u32).to_le_bytes());
            text.extend(format!("Test\nHeight: value {i}\r\n\0").as_bytes());
        }
        header.extend(text);
        header
    }

    #[test]
    fn maps_profiles_including_the_ps2_guest() -> Result<()> {
        let data = fixture();
        for (slot, row) in [(0, 0), (15, 15), (16, 17), (17, 18), (18, 16), (23, 20)] {
            assert_eq!(height(&data, slot)?, Some(format!("value {row}").as_str()));
        }
        for slot in [19, 20, 21, 22, 24, usize::MAX] {
            assert_eq!(height(&data, slot)?, None);
        }
        Ok(())
    }

    #[test]
    fn bounds_profiles_to_their_own_record() {
        let mut data = fixture();
        assert!(height(&data[..24], 0).is_err());
        let end = word(&data, 12).unwrap();
        data[8 + 37 * 4 + end - 1] = 1;
        assert!(height(&data, 0).is_err());
        data[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(height(&data, 0).is_err());
    }
}
