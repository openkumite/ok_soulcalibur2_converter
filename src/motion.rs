//! Read a PS2 motion bank without allocating the whole set of decompressed poses.
//! Each block begins with one absolute frame. The next seven poses are encoded
//! as second differences using a per-block table of 18 prefix codes.
use crate::{half, take, word};
use anyhow::{Context, Result, ensure};
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

pub struct Bank<'a> {
    data: &'a [u8],
    offsets: Vec<usize>,
}
impl<'a> Bank<'a> {
    pub fn read(data: &'a [u8]) -> Result<Self> {
        let count = word(data, 0)?;
        ensure!((1..=4096).contains(&count), "invalid motion count");
        let mut offsets = (0..count)
            .map(|i| word(data, 8 + i * 4))
            .collect::<Result<Vec<_>>>()?;
        offsets.push(data.len());
        ensure!(
            offsets[0] >= 8 + 4 * count && offsets.windows(2).all(|p| p[0] < p[1]),
            "invalid motion offsets"
        );
        Ok(Self { data, offsets })
    }
    pub fn count(&self) -> usize {
        self.offsets.len() - 1
    }
    pub fn clip(&self, index: usize) -> Result<Clip<'a>> {
        ensure!(index < self.count(), "motion index");
        Clip::read(&self.data[self.offsets[index]..self.offsets[index + 1]])
    }
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}
impl Bits<'_> {
    fn read(&mut self, n: usize) -> Result<u32> {
        let mut value = 0;
        for _ in 0..n {
            let b = self
                .data
                .get(self.at / 8)
                .context("truncated motion stream")?;
            value = (value << 1) | u32::from((b >> (7 - self.at % 8)) & 1);
            self.at += 1;
        }
        Ok(value)
    }
}
struct Table {
    range: [(u32, u32, usize); 16],
    symbols: [u8; 18],
}
impl Table {
    fn read(reader: &mut Bits<'_>) -> Result<Self> {
        let mut lengths = [0; 18];
        for l in &mut lengths {
            *l = reader.read(4)? as usize;
        }
        let mut symbols = [0; 18];
        let mut range = [(0, 0, 0); 16];
        let (mut k, mut pos) = (0u32, 0);
        for n in (1..=15).rev() {
            let start = k;
            let offset = pos;
            for (i, &l) in lengths.iter().enumerate() {
                if l == n {
                    symbols[pos] = i as u8;
                    pos += 1;
                    k += 1;
                }
            }
            range[n] = (start, k, offset);
            ensure!(k <= 1 << n, "invalid motion code lengths");
            k >>= 1;
        }
        ensure!(pos > 0, "empty motion code table");
        Ok(Self { range, symbols })
    }
    fn delta(&self, reader: &mut Bits<'_>) -> Result<i16> {
        let mut code = 0;
        for &(start, end, i) in &self.range[1..] {
            code = code * 2 + reader.read(1)?;
            if (start..end).contains(&code) {
                let s = self.symbols[i + (code - start) as usize];
                if s < 4 {
                    return Ok(s as i16 - 2);
                }
                let width = (s - 2) as usize;
                let bits = reader.read(width)? as i32;
                return Ok(if bits < (1 << (width - 1)) {
                    bits - (1 << width)
                } else {
                    bits
                } as i16);
            }
        }
        anyhow::bail!("invalid motion prefix")
    }
}

pub struct Clip<'a> {
    pub frames: usize,
    pub mask: u32,
    pub step: usize,
    /// Metres per translation unit for the root and attachment tracks.
    pub translation_scale: f32,
    /// Parent IDs for the three paired attachment channels at mask bits
    /// 25–30. IDs use motion space (0/1 are the root, body joints start
    /// at 2), and may also refer to an earlier attachment. Preserve raw
    /// sentinels because inactive tracks need not contain a joint ID.
    pub attachment_parents: [u8; 3],
    width: usize,
    blocks: Vec<&'a [u8]>,
}
impl<'a> Clip<'a> {
    pub fn read(data: &'a [u8]) -> Result<Self> {
        let frames = half(data, 0)?;
        let width = half(data, 2)?;
        let flags = half(data, 4)?;
        let mask = word(data, 8)? as u32;
        ensure!(
            (1..=8192).contains(&frames) && (2..=1024).contains(&width) && width % 2 == 0,
            "invalid motion dimensions"
        );
        let step = 1 << ((flags >> 2) & 3);
        let count = frames.div_ceil(8 * step);
        let dir = take(data, 28, count * 2)?;
        ensure!(half(dir, 0)? == dir.len(), "unrecognized keyframe count");
        let mut at = 28;
        let mut starts = Vec::with_capacity(count + 1);
        for j in 0..count {
            at += half(dir, j * 2)?;
            starts.push(at)
        }
        starts.push(data.len());
        ensure!(
            starts.windows(2).all(|p| p[0] + width <= p[1]),
            "invalid motion blocks"
        );
        Ok(Self {
            frames,
            mask,
            step,
            width,
            attachment_parents: take(data, 18, 3)?.try_into()?,
            translation_scale: if flags & 0x4000 != 0 {
                1. / 16000.
            } else {
                1. / 1000.
            },
            blocks: starts.windows(2).map(|p| &data[p[0]..p[1]]).collect(),
        })
    }
    pub fn samples(&self) -> Result<Vec<Vec<i16>>> {
        let count = self.frames.div_ceil(self.step);
        let mut out = Vec::with_capacity(count);
        for block in &self.blocks {
            let mut key = block[..self.width]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|s| i16::from_le_bytes(*s))
                .collect::<Vec<_>>();
            out.push(key.clone());
            let n = (count - out.len()).min(7);
            if n == 0 {
                continue;
            }
            let mut reader = Bits {
                data: &block[self.width..],
                at: 0,
            };
            let table = Table::read(&mut reader)?;
            let mut slope = vec![0i16; key.len()];
            for _ in 0..n {
                for (v, s) in key.iter_mut().zip(&mut slope) {
                    *s = s.wrapping_add(table.delta(&mut reader)?);
                    *v = v.wrapping_add(*s);
                }
                out.push(key.clone());
            }
        }
        Ok(out)
    }
    /// Decode a body using this clip's unit mode. Angular units are unchanged.
    pub fn pose(&self, raw: &[i16]) -> Result<Pose> {
        let mut pose = Pose::body(raw, self.mask)?;
        pose.root *= self.translation_scale / 0.001;
        Ok(pose)
    }
    pub fn poses(&self) -> Result<Vec<Pose>> {
        self.samples()?.iter().map(|s| self.pose(s)).collect()
    }
}

