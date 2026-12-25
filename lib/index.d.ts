export type WasmSource =
  | WebAssembly.Module
  | WebAssembly.Instance
  | CodeSculptEngine
  | ArrayBuffer
  | ArrayBufferView
  | Response
  | URL
  | string
  | Promise<
      | WebAssembly.Module
      | WebAssembly.Instance
      | CodeSculptEngine
      | ArrayBuffer
      | ArrayBufferView
      | Response
      | URL
      | string
    >;

export type CodeSculptDialect = "pipe" | "codesculpt-pipe" | "a" | "default" | "compact" | "dsl" | "codesculpt-dsl" | "b";
export type CodeSculptUnit = "m" | "cm" | "mm" | "um" | "in" | "ft";
/** `html` = self-contained viewer page, `bambu.3mf` = Bambu Studio project, `studio.png` = path-traced still. */
export type CodeSculptExportFormat =
  | "glb" | "step" | "stp" | "3mf" | "stl" | "obj" | "svg" | "png" | "html" | "htm" | "bambu.3mf" | "studio.png"
  | "ply" | "off" | "amf" | "x3d" | "dae" | "usda" | "usdz";
export type CodeSculptView = "quad" | "front" | "back" | "right" | "left" | "top" | "iso" | "camera";
export type CodeSculptRenderView = CodeSculptView;

export interface CodeSculptSyncStatus {
  rev: number;
  stale_render: boolean;
  stale_export: boolean;
  parts: number;
  last_part: string | null;
  text: string;
  consumed_helpers?: string[];
}

export interface CodeSculptLintFinding {
  severity: "warn" | "info";
  code: string;
  part: string;
  message: string;
}

export interface CodeSculptPartContact {
  a: string;
  b: string;
  kind: "Intersecting" | "FlushContact" | "NearGap" | "Disjoint";
  min_distance: number;
}

export interface CodeSculptLintReport {
  clean: boolean;
  findings: CodeSculptLintFinding[];
  contacts: CodeSculptPartContact[];
  text: string;
  critique: string | null;
}

export interface CodeSculptInvariants {
  verts: number;
  edges: number;
  faces: number;
  tris: number;
  watertight: boolean;
  non_manifold_edges: number;
  boundary_edges: number;
  euler: number;
  genus: number;
  consistent_winding: boolean;
  degenerate_faces: number;
  nan_verts: number;
  components: number;
  signed_volume: number;
  volume: number;
  surface_area: number;
  bbox_min: [number, number, number];
  bbox_max: [number, number, number];
  size: [number, number, number];
  tags: Record<string, number>;
}

export interface CodeSculptPlanarRegion {
  orientation: string;
  normal: [number, number, number];
  offset: number;
  area: number;
  centroid: [number, number, number];
  bbox_min: [number, number, number];
  bbox_max: [number, number, number];
  span: [number, number, number];
  face_count: number;
}

export interface CodeSculptCylindricalFeature {
  kind: "bore" | "boss" | string;
  axis_label: string;
  axis: [number, number, number];
  center: [number, number, number];
  radius: number;
  diameter: number;
  height: number;
  arc_deg: number;
  face_count: number;
}

export interface CodeSculptWallThickness {
  min: number;
  median: number;
  samples: number;
}

export interface CodeSculptMeshFeatures {
  bbox_min: [number, number, number];
  bbox_max: [number, number, number];
  size: [number, number, number];
  center: [number, number, number];
  surface_area: number;
  symmetry: [boolean, boolean, boolean];
  wall_thickness: CodeSculptWallThickness | null;
  planes: CodeSculptPlanarRegion[];
  cylinders: CodeSculptCylindricalFeature[];
  /** Set when the plane and cylinder search was left out on a mesh over 300,000 faces. */
  skipped?: string;
}

export interface CodeSculptFeaturesResult {
  part: string;
  unit: CodeSculptUnit | string;
  text: string;
  features: CodeSculptMeshFeatures;
}

