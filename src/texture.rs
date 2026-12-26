//! Soulcalibur II PS2 texture banks. DMA references are relative to each bank,
//! including the banks embedded in model sections. A transfer may span several
//! REF tags. The GS reinterprets 32-bit uploads as indexed texels on draw.
#[path = "gs.rs"]
mod gs;
use crate::{half, take, word};
use anyhow::{Context, Result, ensure};

pub struct Texture<'a> {
    pub index: usize,
    binding: [usize; 2],
    pub w: u32,
    pub h: u32,
    pub bits: u8,
    pub tbp: usize,
    pub cbp: usize,
    upload_size: [u32; 2],
    pages: u32,
    pixels: &'a [u8],
    palette: &'a [u8],
}
impl Texture<'_> {
    pub fn decode(&self) -> Vec<u8> {
        gs::decode(self)
    }
}
impl<'a> Texture<'a> {
    /// A sheet of indices with its sixteen colours.
    pub(crate) fn four_bit(sheet: &Self, colours: &'a [u8], size: [u32; 2]) -> Result<Self> {
        ensure!(
            sheet.bits == 32 && sheet.upload_size.map(|n| n * 2) == [size[0], size[1] / 2],
            "unexpected sheet"
        );
        Ok(Self {
            index: sheet.index,
            binding: sheet.binding,
            w: size[0],
            h: size[1],
            bits: 4,
            tbp: sheet.tbp,
            cbp: sheet.cbp,
            upload_size: sheet.upload_size,
            pages: sheet.pages,
            pixels: sheet.pixels,
            palette: colours,
        })
    }
}
struct Upload<'a> {
    addr: usize,
    w: usize,
    h: usize,
    bw: usize,
    fmt: usize,
    data: &'a [u8],
    next: usize,
}
/// The format of the smallest pictures, uploaded as they are: two texels a byte.
const PSMT4: usize = 0x14;
fn upload(bytes: &[u8], at: usize) -> Result<Upload<'_>> {
    ensure!(
        word(bytes, at)? == 0x10000006
            && word(bytes, at + 40)? == 0x50
            && word(bytes, at + 72)? == 0x52,
        "missing texture upload"
    );
    let dst = word(bytes, at + 36)?;
    let (w, h) = (word(bytes, at + 64)?, word(bytes, at + 68)?);
    ensure!(
        (1..=1024).contains(&w) && (1..=1024).contains(&h),
        "invalid dimensions"
    );
    let mut pos = at + 0x70;
    let offset = word(bytes, pos + 4)?;
    let mut len = 0;
    loop {
        let t = word(bytes, pos)?;
        ensure!(
            t >> 28 == 3
                && word(bytes, pos + 4)? == offset.checked_add(len).context("bad image offset")?,
            "invalid DMA chain"
        );
        len += (t & 0xffff) * 16;
        pos += 16;
        if word(bytes, pos)? != 0x10000001 {
            break;
        }
        pos += 32;
    }
    let data = take(bytes, offset, len)?;
    let fmt = (dst >> 24) & 63;
    let bits = if fmt == PSMT4 { 4 } else { 32 };
    ensure!(len * 8 >= w * h * bits, "short transfer");
    Ok(Upload {
        addr: dst & 0x3fff,
        w,
        h,
        bw: (dst >> 16) & 63,
        fmt,
        data,
        next: pos,
    })
}
// In one GS page the PSMT4 block table is the transpose of PSMCT32.
// A 32x32 word transfer fills blocks 0..15, sampled as 128x64 texels.
// Larger images span a grid of whole pages in ordinary row-major order.
fn dimensions_4bit(w: usize, h: usize) -> (usize, usize) {
    if w <= 64 && h <= 32 {
        (h * 4, w * 2)
    } else {
        (w * 2, h * 4)
    }
}
fn parse(b: &[u8], i: usize, a: usize, binding: [usize; 2]) -> Result<Texture<'_>> {
    let pix = upload(b, a)?;
    ensure!(matches!(pix.fmt, 0 | PSMT4), "non-colour upload");
    let mut next = pix.next;
    let mut pal = None;
    while word(b, next)? == 0x10000006 {
        let u = upload(b, next)?;
        next = u.next;
        // MIP levels are uploaded between the base level and the CLUT.
        pal = Some(u);
    }
    let cbp = pal.as_ref().map_or(0, |p| p.addr);
    let (bits, w, h, palette) = match pal {
        Some(t) if t.w == 8 && t.h == 2 && pix.fmt == PSMT4 => (4, pix.w, pix.h, t.data),
        Some(t) if t.w == 8 && t.h == 2 => {
            let (w, h) = dimensions_4bit(pix.w, pix.h);
            (4, w, h, t.data)
        }
        Some(t) if t.w == 16 && t.h == 16 => (8, pix.w * 2, pix.h * 2, t.data),
        None => (32, pix.w, pix.h, &b[0..0]),
        _ => anyhow::bail!("multi-level upload"),
    };
    ensure!(w <= 1024 && h <= 1024 && pix.bw > 0, "oversized texture");
    Ok(Texture {
        index: i,
        binding,
        tbp: pix.addr,
        cbp,
        w: w as u32,
        h: h as u32,
        bits,
        upload_size: [pix.w as u32, pix.h as u32],
        pages: pix.bw as u32,
        pixels: pix.data,
        palette,
    })
}
pub fn bank(data: &[u8]) -> Option<&[u8]> {
    let p = if data.starts_with(&[8, 12]) {
        word(data, 20).ok()?
    } else {
        0
    };
    let b = data.get(p..)?;
    (matches!(b.get(0..4), Some([2, 4, 4 | 6, 0]))).then_some(b)
}
pub fn textures(data: &[u8]) -> Result<Vec<Texture<'_>>> {
    let Some(b) = bank(data) else {
        return Ok(vec![]);
    };
    let table = word(b, 8)?;
    let mut images = Vec::new();
    let mut ordinal = 0;
    for group in 0..b[4] as usize {
        let r = table.checked_add(group * 12).context("invalid page")?;
        take(b, r, 12)?;
        let start = word(b, r)?;
        let count = half(b, r + 8)?;
        ensure!(
            count <= 1024 && ordinal + count <= 4096,
            "too many textures"
        );
        // A page in two parts has the end of the first (a RET tag) among its images, which the count leaves out.
        let split = word(b, r + 4)? != 0;
        let listed = count + usize::from(split);
        take(b, start, listed * 16)?;
        let mut local = 0;
        for j in 0..listed {
            let entry = start + 16 * j;
            if split && word(b, entry)? >> 28 == 6 {
                continue;
            }
            // The numbers others know the images by count that end and not the last image, which has one behind all others.
            let index = if j < count { ordinal + j } else { 4096 + group };
            let ptr = word(b, entry + 4)?;
            if ptr < b.len()
                && let Ok(t) = parse(b, index, ptr, [group, local])
            {
                images.push(t)
            }
            local += 1;
        }
        ordinal += count;
    }
    Ok(images)
}

