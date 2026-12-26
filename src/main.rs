mod export;
use anyhow::{Context, Result, ensure};
use ok_converter_common::disc::{Disc, Iso};
use ok_soulcalibur2_converter::{
    SERIAL,
    pack::{Pack, Record},
};
use std::{fs, path::PathBuf};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let usage =
        "Usage: okconv-sc2 <US disc.iso|disc.7z> <new output directory> [--pack-only] [--movies]";
    let Some(input) = args.next() else {
        anyhow::bail!(usage)
    };
    if input == "-h" || input == "--help" {
        println!("{usage}");
        return Ok(());
    }
    let out = PathBuf::from(args.next().context(usage)?);
    let mut gallery = true;
    let mut movies = false;
    for arg in args {
        if arg == "--pack-only" {
            gallery = false
        } else if arg == "--movies" {
            movies = true
        } else {
            anyhow::bail!(usage)
        }
    }
    ensure!(gallery || !movies, usage);
    ensure!(!out.try_exists()?, "choose a new output directory");
    let disc = Disc::open_path(input.as_ref())?;
    let mut iso = Iso::open(disc.data()?)?;
    let index = Pack::open(&mut iso)?;
    eprintln!(
        "{SERIAL} • {} fighters, {} OLK records, {} tracks, {} movies",
        index.fighters.len(),
        index.entries.len(),
        index.tracks.len(),
        index.movies_index.len()
    );
    fs::create_dir(&out)?;
    let pack = out.join("pack");
    for dir in ["olk", "bgm", "movie"] {
        fs::create_dir_all(pack.join(dir))?;
    }
    let mut viewer = if gallery {
        Some(export::Gallery::new(&out, &index.fighters)?)
    } else {
        None
    };
    index.extract(
        &mut iso,
        |kind, name, bytes| {
            fs::write(pack.join(name), bytes)?;
            if let Some(g) = &mut viewer {
                match kind {
                    Record::Resource(e) => g
                        .record(e, bytes, name)
                        .with_context(|| format!("OLK {}/{}", e.group, e.slot))?,
                    Record::Music(i, label) => g
                        .music(label, bytes, name)
                        .with_context(|| format!("music {i}"))?,
                    Record::Movie(i) => g.video(i, name, movies)?,
                    Record::Tables | Record::Manifest => {}
                }
            }
            Ok(())
        },
        &|line| eprintln!("{line}"),
    )?;
    if let Some(g) = viewer {
        g.finish()?;
        println!("Open {}", out.join("index.html").display());
    }
    println!("Local pack: {}", pack.display());
    Ok(())
}
