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

