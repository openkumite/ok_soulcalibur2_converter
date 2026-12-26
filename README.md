# Soulcalibur II disc converter

Read a local **US PlayStation 2 disc** (SLUS-20643), inspect its resources offline and create a data pack for [OpenKumite](https://github.com/openkumite/openkumite). The repository contains MIT-licensed tooling. Supply your own disc and keep its files and generated output private.

## Run

Install current stable Rust. Use a new output directory on a volume with several GB free. Either a raw ISO or a 7z archive containing the ISO works.

```sh
cargo run --release --locked --bin okconv-sc2 -- "Soulcalibur II (USA).7z" "./out"
```

Open `out/index.html` in a browser with WebGL 2. No server or network connection is needed. Search by fighter, type or record number. Use the arrow keys in the list, drag the 3D view to rotate and scroll to zoom. To reduce disk usage, pass `--pack-only`. To add playable movie previews instead, install FFmpeg with libx264 and pass `--movies`.

## Output

- `pack/sc2.json` records the disc serial, fighter order, resource slots and stream counts. The converter writes this file last. The engine and the CLI use the same `pack::Pack::extract` function.
- `pack/olk` preserves 1,107 nonempty records with their original group and slot numbers. This includes command, animation and stage tables. `pack/tables.bin` holds the data that only the executable has: letters, texts, names and tables, from address 0x300000 on. Its code, the padding files and file system are excluded.
- `pack/bgm` and `pack/movie` hold the 76 ADX streams and three Sofdec movies. The portable audio reader decodes both the version 3 music and the stereo version 4 ADX streams demultiplexed from these movies.
- The optional gallery includes PNGs, WebGL models and WAV files. Identical sounds at the same rate share a file. Repeated references remain searchable under the record that uses them.

## Coverage and limits

The tested US disc has 24 fighter entries, 116 costume and detail variants and 294 weapon model records. Of 43 stage records, 42 contain drawable triangles, including a placeholder plane. Variants and submeshes count separately from playable stages. The archive tab retains records that have no preview.

Costume draws use the PS2 texture binding to distinguish solid gloss maps from hair and decal coverage. The model reader also exposes ambient, diffuse, specular and focus coefficients from extended material commands. Facial joints use their separate rest orientation, including the jaw, eyes and eyelids. Models use bind poses. Clothing, hair, equipment offsets, highlights and transparency can differ from gameplay. The viewer places static stage groups with the disc’s draw matrices and displays meshes and effect sheets. Stage controllers, gallery animation playback, lighting passes and effect timing remain under investigation. The pack preserves the original records for further decoding. Other regional releases have not been validated.

The texture decoder keeps the GS upload rectangle separate from the displayed size. Rectangular 4-bit textures within a single page use the transposed block layout. Regenerate an older gallery to refresh the PNGs and models. The engine reads the original texture banks directly from existing packs.

The gallery shows each fighter’s US profile height beside the full model span. See the [height comparison](docs/fighter-heights.md) for the PS2 and Japanese arcade figures and how clothing affects the measurements.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo check --locked --lib --no-default-features --target wasm32-unknown-unknown --target aarch64-linux-android
cargo run --release --locked --example audit -- "disc.iso"
```

The optional audit prints the OLK key, texture count, joint count, vertices, triangles, controller count, draws, unmatched materials and spatial bounds for each model. Unit tests use synthetic records. CI never needs a game disc.

The GS address tables are adapted from the MIT-licensed [Tekken 4 converter](https://github.com/openkumite/ok_tekken4_converter). Game names and original assets belong to their respective owners.

## Motion banks

The portable motion reader expands block-local prefix codes, integrates signed second differences and converts axis-angle tracks to joint rotations. `Clip::attachment_parents` exposes the three raw parent IDs for paired attachment tracks. Check the motion mask before using a parent. The original pack already contains these headers, so existing exports continue to work. Use `cargo run --release --locked --example motion -- ./out/pack` for an audit. The US disc contains 9,689 clips in 22 individual motion banks, yielding 468,244 stored poses before interpolation. This checks that the records decode. Move bindings, shared styles, event timing and physics still need independent validation.
