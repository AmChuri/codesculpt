//! `expect(part, key=value, ...)`: requirements measured in the same run, one line per result.
use codesculpt_core::Scene;
use codesculpt_lang::{eval_script, eval_script_opts, spec_topic, Dialect, EvalOptions, ExpectReport, LangError, SPEC_PIPE};
use std::time::{Duration, Instant};

fn run_opts(scene: &mut Scene, src: &str, opts: &EvalOptions) -> Result<(String, ExpectReport), LangError> {
    eval_script_opts(scene, Dialect::Pipe, src, opts).map(|(obs, r)| (obs.text, r))
}

fn report(src: &str) -> ExpectReport {
    let mut s = Scene::new();
    s.strict_manifold = true;
    run_opts(&mut s, src, &EvalOptions::default()).unwrap_or_else(|e| panic!("{e}\n---\n{src}")).1
}

/// The text of the one check `src` ends with, and whether it passed.
fn last(src: &str) -> (bool, String) {
    let r = report(src);
    let c = r.checks.last().expect("a check");
    (c.ok, c.text.clone())
}

fn pass(src: &str, text: &str) {
    assert_eq!(last(src), (true, text.to_string()), "\n{src}");
}

fn fail(src: &str, text: &str) {
    assert_eq!(last(src), (false, text.to_string()), "\n{src}");
}

fn err(src: &str) -> String {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, src).expect_err("expected an error")
}

const MM: &str = "units(\"mm\")\n";

fn mm(body: &str) -> String {
    format!("{MM}{body}")
}

#[test]
fn size_min_size_and_max_size() {
    let b = "b = box(80, 60, 40, z0=0)\n";
    pass(&mm(&format!("{b}expect(b, size=(80, 60, 40))")), "b size 80 x 60 x 40");
    pass(&mm(&format!("{b}expect(b, size=(80.05, 60, 40))")), "b size 80 x 60 x 40");
    fail(&mm(&format!("{b}expect(b, size=(80, 60, 42))")), "b size 80 x 60 x 40, want 80 x 60 x 42 ±0.1: z 2 under");
    fail(
        &mm(&format!("{b}expect(b, size=(79, 60, 40), tol=0.5)")),
        "b size 80 x 60 x 40, want 79 x 60 x 40 ±0.5: x 1 over",
    );
    pass(&mm(&format!("{b}expect(b, min_size=(80, 10, 10))")), "b min size 80 x 60 x 40");
    fail(&mm(&format!("{b}expect(b, min_size=(90, 10, 10))")), "b size 80 x 60 x 40, want at least 90 x 10 x 10: x 10 under");
    pass(&mm(&format!("{b}expect(b, max_size=(256, 256, 256))")), "b max size 80 x 60 x 40");
    fail(&mm(&format!("{b}expect(b, max_size=(256, 50, 256))")), "b size 80 x 60 x 40, want at most 256 x 50 x 256: y 10 over");
}

const LIDBOX: &str = "base, lid = lidbox(80, 60, 40, fit=\"slip\", print=false)\n";

#[test]
fn fits_with_each_clearance_form() {
    pass(&mm(&format!("{LIDBOX}expect(lid, fits=base, clearance=\"slip\")")), "lid fits base: clearance 0.25 per side");
    pass(&mm(&format!("{LIDBOX}expect(lid, fits=base, clearance=0.25)")), "lid fits base: clearance 0.25 per side");
    pass(&mm(&format!("{LIDBOX}expect(lid, fits=base, clearance=(0.2, 0.3))")), "lid fits base: clearance 0.25 per side");
    // without clearance= anything from fit("press") to fit("loose") fits
    pass(&mm(&format!("{LIDBOX}expect(lid, fits=base)")), "lid fits base: clearance 0.25 per side");
    fail(
        &mm(&format!("{LIDBOX}expect(lid, fits=base, clearance=0.4)")),
        "lid fits base: clearance 0.25 per side, want 0.4±0.05; too tight: make lid 0.3 smaller across (0.15 per side)",
    );
    fail(
        &mm(&format!("{LIDBOX}expect(lid, fits=base, clearance=\"snug\")")),
        "lid fits base: clearance 0.25 per side, want 0.15±0.05 (fit(\"snug\")); too loose: make lid 0.2 bigger across (0.1 per side)",
    );
    // the outer part named first: the fix is on its opening
    fail(
        &mm(&format!("{LIDBOX}expect(base, fits=lid, clearance=(0.3, 0.5))")),
        "base fits lid: clearance 0.25 per side, want 0.3..0.5; too tight: make the opening in base 0.3 bigger (0.15 per side)",
    );
}

