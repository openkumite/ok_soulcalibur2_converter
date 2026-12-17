//! One local script per mesh so the viewer also works on file: URLs.
//! No external requests or third-party JavaScript required.
use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use ok_soulcalibur2_converter::model::{self, Model};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::Path,
};
pub fn write(
    path: &Path,
    m: &Model,
    png: &HashMap<usize, (Vec<u8>, Vec<u8>)>,
    group: usize,
    slot: usize,
) -> Result<f32> {
    let mut vertices = Vec::new();
    let mut groups = BTreeMap::<(Option<usize>, u8, Option<model::AlphaUse>), Vec<u8>>::new();
    let pose = m.pose(&model::world(&m.joints)?)?;
    for ((p, n), v) in pose.iter().zip(&m.vertices) {
        for x in p
            .to_array()
            .iter()
            .chain(&n.to_array())
            .chain(&v.uv.to_array())
            .chain(&v.color.to_array())
        {
            vertices.extend_from_slice(&x.to_le_bytes());
        }
    }
    for d in &m.draws {
        if d.material == 9 {
            continue;
        }
        let dst = groups
            .entry((
                d.texture,
                d.material,
                if group == 4 { d.alpha } else { None },
            ))
            .or_default();
        for idx in &m.indices[d.indices.clone()] {
            dst.extend_from_slice(&idx.to_le_bytes());
        }
    }
    let groups: Vec<_> = groups
        .iter()
        .filter_map(|((tex, material, alpha), indices)| {
            let pix = tex.and_then(|id| png.get(&id));
            let surface = model::packet_surface(
                group,
                slot,
                *tex,
                *material,
                *alpha,
                pix.map(|(_, data)| data.as_slice()),
            );
            if surface == model::Surface::Omit {
                return None;
            }
            let image = pix.map(|(bytes, _)| STANDARD.encode(bytes));
            Some(json!([
                STANDARD.encode(indices),
                image,
                material,
                surface == model::Surface::Opaque
            ]))
        })
        .collect();
    let data = json!({"vertices":STANDARD.encode(vertices),"groups":groups});
    fs::write(path, format!("loadScene(document.currentScript,{data});"))?;
    let (low, high) = pose
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), (p, _)| {
            (lo.min(p.y), hi.max(p.y))
        });
    Ok((high - low) * 100.0)
}
