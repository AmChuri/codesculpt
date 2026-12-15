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