#[test]
fn fits_reports_interference_apart_parts_and_collisions_along_the_axis() {
    let plate = "plate = box(20, 20, 10, z0=0) | cut(cyl(3.15, 8, z0=2, segs=48))\n";
    // faceted 48-gons: 0.15 * cos(180/48 deg) = 0.1497 per side
    pass(&mm(&format!("{plate}pin = cyl(3, 7, z0=2.5, segs=48)\nexpect(pin, fits=plate, clearance=\"hole\")")), "pin fits plate: clearance 0.15 per side");
    fail(
        &mm(&format!("{plate}fat = cyl(3.5, 6, z0=3, segs=48)\nexpect(fat, fits=plate, clearance=\"hole\")")),
        "fat fits plate: overlaps by 0.35 per side, want 0.15±0.05 (fit(\"hole\")); too tight: make fat 1 smaller across (0.5 per side)",
    );
    fail(
        &mm(&format!("{plate}pin = cyl(3, 10, z0=0, segs=48)\nexpect(pin, fits=plate, clearance=\"hole\")")),
        "pin fits plate: runs into solid plate below z=2 (clearance 0.15 per side elsewhere); shorten pin or make the hole reach z=0",
    );
    let laid_out = "base, lid = lidbox(80, 60, 40, fit=\"slip\")\n";
    fail(
        &mm(&format!("{laid_out}expect(lid, fits=base)")),
        "lid fits base: the parts are 6 apart, not fitted together; check the fit with lid in place (before moving it to print)",
    );
    fail(
        &mm(&format!("{LIDBOX}up = lid | move(0, 0, 100)\nexpect(up, fits=base)")),
        "up fits base: they share no height along z; check the fit with up in place (before moving it to print), or set axis=",
    );
    // a pin lying along x fits a hole along x
    let side = "blk = box(10, 20, 20, z0=0) | cut(cyl(3.25, 30, axis=x, segs=48, at=(0, 0, 10)))\n\
                rod = cyl(3, 6, axis=x, segs=48, at=(0, 0, 10))\n";
    pass(&mm(&format!("{side}expect(rod, fits=blk, clearance=\"slip\", axis=x)")), "rod fits blk: clearance 0.25 per side");
}

#[test]
fn checked_where_written_on_the_parts_as_they_are_then() {
    let src = mm(&format!(
        "{LIDBOX}expect(lid, fits=base, clearance=\"slip\")\nlid = lid | move(90, 0, -36)\nexpect(lid, on_bed=true)\nexpect(lid, fits=base)"
    ));
    let r = report(&src);
    assert_eq!(r.checks.iter().map(|c| c.ok).collect::<Vec<_>>(), vec![true, true, false], "{:?}", r.checks);
    assert_eq!(r.checks.iter().map(|c| c.line).collect::<Vec<_>>(), vec![3, 5, 6]);
}

#[test]
fn touches_and_no_overlap() {
    let parts = "a = box(10, 10, 10, z0=0)\non_a = box(4, 4, 4, z0=10)\nsunk = box(4, 4, 4, z0=8)\nfar = box(4, 4, 4, at=(20, 0, 2))\n";
    pass(&mm(&format!("{parts}expect(on_a, touches=a)")), "on_a touches a");
    pass(&mm(&format!("{parts}expect(on_a, no_overlap=a)")), "on_a does not overlap a");
    pass(&mm(&format!("{parts}expect(sunk, touches=a)")), "sunk touches a");
    fail(&mm(&format!("{parts}expect(far, touches=a)")), "far does not touch a: gap 13; move far by (-13, 0, 0)");
    fail(
        &mm(&format!("{parts}expect(sunk, no_overlap=a)")),
        "sunk overlaps a; separate them, e.g. move sunk by (0, 0, 2) (the smallest box overlap)",
    );
}

