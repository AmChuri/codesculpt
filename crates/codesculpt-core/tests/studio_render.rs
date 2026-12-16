use codesculpt_core::primitives::make_box;
use codesculpt_core::studio::{render_rgb, StudioOpts};

#[test]
fn studio_render_is_deterministic_and_lit() {
    let mut b = make_box(10.0, 10.0, 10.0, 1);
    b.translate(codesculpt_core::math::Vec3::new(0.0, 0.0, 5.0));
    let o = StudioOpts { width: 64, height: 48, spp: 8, ..Default::default() };
    let a = render_rgb(&[&b], &o).unwrap();
    let a2 = render_rgb(&[&b], &o).unwrap();
    assert_eq!(a.len(), 64 * 48 * 3);
    assert_eq!(a, a2, "same seed, same image");
    // the box (centre pixel) is darker than the white backdrop corner
    let px = |x: usize, y: usize| { let i = (y * 64 + x) * 3; u32::from(a[i]) + u32::from(a[i + 1]) + u32::from(a[i + 2]) };
    assert!(px(32, 24) < px(1, 1), "centre {} corner {}", px(32, 24), px(1, 1));
}

#[test]
fn dark_backdrop_is_dark_and_light_stays_the_default() {
    use codesculpt_core::studio::Backdrop;
    let mut b = make_box(10.0, 10.0, 10.0, 1);
    b.translate(codesculpt_core::math::Vec3::new(0.0, 0.0, 5.0));
    let light = StudioOpts { width: 64, height: 48, spp: 8, ..Default::default() };
    assert_eq!(light.backdrop, Backdrop::Light, "light studio is the default");
    let dark = StudioOpts { backdrop: Backdrop::Dark, ..light.clone() };
    let (l, d) = (render_rgb(&[&b], &light).unwrap(), render_rgb(&[&b], &dark).unwrap());
    let px = |img: &[u8], x: usize, y: usize| {
        let i = (y * 64 + x) * 3;
        [img[i], img[i + 1], img[i + 2]]
    };
    // corners: white sweep vs near-black sweep (the same colour on every run)
    for (x, y) in [(1, 1), (62, 1)] {
        assert!(px(&l, x, y).iter().all(|&c| c > 220), "light corner {:?}", px(&l, x, y));
        assert!(px(&d, x, y).iter().all(|&c| c < 40), "dark corner {:?}", px(&d, x, y));
    }
    assert_eq!(px(&d, 1, 1), px(&d, 62, 1), "flat backdrop");
    // the part stays lit (brighter than the dark backdrop) and renders deterministically
    let sum = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
    assert!(sum(px(&d, 32, 24)) > sum(px(&d, 1, 1)) + 60, "part {:?} backdrop {:?}", px(&d, 32, 24), px(&d, 1, 1));
    assert_eq!(d, render_rgb(&[&b], &dark).unwrap());
    assert_eq!(Backdrop::parse(" Dark "), Some(Backdrop::Dark));
    assert_eq!(Backdrop::parse("light"), Some(Backdrop::Light));
    assert_eq!(Backdrop::parse("grey"), None);
}

/// A small terrain: a heightmap that rises from 2 mm on the left (-X) to 14 mm on the right (+X),
/// coloured by height with `vcolor(low=blue, high=orange, axis=z)`.
fn vcolor_slope(material: Option<[f32; 4]>) -> codesculpt_core::mesh::PolyMesh {
    use codesculpt_core::heightmap::{heightmap_mesh, HeightmapOpts};
    use codesculpt_core::image_io::Gray;
    use codesculpt_core::ops::{op_vcolor, VColorParams};
    let (w, h) = (24, 24);
    let img = Gray { w, h, v: (0..w * h).map(|i| (i % w) as f64 / (w - 1) as f64).collect(), alpha: None };
    let hm = HeightmapOpts { width: Some(40.0), height: None, depth: 12.0, base: 2.0, invert: false, res: 24, smooth: 0, center: true };
    let mut m = heightmap_mesh(&img, &hm, 1).expect("heightmap");
    if let Some(color) = material {
        m.materials.push(codesculpt_core::mesh::Material { name: "tint".into(), color, ..Default::default() });
    }
    let ramp = VColorParams { low: Some([0.1, 0.3, 0.9, 1.0]), high: Some([0.95, 0.45, 0.1, 1.0]), axis: 2, ..Default::default() };
    op_vcolor(&m, &ramp).expect("vcolor")
}

#[test]
fn studio_uses_vcolor_vertex_colours_blended_by_height() {
    let o = StudioOpts { width: 64, height: 48, spp: 8, view: "top".into(), ..Default::default() };
    let px = |img: &[u8], x: usize| {
        let i = (24 * 64 + x) * 3;
        [i32::from(img[i]), i32::from(img[i + 1]), i32::from(img[i + 2])]
    };
    // the top view puts +X on the right: low (blue) ground on the left, high (orange) on the right
    let cols = [16, 26, 38, 48];
    for (what, material) in [("no material", None), ("white material", Some([1.0, 1.0, 1.0, 1.0]))] {
        let img = render_rgb(&[&vcolor_slope(material)], &o).unwrap();
        let (lo, hi) = (px(&img, cols[0]), px(&img, cols[3]));
        assert!(lo[2] > lo[0] + 60, "{what}: low ground is blue, got {lo:?}");
        assert!(hi[0] > hi[2] + 60, "{what}: high ground is orange, got {hi:?}");
        // red minus blue climbs with the height, column by column
        let warmth: Vec<i32> = cols.iter().map(|&x| px(&img, x)[0] - px(&img, x)[2]).collect();
        assert!(warmth.windows(2).all(|p| p[1] > p[0] + 10), "{what}: hue follows the ramp, red-blue {warmth:?}");
    }
    // a material colour multiplies the vertex colours (glTF COLOR_0 x baseColorFactor): a pure
    // red material keeps the orange peaks red and darkens the blue lowland
    let red = render_rgb(&[&vcolor_slope(Some([1.0, 0.0, 0.0, 1.0]))], &o).unwrap();
    let (lo, hi) = (px(&red, cols[0]), px(&red, cols[3]));
    assert!(hi[0] > hi[1] + 60 && hi[0] > hi[2] + 60, "red peaks {hi:?}");
    assert!(lo.iter().sum::<i32>() + 100 < hi.iter().sum::<i32>(), "dark lowland {lo:?} vs peaks {hi:?}");
}
