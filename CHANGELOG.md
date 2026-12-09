# Changelog

## Unreleased

- Forked from Sculta 0.4.6 and renamed to CodeSculpt: `codesculpt` / `codesculpt-mcp` binaries,
  `codesculpt` npm package, `.sculpt` script files, `CODESCULPT_*` environment variables,
  `CodeSculpt-Pipe` language. See [NOTICE.md](NOTICE.md).
- New `outline("file.svg", z0, z1, width=, height=, scale=, center=true, tol=)`: extrude the
  filled shapes of an SVG (paths with curves and arcs, polygons, rects, circles, ellipses,
  transforms). Holes from winding or nesting, overlapping shapes unioned. Works for traced
  outlines and for shaped text in any script exported as SVG.
- New `heightmap("img.png", width=|height=, depth=1, base=1, invert=false, res=200, smooth=0, center=true)`:
  a watertight relief solid from a picture (bright = high, flat bottom). Built-in dependency-free
  PNG (8/16-bit gray, RGB, RGBA, palette) and PGM/PPM readers.
- Merged from open upstream Sculta pull requests (authors kept on each commit):
  #377 exact booleans for solids touching at an edge or vertex (wrong-nebula),
  #371 quantized glTF positions in the print pre-check (heojunfo),
  #336 reject silent no-op arguments, `len`/`sum`, BOM stripping (lesterppo),
  #313 remesh/bisect keeps open boundaries, #314 decimate keeps closed cavities,
  #315 glTF triangle strips, #320 retry a failed cut in a reflected frame, #321 gear hub caps,
  #322 multi-segment box bevels, #51 full-precision OBJ/3MF coordinates (ShuaixinHuang),
  #208 clearer STL face-budget error (cykaan), #237 hollow bowl `revolve()` (Sinfinal),
  #263 `text3d` punctuation (Tom Myers), #303 `--max-faces` (Rafael Braz),
  #136 repeated `--out`/`--render`/`--draw` is an error (Faris Basha TM).
  Already fixed upstream, not needed: #202, #203, #283, #316, #147.
- Also merged: #366 failed scripts end with a verified corrected line (`fix: ...`) (wrong-nebula),
  #21 rounded seams on booleans, `add/cut/intersect(..., fillet=r)` (Lutz Paelike),
  #348 local wall-thickness lint and `--min-wall`, #356 section/wire/scale preview modes (TryWorld),
  #353 printer profiles from JSON and the Bambu Lab A2L (deep3390),
  #164 browser GLB preview page with WASD navigation (Evgeny Yurchenko).
  Too far behind current code to port (to rebuild where useful): #218, #209, #216, #41, #16, #18, #19, #160, #162.