#[test]
fn min_wall_volume_mass() {
    let b = "b = box(30, 30, 4, z0=0)\nc = box(10, 10, 10, z0=0)\n";
    pass(&mm(&format!("{b}expect(b, min_wall=3)")), "b wall 4 (thinnest 1%)");
    fail(&mm(&format!("{b}expect(b, min_wall=5)")), "b wall 4 (thinnest 1%, median 30), want >= 5; thicken it by 1");
    pass(&mm(&format!("{b}expect(c, volume=1000)")), "c volume 1000");
    pass(&mm(&format!("{b}expect(c, volume=(900, 1100))")), "c volume 1000");
    fail(&mm(&format!("{b}expect(c, volume=(1, 900))")), "c volume 1000, want 1..900");
    pass(&mm(&format!("{b}expect(c, mass=(1, 2))")), "c mass 1.24 g (solid at 1.24 g/cm3)");
    fail(&mm(&format!("{b}expect(c, mass=5, density=1)")), "c mass 1 g (solid at 1 g/cm3), want 5±0.05 g");
}

#[test]
fn watertight_and_bodies() {
    pass(&mm("c = box(10, 10, 10)\nexpect(c, watertight=true)"), "c watertight=true");
    // an open shell, kept by a non-strict scene
    let mut s = Scene::new();
    s.strict_manifold = false;
    let src = "o = polyhedron(points=[(0,0,0), (1,0,0), (0,1,0), (0,0,1)], faces=[(0,1,2), (0,1,3), (0,2,3)])\nexpect(o, watertight=true)";
    let (_, r) = run_opts(&mut s, src, &EvalOptions::default()).unwrap();
    assert_eq!(r.checks[0].text, "o is not a closed solid (WT=false B=3 NM=0); fix the boolean that opened it or add | repair()");
    assert!(!r.checks[0].ok);

    let two = "two = box(1, 1, 1, z0=0) | add(box(1, 1, 1, at=(5, 0, 0.5)))\n";
    fail(
        &mm(&format!("{two}expect(two, bodies=1)")),
        "two has 2 separate bodies, want 1; join them (overlap them and add/union) or make them separate parts",
    );
    pass(&mm(&format!("{two}expect(two, bodies=2)")), "two bodies 2");
    // a sealed cavity is part of the body around it
    pass(&mm("h = box(4, 4, 4) | cut(box(2, 2, 2))\nexpect(h, bodies=1)"), "h bodies 1");
}

#[test]
fn on_bed_and_centered() {
    pass(&mm("b = box(10, 10, 4, z0=0)\nexpect(b, on_bed=true)"), "b on the bed");
    fail(&mm("b = box(10, 10, 4, z0=2)\nexpect(b, on_bed=true)"), "b bottom at z=2, want 0; add | align_z0() (or | lay_flat())");
    pass(&mm("b = box(10, 10, 4, z0=2)\nexpect(b, on_bed=false)"), "b bottom at z=2");
    pass(&mm("b = box(10, 10, 4)\nexpect(b, centered=true)"), "b centred on x, y");
    fail(&mm("b = box(10, 10, 4, at=(3, -1, 0))\nexpect(b, centered=true)"), "b centre at (3, -1), want (0, 0); add | move(-3, 1, 0)");
}

#[test]
fn holes_and_hole() {
    let plate = "plate = box(60, 40, 5, z0=0) | cut(cyl(1.5, 20, segs=32, at=[(-20, 0, 0), (20, 0, 0), (0, 10, 0)]))\n";
    pass(&mm(&format!("{plate}expect(plate, holes=3)")), "plate holes 3 (d3 x3)");
    pass(&mm(&format!("{plate}expect(plate, holes=3, hole=3)")), "plate holes 3 (d3 x3)");
    pass(&mm(&format!("{plate}expect(plate, hole=3)")), "plate holes 3 (d3 x3)");
    fail(&mm(&format!("{plate}expect(plate, holes=4)")), "plate has 3 round holes (d3 x3), want 4");
    fail(
        &mm(&format!("{plate}expect(plate, hole=3.2)")),
        "plate has 3 round holes (d3 x3), want a d3.2±0.1 hole; make the d3 holes 0.2 wider",
    );
    fail(
        &mm(&format!("{plate}expect(plate, holes=3, hole=3.4)")),
        "plate has 3 round holes (d3 x3), want 3 x d3.4±0.1; make the d3 holes 0.4 wider",
    );
}

