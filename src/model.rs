//! The OLK models carry texture uploads, a skeleton and VIF draw packets.
//! Skinning is done in each joint's local coordinates. Each contribution already
//! contains the weight in xyz, so the translation must be multiplied by w too.
use crate::{half, take, texture::Texture, word};
use anyhow::{Context, Result, ensure};
use glam::{EulerRot, Mat4, Quat, Vec2, Vec3, Vec4};
use std::f32::consts::TAU;
use std::ops::Range;

fn vec3(b: &[u8], p: usize) -> Result<Vec3> {
    let v = Vec3::from_slice(&floats::<3>(b, p)?);
    Ok(v)
}
// Some zero-area triangles on the disc (e.g. articulated weapons) carry
// a quiet NaN instead of a normal. Treat just those normals as unlit.
fn normal(b: &[u8], a: usize) -> Result<Vec3> {
    take(b, a, 12)?;
    Ok(vec3(b, a).unwrap_or(Vec3::ZERO))
}
fn floats<const N: usize>(b: &[u8], p: usize) -> Result<[f32; N]> {
    let mut out = [0.; N];
    for (x, s) in out.iter_mut().zip(take(b, p, 4 * N)?.as_chunks::<4>().0) {
        *x = f32::from_le_bytes(*s);
        ensure!(x.is_finite(), "non-finite vector");
    }
    Ok(out)
}
#[derive(Clone, Debug)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub translation: Vec3,
    /// Local angles in turns, in X,Y,Z order.
    pub rotation: Vec3,
}
impl Joint {
    pub fn local(&self) -> Mat4 {
        let r = self.rotation * TAU;
        Mat4::from_rotation_translation(
            Quat::from_euler(EulerRot::ZYX, r.z, r.y, r.x),
            self.translation,
        )
    }
}
pub fn world(joints: &[Joint]) -> Result<Vec<Mat4>> {
    let mut out = Vec::new();
    for joint in joints {
        let mut m = joint.local();
        if let Some(id) = joint.parent {
            m = *out.get(id).context("invalid joint order")? * m;
        }
        ensure!(m.is_finite(), "invalid pose");
        out.push(m);
    }
    if out.is_empty() {
        out.push(Mat4::IDENTITY);
    }
    Ok(out)
}
fn skeleton(b: &[u8]) -> Result<Vec<Joint>> {
    let n = half(b, 10)?;
    let at = word(b, 16)?;
    ensure!(n <= 256, "too many bones");
    take(b, at, n * 64)?;
    (0..n)
        .map(|i| {
            let a = at + i * 64;
            let name = word(b, a + 44)?;
            let name = b.get(name..).context("joint name")?;
            let name = &name[..name.len().min(64)];
            let parent = b[a + 61];
            Ok(Joint {
                name: String::from_utf8_lossy(name.split(|c| *c == 0).next().unwrap_or_default())
                    .into_owned(),
                parent: (parent != 255).then_some(parent as usize),
                translation: vec3(b, a + 16)?,
                rotation: vec3(b, a + 32)?,
            })
        })
        .collect()
}
#[derive(Debug, Clone, Copy, Default)]
pub struct Influence {
    /// A rigid stage vertex already placed by the setup stream.
    pub world_space: bool,
    pub joint: u8,
    pub position: Vec4,
    pub normal: Vec3,
}
#[derive(Debug, Clone)]
pub struct Vertex {
    pub weights: Range<usize>,
    pub uv: Vec2,
    pub color: Vec4,
}
/// Conservative fallback for a single diffuse pass. The archive retains
/// the full texture for separate specular and light-map passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Omit,
    Opaque,
    Cutout,
}

