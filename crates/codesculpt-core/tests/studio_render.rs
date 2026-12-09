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