fn fake_print_check(scene: &Scene, spec: &str) -> Result<(bool, String), String> {
    let parts = scene.part_names().join("+");
    Ok((spec != "bad", format!("PRINT {spec}: {parts}")))
}

#[test]
fn printable_runs_the_print_checker_or_is_skipped() {
    let src = mm("a = box(10, 10, 4, z0=0)\nb = box(5, 5, 5, at=(20, 0, 2.5))\nexpect(b, printable=\"a1\")\nexpect(printable=\"bad\")");
    // no checker (WASM, codesculpt-server): reported as skipped, not counted
    let r = report(&src);
    assert_eq!(
        r.lines(),
        vec![
            "EXPECT: 0/0 ok, 2 skipped",
            "EXPECT SKIP line 4: b printable: the print check is not in this build (use the codesculpt CLI or codesculpt-mcp)",
            "EXPECT SKIP line 5: plate printable: the print check is not in this build (use the codesculpt CLI or codesculpt-mcp)",
        ]
    );
    assert!(r.all_ok());
    // with a checker: the part alone, or the whole plate
    let opts = EvalOptions { print_check: Some(fake_print_check), ..EvalOptions::default() };
    let (text, r) = run_opts(&mut Scene::new(), &src, &opts).unwrap();
    assert_eq!(r.checks[0].text, "b printable a1: b");
    assert!(r.checks[0].ok);
    assert_eq!(r.checks[1].text, "plate printable bad: a+b");
    assert!(text.ends_with("\nEXPECT: 1/2 ok\nEXPECT FAIL line 5: plate printable bad: a+b"), "{text}");
}

#[test]
fn summary_line_and_failures_in_the_observation() {
    let mut s = Scene::new();
    let src = mm(&format!("{LIDBOX}expect(base, size=(80, 60, 40), on_bed=true)\nexpect(lid, fits=base, clearance=\"slip\")"));
    let (text, r) = run_opts(&mut s, &src, &EvalOptions::default()).unwrap();
    assert_eq!(text.lines().last(), Some("EXPECT: 3/3 ok"), "{text}");
    assert_eq!(text.matches("EXPECT").count(), 1, "{text}");
    assert_eq!((r.passed(), r.total(), r.failed()), (3, 3, 0));

    let src = mm(&format!("{LIDBOX}expect(base, size=(80, 60, 41), on_bed=true)\nexpect(lid, fits=base, clearance=\"slip\")"));
    let (text, _) = run_opts(&mut Scene::new(), &src, &EvalOptions::default()).unwrap();
    assert!(
        text.ends_with("\nEXPECT: 2/3 ok\nEXPECT FAIL line 3: base size 80 x 60 x 40, want 80 x 60 x 41 ±0.1: z 1 under"),
        "{text}"
    );
}

#[test]
fn expect_returns_whether_its_checks_passed() {
    let src = mm("b = box(10, 10, 4, z0=0)\nok = expect(b, on_bed=true)\nassert ok\nassert not expect(b, centered=false)");
    assert!(report(&src).checks.len() == 2);
    let e = err(&mm("b = box(10, 10, 4, z0=1)\nassert expect(b, on_bed=true), \"on the bed\""));
    assert!(e.starts_with("line 3: assert failed: on the bed"), "{e}");
}