// On these US architectural textures the alpha channel appears to
// modulate highlights. Cutting diffuse at 50% removes marble columns, inlays
// and metalwork. Stay conservative: foliage and effects use the same
// material with real coverage, sometimes without any fully clear texels.
fn solid_detail(stage: usize, image: usize) -> bool {
    matches!(
        (stage, image),
        (0, 21..=23 | 37 | 38 | 43 | 48)
            | (20, 0 | 13 | 14 | 22)
            | (34, 43 | 65 | 76 | 77 | 82)
            | (90, 1 | 95)
            | (104, 18 | 54)
            | (201, 65 | 66)
            | (253, 35)
            | (260 | 274, 38)
            | (281, 8 | 11)
            | (288, 32..=34)
            | (302, 9)
            | (328 | 342, 13 | 26)
            | (335 | 370 | 377 | 384, 13 | 16)
            | (349, 16 | 25 | 26)
            | (356 | 363, 12 | 17)
            | (363, 11)
    )
}

/// Interpret the alpha channel for a particular US draw packet. A gloss
/// map and a cutout can both have a peak below full opacity.
pub fn surface(
    group: usize,
    slot: usize,
    texture: Option<usize>,
    material: u8,
    pixels: Option<&[u8]>,
) -> Surface {
    match (group, slot, texture, material) {
        (3, stage, Some(image), 3) if pixels.is_some() && solid_detail(stage, image) => {
            Surface::Opaque
        }
        // Mitsurugi's red brush strokes are a decal on his trousers.
        (4, 46 | 54, Some(25), 3) => Surface::Cutout,
        _ => diffuse(group == 3, material, pixels),
    }
}

pub fn diffuse(stage: bool, material: u8, pixels: Option<&[u8]>) -> Surface {
    match (stage, material, pixels) {
        (_, 9, _) | (true, 3, None) => Surface::Omit,
        (true, 1, Some(rgba))
            if rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[..3] == [255; 3] || px[..3] == [0; 3]) =>
        {
            Surface::Omit
        }
        (_, 7, _) => Surface::Opaque,
        (false, 3, Some(rgba)) if !rgba.iter().skip(3).step_by(4).any(|a| *a == 255) => {
            Surface::Opaque
        }
        _ => Surface::Cutout,
    }
}

