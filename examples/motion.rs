use anyhow::{Context, Result};
use ok_soulcalibur2_converter::{archive::sections, fighter_slot, motion::Bank};
fn main() -> Result<()> {
    let root = std::path::PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("provide a local pack directory")?,
    );
    let (mut count, mut failed, mut frames) = (0, 0, 0);
    for i in 0..24 {
        let path = root.join(format!("olk/4-{}.bin", fighter_slot(i) + 28));
        if !path.try_exists()? {
            continue;
        }
        let b = std::fs::read(path)?;
        let bank = Bank::read(sections(&b)[1])?;
        for n in 0..bank.count() {
            count += 1;
            match bank.clip(n).and_then(|clip| clip.poses()) {
                Ok(poses) => frames += poses.len(),
                Err(e) => {
                    failed += 1;
                    if failed <= 15 {
                        eprintln!("fighter {i} motion {n} — {e}")
                    }
                }
            }
        }
    }
    println!("{count} motions, {frames} poses, {failed} errors");
    anyhow::ensure!(failed == 0, "incomplete motion decoding");
    Ok(())
}
