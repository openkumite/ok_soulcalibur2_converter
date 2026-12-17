use anyhow::{Context, Result};
use ok_converter_common::disc::{Disc, Iso};
use ok_soulcalibur2_converter::{Region, archive, check, model, texture};
fn main() -> Result<()> {
    let file = std::env::args_os().nth(1).context("provide disc")?;
    let disc = Disc::open_path(file.as_ref())?;
    let mut iso = Iso::open(disc.data()?)?;
    check(&mut iso)?;
    let root = Region::find(&iso, "ROOT.OLK")?;
    for e in archive::olk(&mut iso, &root)? {
        let d = root.read(&mut iso, e.bytes)?;
        for (i, b) in archive::sections(&d).into_iter().enumerate() {
            if !b.starts_with(&[8, 12]) {
                continue;
            }
            print!("{}/{}/{} ", e.group, e.slot, i);
            let t = texture::textures(b)?;
            let r = model::read(b, &t).and_then(|m| {
                let v = m.pose(&model::world(&m.joints)?)?;
                let mut lo = glam::Vec3::splat(f32::MAX);
                let mut hi = -lo;
                for (p, _) in &v {
                    lo = lo.min(*p);
                    hi = hi.max(*p)
                }
                println!(
                    "{} {} {} {} {} {} {} {:.3} {:.3} {:.3} {:.3} {:.3} {:.3}",
                    t.len(),
                    m.joints.len(),
                    v.len(),
                    m.indices.len() / 3,
                    m.controllers,
                    m.draws.len(),
                    m.draws.iter().filter(|d| d.texture.is_none()).count(),
                    lo.x,
                    lo.y,
                    lo.z,
                    hi.x,
                    hi.y,
                    hi.z
                );
                Ok(())
            });
            if let Err(e) = r {
                println!("ERR {e:#}")
            }
        }
    }
    Ok(())
}
