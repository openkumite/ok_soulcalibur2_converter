use anyhow::{Result, ensure};
use image::{
    ImageEncoder,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use ok_soulcalibur2_converter::{
    Fighter,
    archive::{self, Entry},
    audio, model, owner, portrait_slot, texture,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{BufWriter, Write},
    path::Path,
    process::Command,
};
mod scene;

fn wav(path: &Path, pcm: audio::Pcm) -> Result<()> {
    let mut f = BufWriter::new(fs::File::create(path)?);
    let size = u32::try_from(pcm.samples.len() * 2)?;
    let step = pcm.channels * 2;
    f.write_all(b"RIFF")?;
    f.write_all(&(size + 36).to_le_bytes())?;
    f.write_all(b"WAVEfmt \x10\0\0\0\x01\0")?;
    f.write_all(&pcm.channels.to_le_bytes())?;
    f.write_all(&pcm.rate.to_le_bytes())?;
    f.write_all(&(pcm.rate * step as u32).to_le_bytes())?;
    f.write_all(&step.to_le_bytes())?;
    f.write_all(b"\x10\0data")?;
    f.write_all(&size.to_le_bytes())?;
    for v in pcm.samples {
        f.write_all(&v.to_le_bytes())?
    }
    f.flush()?;
    Ok(())
}
pub struct Gallery<'a> {
    out: &'a Path,
    fighters: &'a [Fighter],
    heights: Vec<Option<String>>,
    samples: HashMap<([u8; 32], u32), String>,
    images: HashMap<[u8; 32], String>,
    items: Vec<Value>,
    tracks: usize,
}
impl<'a> Gallery<'a> {
    pub fn new(out: &'a Path, fighters: &'a [Fighter]) -> Result<Self> {
        for dir in ["images", "sounds", "music", "models", "video"] {
            fs::create_dir(out.join(dir))?;
        }
        Ok(Self {
            out,
            fighters,
            heights: Vec::new(),
            samples: HashMap::new(),
            images: HashMap::new(),
            items: vec![],
            tracks: 0,
        })
    }
    fn name(&self, e: &Entry) -> String {
        let s = e.slot;
        if e.group == 4
            && let Some((index, variant)) = owner(s)
        {
            let who = &self.fighters[index].name;
            return match variant {
                0..8 => format!("{who} · Costume {}", variant + 1),
                8..16 => format!("{who} · Low detail {}", variant - 7),
                16..28 => format!("{who} · Weapon {}", variant - 15),
                28 | 29 => format!("{who} · Motion {}", variant - 27),
                _ => format!("{who} · Record {variant}"),
            };
        }
        if e.group == 2
            && let Some(i) = (0..self.fighters.len()).find(|&i| portrait_slot(i) == Some(s))
        {
            return format!("{} · Portrait", self.fighters[i].name);
        }
        match e.group {
            3 => format!("Stage {s:03}"),
            1 => format!("Commands {s:02}"),
            2 => format!("Interface {s:03}"),
            _ => format!("Object {s:03}"),
        }
    }
    pub fn record(&mut self, e: &Entry, bytes: &[u8], name: &str) -> Result<()> {
        let title = self.name(e);
        let base = format!("{}/{}", e.group, e.slot);
        let sections = archive::sections(bytes);
        // Group 2 is read before the model records in group 4.
        if (e.group, e.slot) == (2, 503) {
            self.heights = (0..self.fighters.len())
                .map(|i| {
                    ok_soulcalibur2_converter::profile::height(
                        sections.first().copied().unwrap_or_default(),
                        i,
                    )
                    .map(|v| v.map(str::to_owned))
                })
                .collect::<Result<_>>()?;
        }
        self.items.push(json!([
            "Archive",
            title,
            format!(
                "{base} · {} bytes · {} sections",
                bytes.len(),
                sections.len()
            ),
            format!("pack/{name}")
        ]));
        for (i, b) in sections.into_iter().enumerate() {
            if b.is_empty() {
                continue;
            }
            let id = format!("{base}/{i}");
            if b.starts_with(b"mmp\0") {
                for sample in audio::samples(b)? {
                    let hash = Sha256::digest(sample.bytes).into();
                    let key = (hash, sample.rate);
                    let path = if let Some(path) = self.samples.get(&key) {
                        path.clone()
                    } else {
                        let path = format!("sounds/{}.wav", self.samples.len());
                        wav(&self.out.join(&path), sample.decode()?)?;
                        self.samples.insert(key, path.clone());
                        path
                    };
                    self.items.push(json!([
                        "Sounds",
                        title,
                        format!(
                            "{id} · {}.{} · {} Hz",
                            sample.set, sample.index, sample.rate
                        ),
                        path
                    ]));
                }
                continue;
            }
            if b.starts_with(&[128, 0]) && b.get(4..8) == Some(&[3, 18, 4, 2]) {
                let path = format!("sounds/{}.wav", id.replace('/', "-"));
                wav(&self.out.join(&path), audio::adx(b)?)?;
                self.items.push(json!(["Sounds", title, id, path]));
            }
            let textures = texture::textures(b)?;
            let mut pictures = HashMap::new();
            for t in &textures {
                let rgba = t.decode();
                let key = Sha256::new()
                    .chain_update(t.w.to_le_bytes())
                    .chain_update(&rgba)
                    .finalize()
                    .into();
                let mut png = Vec::new();
                let path = if let Some(path) = self.images.get(&key) {
                    path.clone()
                } else {
                    let path = format!("images/{}.png", self.images.len());
                    PngEncoder::new_with_quality(
                        &mut png,
                        CompressionType::Fast,
                        FilterType::Adaptive,
                    )
                    .write_image(
                        &rgba,
                        t.w,
                        t.h,
                        image::ExtendedColorType::Rgba8,
                    )?;
                    fs::write(self.out.join(&path), &png)?;
                    self.images.insert(key, path.clone());
                    path
                };
                let kind = if e.group == 2 && e.slot == 0 {
                    "Effects"
                } else {
                    "Images"
                };
                self.items.push(json!([
                    kind,
                    title,
                    format!("{id} · #{} · {} × {} · {} bit", t.index, t.w, t.h, t.bits),
                    path
                ]));
                if b.starts_with(&[8, 12]) {
                    if png.is_empty() {
                        png = fs::read(self.out.join(path))?;
                    }
                    pictures.insert(t.index, (png, rgba));
                }
            }
            if b.starts_with(&[8, 12]) {
                let m = model::read(b, &textures)?;
                if m.indices.is_empty() {
                    continue;
                }
                let kind = if e.group == 3 {
                    "Stages"
                } else if e.group == 4
                    && let Some((_, v)) = owner(e.slot)
                {
                    match v {
                        0..=15 => "Fighters",
                        16..=27 => "Weapons",
                        _ => "Objects",
                    }
                } else {
                    "Objects"
                };
                let path = format!("models/{}.js", id.replace('/', "-"));
                let span = scene::write(&self.out.join(&path), &m, &pictures, e.group, e.slot)?;
                let mut meta = format!(
                    "{id} · {} triangles · {} bones",
                    m.indices.len() / 3,
                    m.joints.len()
                );
                if kind == "Fighters"
                    && let Some((i, _)) = owner(e.slot)
                {
                    let height = self
                        .heights
                        .get(i)
                        .and_then(Option::as_deref)
                        .unwrap_or("Not listed");
                    meta = format!("US profile height {height} · Bind pose {span:.1} cm · {meta}");
                }
                let order = if e.group == 4 {
                    owner(e.slot).map_or(0, |(_, v)| v)
                } else {
                    0
                };
                self.items.push(json!([kind, title, meta, path, order]));
            }
        }
        Ok(())
    }
    pub fn music(&mut self, label: &str, b: &[u8], name: &str) -> Result<()> {
        let pcm = audio::adx(b)?;
        let path = format!("music/{}.wav", self.tracks);
        let seconds = pcm.samples.len() / (pcm.rate as usize * 2);
        self.items.push(json!([
            "Music",
            label,
            format!(
                "{}:{:02} · Stereo · {} Hz",
                seconds / 60,
                seconds % 60,
                pcm.rate
            ),
            path,
            format!("pack/{name}")
        ]));
        wav(&self.out.join(path), pcm)?;
        self.tracks += 1;
        Ok(())
    }
    pub fn video(&mut self, i: usize, name: &str, convert: bool) -> Result<()> {
        let f = format!("pack/{name}");
        let path = if convert {
            let path = format!("video/{i}.mp4");
            let status = Command::new("ffmpeg")
                .args(["-nostdin", "-n", "-loglevel", "error", "-i"])
                .arg(self.out.join(&f))
                .args([
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a:0?",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    "17",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-movflags",
                    "+faststart",
                ])
                .arg(self.out.join(&path))
                .status()?;
            ensure!(status.success(), "ffmpeg failed for movie {i}");
            path
        } else {
            f.clone()
        };
        self.items.push(json!([
            "Movies",
            format!("Movie {}", i + 1),
            "Sofdec",
            path,
            f
        ]));
        Ok(())
    }
    pub fn finish(&self) -> Result<()> {
        eprintln!(
            "{} entries, {} unique images, {} unique sound samples",
            self.items.len(),
            self.images.len(),
            self.samples.len()
        );
        for (path, data) in [
            ("index.html", include_str!("../../gallery/index.html")),
            ("style.css", include_str!("../../gallery/style.css")),
            ("gallery.js", include_str!("../../gallery/gallery.js")),
            ("scene.js", include_str!("../../gallery/scene.js")),
        ] {
            fs::write(self.out.join(path), data)?;
        }
        fs::write(
            self.out.join("catalog.js"),
            format!("const catalog={};", serde_json::to_string(&self.items)?),
        )?;
        Ok(())
    }
}