/// A later upload page can reuse both GS addresses. Among matching
/// texture and palette pairs, prefer the page and local image number
/// encoded in the draw packet. Keep the first match for external bindings.
pub(crate) fn resolve(
    images: &[Texture<'_>],
    tbp: usize,
    cbp: usize,
    binding: [usize; 2],
) -> Option<usize> {
    let mut first = None;
    for t in images {
        if t.tbp == tbp && (t.cbp == cbp || t.bits == 32) {
            if t.binding == binding {
                return Some(t.index);
            }
            first.get_or_insert(t.index);
        }
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_gs_addresses_do_not_alias_costume_and_eyelashes() {
        let entry = |index, page| Texture {
            index,
            binding: [page, 0],
            tbp: 0x2c40,
            cbp: 0x2c48,
            bits: 8,
            w: 64,
            h: 32,
            upload_size: [32, 16],
            pages: 1,
            pixels: &[],
            palette: &[],
        };
        let images = [entry(0, 0), entry(32, 1)];
        assert_eq!(resolve(&images, 0x2c40, 0x2c48, [1, 0]), Some(32));
        assert_eq!(resolve(&images, 0x2c40, 0x2c48, [0, 0]), Some(0));
        assert_eq!(resolve(&images, 0x2c40, 0x2c48, [4, 3]), Some(0));
        assert_eq!(resolve(&images, 0x2c40, 0x2cac, [1, 0]), None);
    }

    #[test]
    fn a_small_picture_is_read_as_it_is() {
        let mut palette = [0; 64];
        palette[4..8].copy_from_slice(&[12, 34, 56, 128]);
        let mut pixels = [0; 32];
        // The third texel of the second row.
        pixels[5] = 0x01;
        let t = Texture {
            index: 0,
            binding: [0, 0],
            w: 8,
            h: 8,
            bits: 4,
            tbp: 0,
            cbp: 0,
            upload_size: [8, 8],
            pages: 1,
            pixels: &pixels,
            palette: &palette,
        };
        let rgba = t.decode();
        assert_eq!(rgba[40..44], [12, 34, 56, 255]);
        assert_eq!(rgba.iter().filter(|&&v| v > 0).count(), 4);
    }

    #[test]
    fn rectangular_4bit_uploads_cover_the_whole_image() {
        for (x, y, w, h) in [
            (32, 32, 128, 64),
            (64, 16, 64, 128),
            (16, 16, 64, 32),
            (8, 16, 64, 16),
            (32, 8, 32, 64),
            (64, 32, 128, 128),
            (128, 32, 256, 128),
            (64, 64, 128, 256),
        ] {
            assert_eq!(dimensions_4bit(x, y), (w, h));
            // Palette entry zero is transparent. Any read outside the DMA
            // rectangle would show as an unpainted strip in the result.
            let pixels = vec![0x11; x * y * 4];
            let mut palette = [0; 64];
            palette[4..8].copy_from_slice(&[12, 34, 56, 128]);
            let t = Texture {
                index: 0,
                binding: [0, 0],
                w: w as u32,
                h: h as u32,
                bits: 4,
                tbp: 0,
                cbp: 0,
                upload_size: [x as u32, y as u32],
                pages: (x as u32).div_ceil(64),
                pixels: &pixels,
                palette: &palette,
            };
            let rgba = t.decode();
            assert_eq!(rgba.len(), w * h * 4);
            assert!(
                rgba.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| *p == [12, 34, 56, 255]),
                "{w}x{h}"
            );
        }
    }
}
