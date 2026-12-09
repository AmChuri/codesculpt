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