/** Report of `session.inspectAsset(...)`, the same fields as native `codesculpt inspect --json`. */
export interface CodeSculptFileInspection {
  ok: boolean;
  elapsed_ms: number;
  /** File name without extension. */
  part: string;
  unit: CodeSculptUnit | string;
  invariants: CodeSculptInvariants;
  features: CodeSculptMeshFeatures;
  text: string;
  /** Slicer plates read from a multi-plate `.3mf` (laid left to right). */
  plates?: number;
  /** One entry per node of a multi-node `.glb`. */
  parts?: { name: string; invariants: CodeSculptInvariants }[];
}

/** Report of `session.convertAsset(...)`, as native `codesculpt convert` prints it. */
export interface CodeSculptConvertReport {
  ok: boolean;
  /** `OK convert 'in' -> 'out' (unit, N parts)`, a line per part, then any NOTE lines. */
  text: string;
  /** Output unit. */
  unit: CodeSculptUnit | string;
  parts: { name: string; invariants: CodeSculptInvariants }[];
  notes: string[];
  /** Output format, from the output name: `glb`, `ply`, `usdz`, `bambu.3mf`, ... */
  format: string;
}

/** A value of a script parameter: number, switch or text. */
export type CodeSculptParamValue = number | boolean | string;

/** One `param()` a script declared, as the eval ran it. */
export interface CodeSculptParam {
  name: string;
  /** The value used: the default, or the override (numbers held inside `min..max`). */
  value: CodeSculptParamValue;
  /** The script's default, present only when an override changed the value. */
  default?: CodeSculptParamValue;
  min?: number;
  max?: number;
  step?: number;
  /** A menu of values (numbers or strings). */
  choices?: CodeSculptParamValue[];
  label?: string;
  group?: string;
}

export interface CodeSculptObservation {
  ok: boolean;
  elapsed_ms: number;
  parts: Record<string, CodeSculptInvariants>;
  diff: string;
  warnings: string[];
  text: string;
  /** The `param()`s this eval declared, in order (absent when none). */
  params?: CodeSculptParam[];
}

export interface LoadCodeSculptOptions {
  /** Create a fresh WebAssembly.Instance instead of reusing the cached engine. */
  fresh?: boolean;
}

export interface SessionEvalOptions {
  /** Modeling notation: `"pipe"` (default) or `"compact"`. */
  dialect?: CodeSculptDialect;
  /** Roll back automatically if strict manifold/invariant checks fail (default `true`). */
  strict?: boolean;
  /** Model unit (`m|cm|mm|um|in|ft`; defaults to current scene unit / `"m"`). */
  unit?: CodeSculptUnit | string;
  /** Token-lean observations: healthy parts print one short line (like CLI `--terse`). Sticky per session. */
  terse?: boolean;
  /** Values for the script's `param()`s in this eval (like CLI `--set`), e.g. `{ width: 80 }`. */
  params?: Record<string, CodeSculptParamValue>;
}

export interface EvalOptions extends SessionEvalOptions {
  /** Optional WASM module/bytes/Response/URL for edge & browser runtimes. */
  wasm?: WasmSource;
}

export interface ExportOptions extends EvalOptions {
  /** Named part to export (defaults to the last assigned part). */
  part?: string;
  /** Combine/export all named scene parts instead of only the last part (`.glb`, `.png`, `.svg`). */
  scene?: boolean;
  /** Render resolution in pixels for PNG exports (default `512`; `.studio.png`: width, default `900`). */
  size?: number;
  /** Camera view for PNG renders (`quad|front|back|right|left|top|iso|camera`, default `"quad"`; `.studio.png` default `iso`). With a script `camera()`, the default (`quad` for `.png`, `iso` or no view for `.studio.png`) shows that camera; `front|back|right|left|top|iso` still win over it. */
  view?: CodeSculptRenderView | string;
  /** Samples per pixel for `.studio.png` (default `64`; WASM renders on one core). */
  spp?: number;
}

export interface AnimateOptions {
  /** `gif` (default), `y4m`, `studio.gif` or `studio.y4m` (path-traced). */
  format?: "gif" | "y4m" | "studio.gif" | "studio.y4m";
  /** Draw all named scene parts (default: the last part). */
  scene?: boolean;
  /** Frame width in pixels (default `480`). */
  size?: number;
  /** `iso` (default), `front`, `back`, `left`, `right`, `top`, or `quad`. */
  view?: CodeSculptView | string;
  /** Samples per pixel of studio frames (default `16`). */
  spp?: number;
  /** Override the code's `animate(frames=)` / `animate(fps=)`. */
  frames?: number;
  fps?: number;
  /** Spin everything one full turn over the clip. */
  turntable?: boolean;
  strict?: boolean;
}