/// Local rotations in the first 21 model slots. Missing joints retain the
/// costume's bind rotation. Root motion is in metres.
#[derive(Clone, Debug)]
pub struct Pose {
    pub root: Vec3,
    pub yaw: f32,
    pub joints: [Option<Quat>; 21],
}
impl Pose {
    pub fn body(raw: &[i16], mask: u32) -> Result<Self> {
        ensure!(raw.len() >= 4 && mask & 3 == 3, "missing body root");
        let angle = |x: i16| x as f32 * (TAU / 65536.);
        let mut result = Self {
            root: Vec3::new(raw[0] as f32, raw[1] as f32, raw[2] as f32) * 0.001,
            yaw: angle(raw[3]),
            joints: [None; 21],
        };
        let mut cursor = 4;
        for (i, q) in result.joints.iter_mut().enumerate() {
            if mask & (4 << i) == 0 {
                continue;
            }
            let a = angle(*raw.get(cursor).context("incomplete joint")?);
            cursor += 1;
            *q = Some(if matches!(i, 6 | 10 | 14 | 18) {
                Quat::from_rotation_z(a)
            } else {
                let v = raw.get(cursor..cursor + 2).context("incomplete rotation")?;
                cursor += 2;
                let (sh, ch) = angle(v[0]).sin_cos();
                let (se, ce) = angle(v[1]).sin_cos();
                Quat::from_axis_angle(Vec3::new(ch * ce, se, -sh * ce), a)
            });
        }
        Ok(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attachment_ids_are_separate_from_compressed_pose_data() {
        let mut data = [0u8; 38];
        data[0] = 1;
        data[2] = 8;
        data[8] = 3;
        data[18..21].copy_from_slice(&[9, 14, 0xfd]);
        data[28] = 2;
        let clip = Clip::read(&data).unwrap();
        assert_eq!(clip.attachment_parents, [9, 14, 0xfd]);
        assert_eq!(clip.poses().unwrap()[0].root, Vec3::ZERO);
        assert!(Clip::read(&data[..20]).is_err());
    }

    #[test]
    fn translation_precision_preserves_rotations() {
        let mut data = [0u8; 38];
        data[0] = 1;
        data[2] = 8;
        data[8] = 3;
        data[28] = 2;
        data[36..38].copy_from_slice(&8192_i16.to_le_bytes());
        for (flag, height) in [(0, 1000_i16), (0x40, 16000_i16)] {
            data[5] = flag;
            data[32..34].copy_from_slice(&height.to_le_bytes());
            let p = Clip::read(&data).unwrap().poses().unwrap();
            assert!((p[0].root.y - 1.).abs() < 1e-6);
            assert!((p[0].yaw - std::f32::consts::FRAC_PI_4).abs() < 1e-6);
        }
    }
    #[test]
    fn integrates_signed_second_differences() {
        let mut data = [0u8; 44];
        data[0] = 3;
        data[2] = 2;
        data[28] = 2;
        data[30..32].copy_from_slice(&32767i16.to_le_bytes());
        // Two one-bit symbols. 0 adds zero velocity, 1 adds one.
        data[33] = 0x11;
        data[41] = 128;
        let clip = Clip::read(&data).unwrap();
        assert_eq!(
            clip.samples().unwrap(),
            vec![vec![32767], vec![-32768], vec![-32767]]
        );
        assert!(Clip::read(&data[..40]).unwrap().samples().is_err());
    }
    #[test]
    fn reconstructs_axis_and_keeps_unkeyed_joints() {
        let pose = Pose::body(&[0, 990, 0, 0, 16384, 0, 16384], 7).unwrap();
        assert!(
            pose.joints[0]
                .unwrap()
                .mul_vec3(Vec3::X)
                .abs_diff_eq(Vec3::NEG_Z, 0.0001)
        );
        assert!(pose.joints[1].is_none());
        assert!(Pose::body(&[0, 1, 2, 3], 7).is_err());
    }
}
