//! A scene without camera(), light() or world() renders exactly as before scene lights existed:
//! the hashes below were taken from the renderers before the stage was added. They pin the
//! bytes of one platform's libm (`powf`, `atan2`), so the check runs on Apple silicon only; the
//! portable checks in `scene_stage.rs` compare the scene path with the plain renderers instead.

#![cfg_attr(
    not(all(target_os = "macos", target_arch = "aarch64")),
    allow(dead_code, unused_imports, reason = "the hashes are checked on Apple silicon only")
)]

use codesculpt_core::math::Vec3;
use codesculpt_core::primitives::{make_box, make_cylinder};
use codesculpt_core::studio::{render_rgb, Backdrop, StudioOpts};

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn parts() -> codesculpt_core::mesh::PolyMesh {
    let mut b = make_box(40.0, 30.0, 6.0, 1);
    b.translate(Vec3::new(0.0, 0.0, 3.0));
    let mut c = make_cylinder(8.0, 14.0, 32, 2);
    c.translate(Vec3::new(4.0, 2.0, 13.0));
    b.append_mesh(&c);
    b
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn default_studio_and_raster_bytes_are_unchanged() {
    let m = parts();
    let light = StudioOpts { width: 96, height: 72, spp: 6, ..Default::default() };
    let dark = StudioOpts { backdrop: Backdrop::Dark, view: "front".into(), ..light };
    let got = [
        fnv(&render_rgb(&[&m], &light).unwrap()),
        fnv(&render_rgb(&[&m], &dark).unwrap()),
        fnv(&codesculpt_core::render::render_view_png_bytes(&m, 160, "quad").unwrap()),
        fnv(&codesculpt_core::render::render_view_png_bytes(&m, 160, "iso").unwrap()),
    ];
    assert_eq!(got, EXPECTED, "default renders changed");
}

const EXPECTED: [u64; 4] = [0xe860_6a51_0384_186e, 0xa7bc_8e18_19cd_08d4, 0xcb15_8f91_94dc_ad86, 0xc6af_e64d_6705_a8f4];