export interface StudioPngOptions {
  /** Part to render (defaults to the last assigned part); ignored with `scene: true`. */
  part?: string;
  /** Render all named scene parts together. */
  scene?: boolean;
  /** Image width in pixels (height is 7/9 of it; default `900`). */
  size?: number;
  /** `iso|front|back|left|right|top` (default `iso`). */
  view?: CodeSculptView | string;
  /** Samples per pixel (default `64`). */
  spp?: number;
}

export interface EngineSpecOptions {
  dialect?: CodeSculptDialect;
  gbnf?: boolean;
}

export interface SpecOptions extends EngineSpecOptions {
  /** Optional WASM module/bytes/Response/URL for edge & browser runtimes. */
  wasm?: WasmSource;
}

export interface TopicOptions {
  /** Optional WASM module/bytes/Response/URL for edge & browser runtimes. */
  wasm?: WasmSource;
}

/** Stateful transactional modeling session backed by the WASM engine. */
export class CodeSculptSession {
  /** Set the session model unit (`m`, `cm`, `mm`, `um`, `in`, `ft`). */
  setUnit(unit: CodeSculptUnit | string): string;
  /** Token-lean observations (like CLI `--terse`). */
  setTerse(on?: boolean): string;
  /**
   * Attach an in-memory asset by name (WASM has no filesystem): meshes for `load("name")`
   * (`.glb`, `.obj`, `.stl`) and files for `outline("x.svg")`, heightmaps and `text3d(font="x.ttf")`.
   */
  insertAsset(name: string, bytes: Uint8Array): string;
  /** Evaluate a modeling script transactionally and return invariants + diff. */
  eval(code: string, opts?: SessionEvalOptions): CodeSculptObservation;
  /** Values for `param()`s in every following eval until changed (`{}` clears them). */
  setParams(values: Record<string, CodeSculptParamValue>): string;
  /**
   * A customizer page (`.html`) for the last eval, which must have declared `param()`s: the viewer
   * plus a control per param that runs `script` again in the browser with `engine` (the
   * `codesculpt.wasm` bytes, carried inside the page).
   */
  exportCustomizerHtml(opts: { script: string; engine: Uint8Array; scene?: boolean; unit?: CodeSculptUnit | string; file?: string }): Uint8Array;
  /** Inspect current scene invariants without mutating state. */
  inspect(): CodeSculptObservation;
  /** Inspect a single named part's invariants, tags, and sync status. */
  inspectPart(part: string): string;
  /** Return revision & render/export staleness status. */
  syncStatus(): CodeSculptSyncStatus;
  /** Run deterministic Layer A geometric craftsmanship lint & assembly contact graph. */
  lint(opts?: { includeRawBox?: boolean }): CodeSculptLintReport;
  /** Copy-on-write snapshot control: `checkpoint`, `rollback`, `undo`, or `reset`. */
  tx(action: "checkpoint" | "rollback" | "undo" | "reset", tag?: string): string;
  /** Export a part to `.glb`, `.step`, `.3mf`, `.stl`, `.obj`, `.svg`, `.png`, `.html`, `.bambu.3mf` or `.studio.png` bytes. */
  exportBytes(
    format: CodeSculptExportFormat,
    opts?: { part?: string; size?: number; view?: CodeSculptRenderView | string; spp?: number }
  ): Uint8Array;
  /** Export all named scene parts as bytes (`.glb` default; also `.obj`, `.3mf`, `.stl`, `.step`, `.ply`, `.off`, `.amf`, `.x3d`, `.dae`, `.usda`, `.usdz`, `.svg`, `.png`, `.html`, `.bambu.3mf`, `.studio.png`). */
  exportSceneBytes(format?: CodeSculptExportFormat, opts?: { size?: number; view?: CodeSculptView | string; spp?: number }): Uint8Array;
  /** Path-traced studio still (`.studio.png`) of a part or the whole scene. */
  exportStudioPngBytes(opts?: StudioPngOptions): Uint8Array;
  /** Animation of `code` run once per frame (empty code: turntable of the scene); single-threaded. */
  animate(code?: string, opts?: AnimateOptions): { text: string; bytes: Uint8Array };
  /** Render a studio PNG preview (`quad|front|back|right|left|top|iso`) of all named scene parts combined. */
  exportScenePngBytes(size?: number, view?: CodeSculptView | string): Uint8Array;
  /** Render a named view (`quad|front|back|right|left|top|iso`) PNG for a part or the full scene. */
  exportViewPngBytes(opts?: {
    part?: string;
    size?: number;
    view?: CodeSculptView | string;
    scene?: boolean;
    markRendered?: boolean;
  }): Uint8Array;
  /** Record that the current scene revision has been visually rendered (e.g. after writing a PNG). */
  markRendered(): void;
  /** Render a 1200x900 dimensioned SVG blueprint of all named scene parts combined. */
  exportSceneSvg(): string;
  /** Compute topological & spatial invariants for the current or named part. */
  invariants(part?: string): CodeSculptInvariants;
  /** Compile (lazily cached) geometric features (planes, bores/bosses, symmetry, wall thickness). */
  features(part?: string): CodeSculptFeaturesResult;
  /**
   * Inspect a mesh file attached with `insertAsset(name, bytes)` (`.glb`, `.gltf`, `.3mf`, `.obj`, `.stl`, `.ply`, `.off`) in the
   * session unit, like native `codesculpt inspect --json`. `yup` overrides the GLB axis guess; `full`
   * searches planes and cylinders on meshes over 300,000 faces too.
   */
  inspectAsset(name: string, opts?: { yup?: boolean | null; full?: boolean }): CodeSculptFileInspection;
  /**
   * Convert a mesh file attached with `insertAsset(key, bytes)` (a `.gltf`'s buffer files attached
   * next to it) in this new, empty session, like native `codesculpt convert`: the bytes are in the
   * format of `output`'s extension. `from` is the unit of files without one (default `"mm"`), `to`
   * the output unit (default `from`); `scene` keeps every part, else they are merged into one.
   */
  convertAsset(
    key: string,
    output: string,
    opts?: { from?: CodeSculptUnit | string; to?: CodeSculptUnit | string | null; scene?: boolean; yup?: boolean | null; input?: string | null }
  ): { report: CodeSculptConvertReport; bytes: Uint8Array };
  /** Release this session's memory from the WASM heap. */
  free(): void;
}