#[derive(Debug)]
pub struct Draw {
    pub material: u8,
    pub group: usize,
    pub texture: Option<usize>,
    pub indices: Range<usize>,
}
#[derive(Debug, Default)]
pub struct Model {
    pub joints: Vec<Joint>,
    pub vertices: Vec<Vertex>,
    pub weights: Vec<Influence>,
    pub indices: Vec<u32>,
    pub draws: Vec<Draw>,
    /// Stage controllers use separate records outside the static mesh.
    pub controllers: usize,
}
impl Model {
    pub fn pose(&self, matrices: &[Mat4]) -> Result<Vec<(Vec3, Vec3)>> {
        self.vertices
            .iter()
            .map(|v| {
                let mut point = Vec4::ZERO;
                let mut normal = Vec3::ZERO;
                for w in self
                    .weights
                    .get(v.weights.clone())
                    .context("influence range")?
                {
                    let m = if w.world_space {
                        &Mat4::IDENTITY
                    } else {
                        matrices
                            .get(w.joint as usize)
                            .context("missing pose joint")?
                    };
                    point += *m * w.position;
                    normal += m.transform_vector3(w.normal);
                }
                ensure!(
                    point.is_finite() && normal.is_finite(),
                    "invalid skinning result"
                );
                Ok((point.truncate(), normal.normalize_or_zero()))
            })
            .collect()
    }
    fn push(&mut self, start: usize, weight: usize, uv: Vec2, color: Vec4, skip: bool) {
        let i = self.vertices.len() as u32;
        if i >= start as u32 + 2 && !skip {
            let flip = (i - start as u32) & 1;
            self.indices
                .extend_from_slice(&[i - 2 + flip, i - 1 - flip, i]);
        }
        self.vertices.push(Vertex {
            weights: weight..self.weights.len(),
            uv,
            color: color / 128.,
        });
    }
    fn skin(&mut self, b: &[u8], p: usize, remap: &[u8]) -> Result<()> {
        take(b, p, 32)?;
        ensure!(b[p + 15] == 0x6c, "expected skin packet");
        let first = self.vertices.len();
        let mut a = p + 32;
        for _ in 0..b[p + 16] {
            let weight = self.weights.len();
            loop {
                let code = half(b, a + 28)?;
                let joint = *remap
                    .get((code & 0x7fff) / 4)
                    .context("joint outside palette")?;
                let position = Vec4::from_array(floats(b, a)?);
                let normal = normal(b, a + 16)?;
                self.weights.push(Influence {
                    world_space: false,
                    joint,
                    position,
                    normal,
                });
                a += 32;
                if code & 0x8000 != 0 {
                    break;
                }
                ensure!(
                    self.weights.len() - weight < 16,
                    "unterminated skin weights"
                );
            }
            self.push(
                first,
                weight,
                Vec2::from_array(floats(b, a)?),
                Vec4::from_array(floats(b, a + 16)?),
                word(b, a + 12)? != 0,
            );
            a += 32;
        }
        Ok(())
    }
    fn rigid(&mut self, b: &[u8], p: usize, joint: u8) -> Result<()> {
        take(b, p, 32)?;
        ensure!(b[p + 7] == 0x6c, "expected rigid packet");
        let first = self.vertices.len();
        let mut a = p + 28;
        let count = b[p + 8] as usize;
        let mut channel = [None; 5];
        for _ in 0..4 {
            let h = take(b, a, 4)?;
            let slot = h[0] as usize;
            if !(1..=4).contains(&slot) || h[1] != 128 {
                break;
            }
            ensure!(
                h[2] as usize == count
                    && matches!((slot, h[3]), (3, 108) | (4, 104) | (2, 96 | 108) | (1, 100)),
                "unsupported VIF channel"
            );
            let stride = (h[3] - 92) as usize;
            channel[slot] = Some((a + 4, stride));
            a += 4 + count * stride;
            if slot == 1 {
                break;
            }
        }
        let (xyz, _) = channel[3].context("missing positions")?;
        for i in 0..count {
            let pos = xyz + i * 16;
            let weight = self.weights.len();
            let normal = if let Some((r, s)) = channel[4] {
                normal(b, r + i * s)?
            } else {
                Vec3::ZERO
            };
            self.weights.push(Influence {
                world_space: false,
                joint,
                position: vec3(b, pos)?.extend(1.),
                normal,
            });
            let uv = if let Some((r, s)) = channel[1] {
                Vec2::from_array(floats(b, r + i * s)?)
            } else {
                Vec2::ZERO
            };
            let color = match channel[2] {
                Some((r, 4)) => Vec4::splat(floats::<1>(b, r + 4 * i)?[0]),
                Some((r, s)) => Vec4::from_array(floats(b, r + i * s)?),
                None => Vec4::splat(128.),
            };
            self.push(first, weight, uv, color, half(b, pos + 12)? & 32768 != 0);
        }
        Ok(())
    }
}
struct Reader<'a> {
    model: Model,
    b: &'a [u8],
    images: &'a [Texture<'a>],
    budget: usize,
}
impl Reader<'_> {
    fn packet(&mut self, p: usize, bones: &[u8], skin: bool) -> Result<()> {
        self.budget = self.budget.checked_sub(1).context("excessive packets")?;
        ensure!(
            self.model.vertices.len() < 750000 && self.model.weights.len() < 1500000,
            "oversized mesh"
        );
        if skin {
            self.model.skin(self.b, p, bones)
        } else {
            self.model.rigid(self.b, p, bones[0])
        }
    }
    fn stream(&mut self, group: usize, mut r: usize, bones: &[u8], skin: bool) -> Result<()> {
        let b = self.b;
        let mut texture = None;
        let mut material = 0;
        loop {
            self.budget = self.budget.checked_sub(1).context("excessive commands")?;
            let head = take(b, r, 2)?;
            let n = head[1] as usize;
            let start = self.model.indices.len();
            match head[0] {
                0 => break,
                3 => {
                    let ptr = word(b, r + 4)?;
                    take(b, ptr, 40)?;
                    let tbp = word(b, ptr + 32)? & 0x3fff;
                    let cbp = (word(b, ptr + 36)? >> 5) & 0x3fff;
                    texture = self
                        .images
                        .iter()
                        .find(|t| t.tbp == tbp && (t.cbp == cbp || t.bits == 32))
                        .map(|t| t.index);
                }
                2 => self.packet(word(b, r + 4)?, bones, skin)?,
                5 => {
                    let mut a = word(b, r + 4)?;
                    loop {
                        self.budget = self.budget.checked_sub(1).context("excessive DMA tags")?;
                        let tag = take(b, a, 16)?;
                        match tag[3] {
                            0x30 => self.packet(word(tag, 4)?, bones, skin)?,
                            0x60 => break,
                            _ => {}
                        }
                        a += 16;
                    }
                }
                7 => material = take(b, r, 3)?[2],
                1 | 4 | 6 | 8 => {}
                _ => anyhow::bail!("unsupported draw command {}", head[0]),
            }
            let end = self.model.indices.len();
            if end > start {
                self.model.draws.push(Draw {
                    group,
                    texture,
                    material,
                    indices: start..end,
                });
            }
            // RET ends a DMA sublist. Its parent draw stream can have more materials.
            ensure!(n >= 4, "empty draw command");
            r += n;
        }
        Ok(())
    }
}
// A stage's setup stream has a linked list of draw records. Each drawable
// group consumes one record, independent of its material count. Controller
// groups do not consume one. Follow the link to skip variable-sized commands.
fn placement(data: &[u8], cursor: &mut usize) -> Result<Mat4> {
    let header = take(data, *cursor, 16)?;
    ensure!(
        word(header, 0)? == 1 && word(header, 8)? == 3,
        "invalid stage draw record"
    );
    let next = word(header, 4)?;
    ensure!(
        next > *cursor && next <= data.len(),
        "invalid stage draw link"
    );
    *cursor = next;
    let matrix = Mat4::from_cols_array(&floats(data, word(header, 12)?)?);
    ensure!(matrix.row(3) == Vec4::W, "expected affine stage transform");
    Ok(matrix)
}