#[test]
fn unknown_and_malformed_keys_are_errors_that_say_what_is_valid() {
    let e = err(&mm("a = box(1, 1, 1)\nb = box(1, 1, 1)\nexpect(a, fit=b)"));
    assert_eq!(
        e,
        "line 4: expect(): unknown keyword argument 'fit' — did you mean 'fits'? (valid: size, min_size, max_size, tol, fits, clearance, axis, \
         touches, no_overlap, min_wall, volume, mass, density, watertight, bodies, on_bed, centered, holes, hole, printable); \
         fix: expect(a, fits=b)"
    );
    let cases = [
        ("a = box(1, 1, 1)\nexpect(a)", "line 3: expect(): needs a check, e.g. expect(lid, fits=box, clearance=\"slip\")"),
        ("a = box(1, 1, 1)\nexpect(a, clearance=0.2)", "line 3: expect(): clearance= goes with fits="),
        ("a = box(1, 1, 1)\nexpect(a, mass=3, density=1)\nexpect(a, density=1)", "line 4: expect(): density= goes with mass="),
        ("a = box(1, 1, 1)\nexpect(a, min_wall=1, tol=0.2)", "line 3: expect(): tol= sets the tolerance of size="),
        ("a = box(1, 1, 1)\nexpect([a, a], on_bed=true)", "line 3: expect(): takes one part, not a list"),
        ("expect(3, on_bed=true)", "line 2: expect(): the first argument must be a part"),
        ("a = box(1, 1, 1)\nexpect(a, a, on_bed=true)", "line 3: expect(): takes at most 1"),
        ("a = box(1, 1, 1)\nexpect(a, size=(1, 1))", "line 3: expect(): size= expects (x, y, z)"),
        ("a = box(1, 1, 1)\nexpect(a, on_bed=1)", "line 3: expect(): on_bed= expects true or false"),
        ("a = box(1, 1, 1)\nexpect(a, fits=3)", "line 3: expect(): fits= expects a part"),
        ("a = box(1, 1, 1)\nexpect(a, fits=a, clearance=\"tight-ish\")", "line 3: expect(): clearance=: fit: unknown kind 'tight-ish'"),
        ("a = box(1, 1, 1)\nexpect(a, fits=a, axis=\"w\")", "line 3: expect(): axis= expects x, y or z"),
        ("a = box(1, 1, 1)\nexpect(a, volume=(5, 1))", "line 3: expect(): volume=(5, 1): the low end is above the high end"),
        ("a = box(1, 1, 1)\nexpect(a, holes=1.5)", "line 3: expect(): holes= expects a whole number"),
        ("a = box(1, 1, 1)\nexpect(a, printable=false)", "line 3: expect(): printable= expects a printer"),
        ("expect(on_bed=true)", "line 2: expect(): on_bed= needs a part first"),
    ];
    for (body, want) in cases {
        let e = err(&mm(body));
        assert!(e.starts_with(want), "{body}\n got: {e}\nwant: {want}");
        assert!(!e.contains("; fix:"), "an expect() error gets no one-line repair: {e}");
    }
}

#[test]
fn strict_expect_fails_the_run_and_rolls_it_back() {
    let mut s = Scene::new();
    s.strict_manifold = true;
    eval_script(&mut s, Dialect::Pipe, "units(\"mm\")\nkeep = box(5, 5, 5)").unwrap();
    let strict = EvalOptions { strict_expect: true, ..EvalOptions::default() };
    let src = format!("{LIDBOX}expect(lid, fits=base, clearance=\"slip\")\nexpect(base, size=(80, 60, 41))");
    let e = run_opts(&mut s, &src, &strict).expect_err("a failed expect fails a strict run");
    assert!(e.is_expect_failure() && !e.is_invariant_violation());
    assert_eq!(
        e.to_string(),
        "expect: 1 of 2 checks failed (strict: script rolled back)\n\
         EXPECT FAIL line 3: base size 80 x 60 x 40, want 80 x 60 x 41 ±0.1: z 1 under"
    );
    assert_eq!(s.part_names(), vec!["keep".to_string()], "rolled back");
    // passing expects change nothing in a strict run
    let src = format!("{LIDBOX}expect(lid, fits=base, clearance=\"slip\")");
    let (text, r) = run_opts(&mut s, &src, &strict).unwrap();
    assert!(r.all_ok() && text.ends_with("\nEXPECT: 1/1 ok"));
    assert_eq!(s.part_names().len(), 3);
}

/// Example scripts with their `expect()` lines, and the same without them.
fn gallery_with_expects() -> Vec<(String, String)> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/gallery/");
    let mut out = Vec::new();
    for f in ["gadgets/earbud-case", "mechanical/bracket-assembly", "toys/spinning-top", "workshop/hex-bit-holder"] {
        let src = std::fs::read_to_string(format!("{root}{f}.sculpt")).expect("gallery script");
        assert!(src.contains("expect("), "{f} documents its intent with expect()");
        out.push((f.to_string(), src));
    }
    out
}

fn strip_expects(src: &str) -> String {
    src.lines().filter(|l| !l.starts_with("expect(")).map(|l| format!("{l}\n")).collect()
}

fn without_timing(text: &str) -> String {
    let mut out = text.to_string();
    if let (Some(a), Some(b)) = (out.find(" ["), out.find("ms]")) {
        out.replace_range(a..b + 3, "");
    }
    out
}

