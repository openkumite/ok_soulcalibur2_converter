//! The game's lettering. The US game's tables (`pack::TABLES`) hold one sheet of letters, the button pictures, and for each
//! face its letters in sheet order and their widths.
use crate::pack::TABLES;
use crate::texture::{self, Texture};
use anyhow::{Context, Result, ensure};

const SHEET: usize = 0x39c340 - TABLES.start;
/// Sixteen colours each, the sheet's first.
const COLOURINGS: usize = 0x39cc80 - TABLES.start;
const BUTTONS: usize = 0x3cd0b0 - TABLES.start;
pub const SHEET_SIZE: [u32; 2] = [512, 768];

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Glyph {
    /// The left top of its cell in the sheet. None: the face has no such letter.
    pub at: Option<[u16; 2]>,
    /// The empty columns at its left, and the pen's step.
    pub left: u8,
    pub width: u8,
}
pub struct Face {
    /// A cell without its border.
    pub cell: [u16; 2],
    /// By the letter's byte in the game's own text.
    pub glyphs: Vec<Glyph>,
}
struct Layout {
    letters: usize,
    widths: usize,
    top: u16,
    cell: [u16; 2],
    columns: u16,
    /// Small letters show the capitals.
    capitals: bool,
}
const FACES: [Layout; 3] = [
    Layout {
        letters: 0x483fe8,
        widths: 0x306518,
        top: 438,
        cell: [14, 18],
        columns: 31,
        capitals: false,
    },
    Layout {
        letters: 0x483f30,
        widths: 0x306718,
        top: 230,
        cell: [20, 24],
        columns: 23,
        capitals: false,
    },
    Layout {
        letters: 0x483ef8,
        widths: 0x306918,
        top: 0,
        cell: [48, 44],
        columns: 10,
        capitals: true,
    },
];
pub struct Fonts {
    /// RGBA, `SHEET_SIZE`.
    pub sheet: Vec<u8>,
    pub buttons: (u32, u32, Vec<u8>),
    /// Small, middle and the title face.
    pub faces: [Face; 3],
}

fn face(tables: &[u8], l: &Layout) -> Result<Face> {
    let letters = tables
        .get(l.letters - TABLES.start..)
        .context("no letters")?
        .split(|&b| b == 0)
        .next()
        .unwrap_or_default();
    let widths = crate::take(tables, l.widths - TABLES.start, 512)?;
    let mut glyphs: Vec<_> = widths
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[left, width]| Glyph {
            at: None,
            left,
            width,
        })
        .collect();
    for (i, &c) in (0u16..).zip(letters) {
        let step = l.cell.map(|n| n + 2);
        let at = [
            2 + i % l.columns * step[0],
            l.top + 2 + i / l.columns * step[1],
        ];
        ensure!(
            at[1] + l.cell[1] <= SHEET_SIZE[1] as u16,
            "letters past the sheet"
        );
        glyphs[c as usize].at = Some(at);
        if l.capitals && c.is_ascii_uppercase() {
            let glyph = glyphs[c as usize];
            glyphs[c.to_ascii_lowercase() as usize] = glyph;
        }
    }
    Ok(Face {
        cell: l.cell,
        glyphs,
    })
}

/// The sheet in one of the sixteen colourings, 0 to 15: 0 is white, 14 gold.
pub fn sheet(tables: &[u8], colouring: usize) -> Result<Vec<u8>> {
    let bank = bank(tables, SHEET)?;
    let letters = bank.first().context("no letter sheet")?;
    ensure!(colouring < 16, "no such colouring");
    let colours = crate::take(tables, COLOURINGS + 64 * colouring, 64)?;
    Ok(Texture::four_bit(letters, colours, SHEET_SIZE)?.decode())
}
fn bank(tables: &[u8], at: usize) -> Result<Vec<Texture<'_>>> {
    texture::textures(tables.get(at..).context("truncated tables")?)
}

pub fn read(tables: &[u8]) -> Result<Fonts> {
    let sheet = sheet(tables, 0)?;
    let buttons = bank(tables, BUTTONS)?;
    let buttons = buttons.first().context("no button pictures")?;
    let [small, middle, title] = &FACES;
    Ok(Fonts {
        sheet,
        buttons: (buttons.w, buttons.h, buttons.decode()),
        faces: [
            face(tables, small)?,
            face(tables, middle)?,
            face(tables, title)?,
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_take_the_cells_of_the_sheet_in_order() {
        let mut tables = vec![0; 0x483fe8 - TABLES.start + 64];
        let layout = Layout {
            letters: 0x483fe8,
            widths: 0x306518,
            top: 438,
            cell: [14, 18],
            columns: 3,
            capitals: true,
        };
        tables[layout.letters - TABLES.start..][..5].copy_from_slice(b"ABCD\0");
        tables[layout.widths - TABLES.start + 2 * b'D' as usize..][..2].copy_from_slice(&[2, 11]);
        let face = face(&tables, &layout).unwrap();
        assert_eq!(face.glyphs[b'C' as usize].at, Some([34, 440]));
        let d = Glyph {
            at: Some([2, 460]),
            left: 2,
            width: 11,
        };
        assert_eq!(face.glyphs[b'D' as usize], d);
        assert_eq!(face.glyphs[b'd' as usize], d);
        assert_eq!(face.glyphs[b'E' as usize].at, None);
        assert!(read(&tables).is_err());
        assert!(super::face(&tables[..100], &layout).is_err());
    }
}
