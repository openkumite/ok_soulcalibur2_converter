//! ADX version 3 music, version 4 Sofdec soundtracks and the PHDp sample tables in MMP banks.
use crate::{half, take, word};
use anyhow::{Context, Result, ensure};

pub struct Pcm {
    pub channels: u16,
    pub rate: u32,
    pub samples: Vec<i16>,
}
#[derive(Clone, Copy)]
pub struct Sample<'a> {
    pub set: usize,
    pub index: usize,
    pub rate: u32,
    pub bytes: &'a [u8],
}
pub fn samples(b: &[u8]) -> Result<Vec<Sample<'_>>> {
    ensure!(b.starts_with(b"mmp\0"), "expected an MMP sound bank");
    let n = word(b, 20)?;
    ensure!(n <= 256, "excessive bank count");
    let mut result = Vec::new();
    for set in 0..n {
        let t = 24 + 16 * set;
        let header = take(b, word(b, t)?, word(b, t + 4)?)?;
        let data = take(b, word(b, t + 8)?, word(b, t + 12)?)?;
        if data.is_empty() || header.is_empty() {
            continue;
        }
        ensure!(header.starts_with(b"PHDp"), "invalid PHDp header");
        let count = half(header, 8)?;
        ensure!(result.len() + count <= 65536, "excessive sample count");
        for index in 0..count {
            let r = take(header, 16 + index * 80, 80)?;
            let pitch = half(r, 24)? as u32;
            let bytes = take(data, word(r, 60)?, word(r, 56)?)?;
            ensure!(
                pitch > 0 && pitch <= 16383 && bytes.len() % 16 == 0,
                "invalid sample"
            );
            // The hardware pitch register contains a truncated fixed-point ratio.
            let rate = [
                8000, 10000, 11025, 12000, 16000, 18000, 20000, 22050, 24000, 28000, 32000, 44100,
                48000,
            ]
            .into_iter()
            .find(|r| r * 4096 / 48000 == pitch)
            .unwrap_or((pitch * 48000 + 2048) / 4096);
            result.push(Sample {
                set,
                index,
                rate,
                bytes,
            });
        }
    }
    Ok(result)
}
#[derive(Clone, Copy, Default)]
struct History(i32, i32);
impl History {
    fn push(&mut self, value: i32) -> i16 {
        self.1 = self.0;
        self.0 = value.clamp(-32768, 32767);
        self.0 as i16
    }
}
impl Sample<'_> {
    pub fn decode(&self) -> Result<Pcm> {
        const FILTERS: [(i32, i32); 5] = [(0, 0), (60, 0), (115, -52), (98, -55), (122, -60)];
        ensure!(
            self.bytes.len() <= 16_777_216 && self.bytes.len().is_multiple_of(16),
            "invalid sample length"
        );
        let mut samples = Vec::with_capacity(self.bytes.len() / 16 * 28);
        let mut h = History::default();
        for frame in self.bytes.as_chunks::<16>().0 {
            let (a, b) = *FILTERS
                .get((frame[0] >> 4) as usize)
                .context("invalid SPU filter")?;
            let shift = frame[0] & 15;
            for &v in &frame[2..] {
                for x in [v & 15, v >> 4] {
                    let diff = (((x as i16) << 12) >> shift) as i32;
                    samples.push(h.push(diff + ((a * h.0 + b * h.1 + 32) >> 6)));
                }
            }
            if frame[1] & 1 != 0 {
                break;
            }
        }
        Ok(Pcm {
            rate: self.rate,
            channels: 1,
            samples,
        })
    }
}

pub fn adx(data: &[u8]) -> Result<Pcm> {
    let head = take(data, 0, 20)?;
    ensure!(
        head[..2] == [128, 0] && head[4..8] == [3, 18, 4, 2] && matches!(head[18..20], [3 | 4, 0]),
        "expected unencrypted stereo ADX v3 or v4"
    );
    let start = u16::from_be_bytes(head[2..4].try_into()?) as usize + 4;
    ensure!(
        start >= if head[18] == 4 { 38 } else { 26 } && take(data, start - 6, 6)? == b"(c)CRI",
        "bad ADX offset"
    );
    let rate = u32::from_be_bytes(head[8..12].try_into()?);
    let frames = u32::from_be_bytes(head[12..16].try_into()?) as usize;
    let hz = u16::from_be_bytes(head[16..18].try_into()?);
    ensure!(
        (8000..=96000).contains(&rate) && frames <= 32_000_000 && u32::from(hz) < rate / 2,
        "bad ADX metadata"
    );
    let blocks = take(data, start, frames.div_ceil(32) * 36)?;
    let a =
        std::f64::consts::SQRT_2 - (std::f64::consts::TAU * f64::from(hz) / f64::from(rate)).cos();
    let b = std::f64::consts::SQRT_2 - 1.;
    let c = (a - ((a + b) * (a - b)).max(0.).sqrt()) / b;
    let k1 = (8192. * c).round() as i32;
    let k2 = (-4096. * c * c).round() as i32;
    let mut samples = vec![0; frames * 2];
    let mut history = [History::default(); 2];
    for (i, pair) in blocks.as_chunks::<36>().0.iter().enumerate() {
        for (ch, frame) in pair.as_chunks::<18>().0.iter().enumerate() {
            let scale = i32::from(u16::from_be_bytes([frame[0], frame[1]]));
            ensure!(scale < 32768, "early ADX end");
            let h = &mut history[ch];
            for j in 0..32 {
                let index = i * 32 + j;
                if index >= frames {
                    break;
                }
                let byte = frame[2 + j / 2];
                let x = if j % 2 == 0 { byte } else { byte << 4 };
                let residual = i32::from((x as i8) >> 4) * scale;
                samples[2 * index + ch] = h.push(residual + ((k1 * h.0 + k2 * h.1) >> 12));
            }
        }
    }
    Ok(Pcm {
        rate,
        channels: 2,
        samples,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_nibbles_and_end_flag() {
        let mut frames = [0; 32];
        frames[..3].copy_from_slice(&[12, 1, 0xf8]);
        let sample = Sample {
            bytes: &frames,
            set: 0,
            index: 0,
            rate: 24000,
        };
        let sound = sample.decode().unwrap();
        assert_eq!(sound.samples.len(), 28);
        assert_eq!(&sound.samples[..2], &[-8, -1]);
    }
    #[test]
    fn sofdec_soundtrack_uses_declared_data_offset_and_sample_count() {
        let mut adx4 = [0u8; 100];
        adx4[..8].copy_from_slice(&[128, 0, 0, 60, 3, 18, 4, 2]);
        adx4[8..12].copy_from_slice(&48000u32.to_be_bytes());
        adx4[12..16].copy_from_slice(&1u32.to_be_bytes());
        adx4[16..20].copy_from_slice(&[1, 244, 4, 0]);
        adx4[58..64].copy_from_slice(b"(c)CRI");
        adx4[64..67].copy_from_slice(&[0, 2, 0x50]);
        adx4[82..85].copy_from_slice(&[0, 3, 0xd0]);
        let out = adx(&adx4).unwrap();
        assert_eq!(out.samples, [10, -9]);
        assert!(adx(&adx4[..99]).is_err());
        adx4[19] = 8;
        assert!(adx(&adx4).is_err());
        adx4[19] = 0;
        adx4[18] = 5;
        assert!(adx(&adx4).is_err());
    }
    #[test]
    fn truncated_banks() {
        for n in 0..128 {
            let v = vec![255; n];
            assert!(samples(&v).is_err() && adx(&v).is_err());
        }
    }
}
