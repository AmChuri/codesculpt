//! Upstream Sculta issue #767: `gear(20, m=0.1, h=0.3) | shell(t)` failed with "shell thickness
//! exceeds wall or notch width" for t of about 0.074 to 0.088 while 0.072 and 0.090 worked. The
//! inward offsets of a tooth's two flanks cross at its neck (narrower than `2 * t`) before any
//! single edge inverts; the self-crossing offset was rejected. Now the main loop is kept and the
//! tooth tips stay solid, so the error, when it comes, holds for every thicker wall too.

use codesculpt_core::invariants::MeshInvariants;
use codesculpt_core::ops::shell_solid;
use codesculpt_core::primitives::make_gear;

fn closed(inv: &MeshInvariants) -> bool {
    inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0 && inv.boundary_edges == 0
}

#[test]
fn issue_767_gear_shell_band_succeeds() {
    for (z, m, h, band) in [
        (20_usize, 0.1, 0.3, [0.072, 0.074, 0.078, 0.080, 0.082, 0.086, 0.088, 0.090]),
        (8, 0.1, 0.5, [0.087, 0.089, 0.091, 0.093, 0.095, 0.097, 0.099, 0.101]),
        (12, 0.1, 0.5, [0.093, 0.095, 0.097, 0.099, 0.101, 0.103, 0.105, 0.107]),
    ] {
        let g = make_gear(z, m, h, 20.0, 0.0, 1).unwrap();
        let solid = MeshInvariants::compute(&g).volume;
        for open in [true, false] {
            let mut prev = 0.0;
            for t in band {
                let s = shell_solid(&g, t, open, 2)
                    .unwrap_or_else(|e| panic!("gear({z}, m={m}) | shell({t}, open_top={open}): {e}"));
                let inv = MeshInvariants::compute(&s);
                assert!(closed(&inv), "gear({z}) | shell({t}, open_top={open}) is not closed");
                assert!(inv.volume > prev && inv.volume < solid, "gear({z}) | shell({t}): vol {}", inv.volume);
                prev = inv.volume;
            }
        }
    }
}

/// Sweep thicknesses on small and large gears: the walls only thicken with `t`, so once the
/// shell is refused for the notch width it must stay refused, and every accepted one is closed.
#[test]
fn gear_shell_notch_check_is_monotonic() {
    for (z, m) in [(6_usize, 0.05), (8, 0.1), (12, 0.1), (20, 0.1), (33, 0.2), (60, 0.1)] {
        let g = make_gear(z, m, 3.0 * m, 20.0, 0.0, 1).unwrap();
        for open in [true, false] {
            let mut refused_at: Option<f64> = None;
            let mut prev = 0.0;
            for k in 1..=45 {
                let t = m * 0.04 * k as f64;
                match shell_solid(&g, t, open, 2) {
                    Ok(s) => {
                        assert!(
                            refused_at.is_none(),
                            "gear({z}, m={m}) | shell({t:.4}, open_top={open}) works after shell({:.4}) was refused",
                            refused_at.unwrap_or_default()
                        );
                        let inv = MeshInvariants::compute(&s);
                        assert!(closed(&inv), "gear({z}, m={m}) | shell({t:.4}, open_top={open}) is not closed");
                        assert!(inv.volume >= prev, "gear({z}, m={m}) | shell({t:.4}): wall volume shrank");
                        prev = inv.volume;
                    }
                    Err(e) if e.contains("notch width") || e.contains("exceeds part") => {
                        refused_at.get_or_insert(t);
                    }
                    Err(e) => panic!("gear({z}, m={m}) | shell({t:.4}, open_top={open}): {e}"),
                }
            }
        }
    }
}