pub fn read(data: &[u8], images: &[Texture<'_>]) -> Result<Model> {
    ensure!(
        data.starts_with(&[8, 12]) && data.len() <= 32 * 1024 * 1024,
        "invalid model"
    );
    let joints = skeleton(data)?;
    let mut reader = Reader {
        model: Model {
            joints,
            ..Model::default()
        },
        b: data,
        images,
        budget: 200_000,
    };
    let n = half(data, 8)?;
    ensure!(n <= 2048, "too many groups");
    let setup = word(data, 28)?;
    let mut cursor = if setup != 0 && word(data, setup)? == 2 {
        Some(setup + 8)
    } else {
        None
    };
    for i in 0..n {
        let a = word(data, 40 + 4 * i)?;
        if a == 0 {
            continue;
        }
        let h = take(data, a, 8)?;
        let (bones, table) = match h[0] {
            0 => (&h[3..4], a + 8),
            1 => {
                ensure!(h[3] <= 32, "long joint list");
                (take(data, a + 4, h[3] as usize)?, a + 40)
            }
            2 => {
                reader.model.controllers += 1;
                continue;
            }
            _ => anyhow::bail!("invalid model group"),
        };
        let first = reader.model.weights.len();
        for j in 0..h[1] as usize {
            let handle = word(data, table + j * 4)?;
            let stream = word(take(data, handle, 8)?, 4)?;
            reader
                .stream(i, stream, bones, h[0] == 1)
                .with_context(|| format!("group {i} stream {j}"))?;
        }
        if let Some(cursor) = cursor.as_mut() {
            let m = placement(data, cursor).with_context(|| format!("stage group {i}"))?;
            // A skinned prop also owns a setup record. Its skeleton already
            // carries the pose, but the next rigid group needs its own matrix.
            if h[0] == 1 {
                continue;
            }
            for w in &mut reader.model.weights[first..] {
                w.world_space = true;
                w.position = m * w.position;
                w.normal = m.transform_vector3(w.normal).normalize_or_zero();
            }
        }
    }
    let model = reader.model;
    ensure!(
        model
            .weights
            .iter()
            .all(|w| (w.joint as usize) < model.joints.len().max(1)),
        "invalid vertex joint"
    );
    Ok(model)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skinned_prop_consumes_a_draw_record_before_the_rigid_group() {
        // Empty streams exercise the setup cursor without any game assets.
        let mut bytes = [0u8; 256];
        bytes[..2].copy_from_slice(&[8, 12]);
        bytes[8] = 2;
        bytes[28] = 112;
        bytes[40] = 48;
        bytes[44] = 96;
        bytes[48] = 1;
        bytes[112] = 2;
        for offset in [120, 136] {
            bytes[offset] = 1;
            bytes[offset + 4] = (offset + 16) as u8;
            bytes[offset + 8] = 3;
            bytes[offset + 12] = 160;
        }
        for (i, v) in Mat4::IDENTITY.to_cols_array().iter().enumerate() {
            bytes[160 + 4 * i..164 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        assert!(read(&bytes, &[]).is_ok());
        bytes[136] = 0;
        assert!(read(&bytes, &[]).is_err());
    }
    #[test]
    fn stage_setup_and_bones_do_not_transform_each_other() {
        let mut m = Model::default();
        for world_space in [true, false] {
            let first = m.weights.len();
            m.weights.push(Influence {
                world_space,
                position: Vec4::W,
                ..Default::default()
            });
            m.push(0, first, Vec2::ZERO, Vec4::ONE, true);
        }
        let p = m.pose(&[Mat4::from_translation(Vec3::X)]).unwrap();
        assert_eq!(p[0].0, Vec3::ZERO);
        assert_eq!(p[1].0, Vec3::X);
    }
    #[test]
    fn gloss_and_masks_are_distinct_from_cutouts() {
        let gloss = Some([20, 30, 40, 84].as_slice());
        assert_eq!(surface(3, 20, Some(13), 3, gloss), Surface::Opaque);
        assert_eq!(surface(3, 104, Some(81), 3, gloss), Surface::Cutout);
        assert_eq!(surface(3, 20, Some(13), 3, None), Surface::Omit);
        assert_eq!(surface(4, 46, Some(25), 3, gloss), Surface::Cutout);
        assert_eq!(surface(4, 46, Some(25), 7, gloss), Surface::Opaque);
        assert_eq!(diffuse(true, 1, Some(&[255; 4])), Surface::Omit);
        assert_eq!(diffuse(false, 3, Some(&[64; 4])), Surface::Opaque);
        assert_eq!(
            diffuse(false, 3, Some(&[0, 0, 0, 0, 40, 30, 20, 255])),
            Surface::Cutout
        );
    }

    #[test]
    fn stage_record_skips_extra_commands_and_rejects_bad_links() {
        let mut bytes = [0u8; 128];
        bytes[..16].copy_from_slice(&[1, 0, 0, 0, 36, 0, 0, 0, 3, 0, 0, 0, 64, 0, 0, 0]);
        let translation = Vec3::new(9., -1., 2.);
        for (n, v) in Mat4::from_translation(translation)
            .to_cols_array()
            .iter()
            .enumerate()
        {
            bytes[64 + n * 4..68 + n * 4].copy_from_slice(&v.to_le_bytes());
        }
        let mut p = 0;
        assert_eq!(
            placement(&bytes, &mut p)
                .unwrap()
                .transform_point3(Vec3::ZERO),
            translation
        );
        assert_eq!(p, 36);
        assert!(placement(&bytes[..127], &mut 0).is_err());
        bytes[4] = 0;
        assert!(placement(&bytes, &mut 0).is_err());
    }
}