/** Loaded CodeSculpt WebAssembly engine instance. */
export class CodeSculptEngine {
  constructor(instance: WebAssembly.Instance);
  /** Return the compact language reference or formal GBNF grammar. */
  spec(opts?: EngineSpecOptions): string;
  /** Return an on-demand domain spec (`maker|deform|curves|uv|remesh|scene`). */
  specTopic(topic: string): string;
  /** Create a new stateful modeling session. */
  createSession(): CodeSculptSession;
}

/** Load and instantiate the CodeSculpt WASM engine (cached by default). */
export function loadCodeSculpt(wasmSource?: WasmSource, opts?: LoadCodeSculptOptions): Promise<CodeSculptEngine>;
/** One-shot helper: evaluate a script and return the parsed Observation. */
export function evalPipe(code: string, opts?: EvalOptions): Promise<CodeSculptObservation>;
/** One-shot helper: evaluate a script and export binary bytes. */
export function exportMesh(
  code: string,
  format?: CodeSculptExportFormat,
  opts?: ExportOptions
): Promise<Uint8Array>;
/** One-shot helper: evaluate a script and render a 4-view studio PNG. */
export function renderPng(code: string, size?: number, opts?: ExportOptions): Promise<Uint8Array>;
/** One-shot helper: evaluate a script and render a 1200x900 dimensioned SVG blueprint string. */
export function drawSvg(code: string, opts?: ExportOptions): Promise<string>;
/** Return the compact language reference or formal GBNF grammar. */
export function getSpec(opts?: SpecOptions): Promise<string>;
/** Return an on-demand domain spec (`maker|deform|curves|uv|remesh|scene`). */
export function getSpecTopic(topic: string, opts?: TopicOptions): Promise<string>;
