//! A single extraction path for the offline gallery and the engine's VFS.
use crate::{Fighter, Region, SERIAL, archive, check, roster};
use anyhow::{Result, ensure};
use ok_converter_common::disc::Iso;
use serde_json::json;
pub struct Pack {
    pub fighters: Vec<Fighter>,
    root: Region,
    bgm: Region,
    movie: Region,
    program: Region,
    pub entries: Vec<archive::Entry>,
    pub tracks: Vec<archive::Stream>,
    pub movies_index: Vec<archive::Stream>,
}
/// The addresses of the game's own data: letters, texts, names and tables that no record has.
/// The executable's code is not in it.
pub const TABLES: std::ops::Range<usize> = 0x300000..0x4b0000;
pub enum Record<'a> {
    Resource(&'a archive::Entry),
    Music(usize, &'a str),
    Movie(usize),
    Tables,
    Manifest,
}
impl Pack {
    pub fn open(iso: &mut Iso) -> Result<Self> {
        check(iso)?;
        let fighters = roster(iso)?;
        let root = Region::find(iso, "ROOT.OLK")?;
        let entries = archive::olk(iso, &root)?;
        let bgm = Region::find(iso, "BGM.AFS")?;
        let movie = Region::find(iso, "MOVIE.AFS")?;
        let tracks = archive::afs(iso, &bgm)?;
        let movies_index = archive::afs(iso, &movie)?;

        ensure!(
            entries.len() == 1107 && tracks.len() == 76 && movies_index.len() == 3,
            "unexpected US disc layout"
        );
        Ok(Self {
            fighters,
            root,
            bgm,
            movie,
            program: Region::find(iso, "SLUS_206.43")?,
            entries,
            tracks,
            movies_index,
        })
    }
    pub fn extract(
        &self,
        iso: &mut Iso,
        mut write: impl FnMut(Record<'_>, &str, &[u8]) -> Result<()>,
        log: &dyn Fn(&str),
    ) -> Result<()> {
        let Self {
            fighters,
            root,
            bgm,
            movie,
            program,
            entries,
            tracks,
            movies_index,
        } = self;
        let mut list = vec![];
        for (i, e) in entries.iter().enumerate() {
            if i % 100 == 0 {
                log(&format!("Resources {i}/{}", entries.len()));
            }
            let bytes = root.read(iso, e.bytes.clone())?;
            let name = format!("olk/{}-{}.bin", e.group, e.slot);
            list.push(json!([e.group, e.slot, bytes.len()]));
            write(Record::Resource(e), &name, &bytes)?;
        }
        for (i, t) in tracks.iter().enumerate() {
            if i % 10 == 0 {
                log(&format!("Music {i}/{}", tracks.len()));
            }
            let bytes = bgm.read(iso, t.bytes.clone())?;
            let name = format!("bgm/{i}.adx");
            write(Record::Music(i, &t.label), &name, &bytes)?;
        }
        for (i, t) in movies_index.iter().enumerate() {
            let name = format!("movie/{i}.sfd");
            write(Record::Movie(i), &name, &movie.read(iso, t.bytes.clone())?)?;
        }
        let tables = [TABLES.start - 0xff000, TABLES.end - 0xff000];
        write(
            Record::Tables,
            "tables.bin",
            &program.read(iso, tables[0]..tables[1])?,
        )?;
        // ("slot" only counts the rows: readers check it, and it is not where the two mimics' bodies are)
        let roster: Vec<_> = fighters
            .iter()
            .enumerate()
            .map(|(i, f)| json!({"id":f.id,"name":f.name,"slot":46 + 39 * i}))
            .collect();
        let manifest = json!({"version":1,"serial":SERIAL,"fighters":roster,"records":list,"music":tracks.len(),"movies":movies_index.len()});
        write(
            Record::Manifest,
            "sc2.json",
            &serde_json::to_vec_pretty(&manifest)?,
        )?;

        Ok(())
    }
}
