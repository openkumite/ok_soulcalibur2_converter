use glam::{Mat4, Vec3, Vec4};
use ok_soulcalibur2_converter::{FIGHTER_IDS, audio, fighter_slot, model, owner, texture};
fn put(b: &mut [u8], p: usize, v: u32) {
    b[p..p + 4].copy_from_slice(&v.to_le_bytes())
}
#[test]
fn dma_return_resumes_draw_stream() {
    let mut b = [0u8; 384];
    b[..2].copy_from_slice(&[8, 12]);
    b[8] = 1;
    put(&mut b, 40, 48);
    b[49] = 1;
    put(&mut b, 56, 64);
    put(&mut b, 68, 80);
    for (i, t) in [112, 144].into_iter().enumerate() {
        let a = 80 + 8 * i;
        b[a] = 5;
        b[a + 1] = 8;
        put(&mut b, a + 4, t as u32);
        b[t + 3] = 0x30;
        put(&mut b, t + 4, 176);
        b[t + 19] = 0x60;
    }
    b[96 + 1] = 4;
    b[176 + 7] = 108;
    b[176 + 8] = 3;
    b[204..208].copy_from_slice(&[3, 128, 3, 108]);
    for i in 0..3 {
        put(&mut b, 208 + i * 16, (i as f32).to_bits());
    }
    let m = model::read(&b, &[]).unwrap();
    assert_eq!(m.indices, [0, 1, 2, 3, 4, 5]);
    assert_eq!(m.draws.len(), 2);
    assert_eq!(m.pose(&[Mat4::IDENTITY]).unwrap()[2].0, Vec3::X * 2.);
    b[144 + 19] = 0;
    assert!(model::read(&b, &[]).is_err());
}
#[test]
fn skinning_scales_translation_once() {
    let mut m = model::Model::default();
    for joint in 0..2 {
        m.weights.push(model::Influence {
            joint,
            world_space: false,
            position: Vec4::new(0.5, 0., 0., 0.5),
            normal: Vec3::Y * 0.5,
        });
    }
    m.vertices.push(model::Vertex {
        weights: 0..2,
        uv: Default::default(),
        color: Vec4::ONE,
    });
    assert_eq!(
        m.pose(&[Mat4::IDENTITY, Mat4::from_translation(Vec3::Y * 4.)])
            .unwrap(),
        [(Vec3::new(1., 2., 0.), Vec3::Y)]
    );
    assert!(m.pose(&[]).is_err());
}
#[test]
fn unswizzled_pixel_and_alpha() {
    let mut b = [0u8; 224];
    b[..5].copy_from_slice(&[2, 4, 4, 0, 1]);
    b[8] = 16;
    b[16] = 32;
    b[24] = 1;
    b[36] = 48;
    put(&mut b, 48, 0x10000006);
    put(&mut b, 84, 0x10000);
    b[88] = 80;
    b[112] = 1;
    b[116] = 1;
    b[120] = 82;
    put(&mut b, 160, 0x30000001);
    put(&mut b, 164, 208);
    b[208..212].copy_from_slice(&[42, 13, 7, 64]);
    assert_eq!(texture::textures(&b).unwrap()[0].decode(), [42, 13, 7, 128]);
    b[164] = 240;
    assert!(texture::textures(&b).unwrap().is_empty());
}
#[test]
fn slot_mapping_roundtrips() {
    for i in 0..FIGHTER_IDS.len() {
        for j in 0..39 {
            assert_eq!(owner(fighter_slot(i) + j), Some((i, j)));
        }
    }
    // Inferno's body comes before Charade's.
    assert_eq!((FIGHTER_IDS[19], fighter_slot(19)), (19, 748));
    assert_eq!((FIGHTER_IDS[18], fighter_slot(18)), (24, 787));
    assert_eq!(owner(45), None);
    assert_eq!(owner(fighter_slot(24)), None);
}
#[test]
fn adx_stops_at_declared_sample_count() {
    let mut input = [0u8; 72];
    input[..20].copy_from_slice(&[
        128, 0, 0, 32, 3, 18, 4, 2, 0, 0, 187, 128, 0, 0, 0, 1, 1, 244, 3, 0,
    ]);
    input[30..36].copy_from_slice(b"(c)CRI");
    input[37] = 2;
    input[38] = 0x10;
    input[55] = 3;
    input[56] = 0xf0;
    assert_eq!(audio::adx(&input).unwrap().samples, [2, -3]);
    assert!(audio::adx(&input[..70]).is_err());
}
#[test]
fn invalid_offsets_do_not_panic() {
    for size in 0..=512 {
        let mut b = vec![255; size];
        for prefix in [&[8, 12][..], &[2, 4, 6, 0], b"mmp\0"] {
            if size >= prefix.len() {
                b[..prefix.len()].copy_from_slice(prefix);
            }
            let _ = texture::textures(&b);
            let _ = model::read(&b, &[]);
            let _ = audio::samples(&b);
        }
    }
}