#[test]
fn gallery_expects_pass_and_change_nothing_else() {
    let all = EvalOptions { strict_expect: true, print_check: Some(fake_print_check), ..EvalOptions::default() };
    for (name, src) in gallery_with_expects() {
        let mut s = Scene::new();
        s.strict_manifold = true;
        let (with, r) = run_opts(&mut s, &src, &all).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(r.all_ok() && !r.is_empty(), "{name}: {:?}", r.checks);
        let mut s2 = Scene::new();
        s2.strict_manifold = true;
        let (without, r2) = run_opts(&mut s2, &strip_expects(&src), &EvalOptions::default()).unwrap();
        assert!(r2.is_empty() && !without.contains("EXPECT"), "{name}");
        // the same observation, plus the EXPECT line
        assert_eq!(without_timing(&with), format!("{}\n{}", without_timing(&without), r.text()), "{name}");
        assert_eq!(s.part_names(), s2.part_names(), "{name}");
    }
}

#[test]
fn scripts_without_expect_give_the_same_output_under_every_option() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/");
    let strict_all = EvalOptions { strict_expect: true, print_check: Some(fake_print_check), ..EvalOptions::default() };
    for f in ["maker/shelf.sculpt", "playground/bracket.sculpt", "playground/magnetbox.sculpt", "print-check/peg-fit.sculpt"] {
        let src = std::fs::read_to_string(format!("{root}{f}")).unwrap();
        assert!(!src.contains("expect("), "{f}");
        let mut a = Scene::new();
        a.strict_manifold = true;
        let plain = eval_script(&mut a, Dialect::Pipe, &src).unwrap().text;
        let mut b = Scene::new();
        b.strict_manifold = true;
        let (opts_text, r) = run_opts(&mut b, &src, &strict_all).unwrap();
        assert!(r.is_empty(), "{f}");
        assert!(!plain.contains("EXPECT"), "{f}");
        assert_eq!(without_timing(&plain), without_timing(&opts_text), "{f}");
    }
}

#[test]
fn ten_expects_cost_a_small_multiple_of_the_script() {
    let body = mm(
        "plate = box(60, 40, 5, z0=0) | cut(cyl(1.6, 20, segs=32, at=[(-20, 0, 0), (20, 0, 0)])) | fillet(vertical, 3)\n\
         base, lid = lidbox(80, 60, 40, fit=\"slip\", print=false)\n\
         pin = cyl(1.45, 12, segs=32, at=(-20, 0, 0), z0=-3)\n",
    );
    let checks = "expect(plate, size=(60, 40, 5), on_bed=true)\nexpect(plate, holes=2, hole=3.2)\nexpect(plate, min_wall=4)\n\
                  expect(lid, fits=base, clearance=\"slip\")\nexpect(pin, fits=plate, clearance=\"hole\")\n\
                  expect(lid, touches=base, no_overlap=base)\nexpect(base, bodies=1, volume=(29000, 31000))\n";
    let with = format!("{body}{checks}");
    assert_eq!(report(&with).total(), 10);
    let time = |src: &str| {
        (0..3)
            .map(|_| {
                let mut s = Scene::new();
                s.strict_manifold = true;
                let t = Instant::now();
                eval_script(&mut s, Dialect::Pipe, src).unwrap();
                t.elapsed()
            })
            .min()
            .unwrap()
    };
    let (plain, checked) = (time(&body), time(&with));
    // a loaded machine stretches both; the margin keeps the test about the multiple
    assert!(checked <= plain * 4 + Duration::from_millis(60), "script {plain:?}, with 10 checks {checked:?}");
}

#[test]
fn spec_has_one_expect_line_and_a_topic() {
    let lines: Vec<&str> = SPEC_PIPE.lines().filter(|l| l.contains("expect(")).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("Check: expect(lid, fits=base, clearance=\"slip\")"), "{}", lines[0]);
    assert!(lines[0].contains("FAIL+fix"), "{}", lines[0]);
    assert!(SPEC_PIPE.contains(" expect params anim"), "the Topics line names the expect topic");
    let topic = spec_topic("expect").unwrap();
    for key in codesculpt_lang::expect::EXPECT_KEYS {
        assert!(topic.contains(&format!("{key}=")), "topic expect lacks {key}=");
    }
}
