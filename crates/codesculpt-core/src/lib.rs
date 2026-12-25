//! codesculpt-core: Headless, transactional, agent-native 3D polyhedral modeling kernel.
//!
//! Designed around:
//! - Double-precision polyhedral meshes with persistent topological lineage/tags
//! - Semantic & geometric selectors (zero reliance on fragile integer indices)
//! - Tolerance-guided BVH-localized CSG booleans with coplanar tie-breaking, repair, and perturbation retry
//! - Catmull-Clark subdivision, polyhedral bevel, extrude, inset, revolve, sweep, shell, solidify, deformers
//! - Copy-on-write (Arc) transactional snapshots/rollback and automatic topological invariants
//! - Compact (~100-token) spatial/topological observation & delta channel
//! - Native binary GLB (glTF 2.0 Y-up), analytic B-Rep STEP AP214, 3MF, OBJ, and binary STL export,
//!   plus PLY, OFF, AMF, X3D, Collada and USD (`.usda`, `.usdz`) in [`formats`]
//! - A scene-level model length unit (default metre) that unit-aware exporters (3MF, STEP, GLB) honour

pub mod analytic;
pub mod anim;
pub mod arrange;
pub mod bambu;
pub mod blender;
pub mod boolean;
pub mod boundary;
pub mod box_grid;
pub mod bridge;
pub mod convert;
#[doc(hidden)]
pub mod bvh4;
mod cdt;
pub mod curves;
pub mod data_import;
pub(crate) mod deflate;
pub mod deform;
pub mod displace;
pub mod edge_split;
pub mod export;
pub mod export_opts;
pub mod fab;
pub mod features;
pub mod fillet;
pub mod formats;
pub mod hdr;
pub mod heightmap;
pub mod fs_roots;
pub mod image_io;
pub mod import;
pub mod import_3mf;
pub mod influence;
pub mod instancing;
pub mod jpeg;
pub mod invariants;
pub mod maker;
pub mod math;
pub mod mesh;
pub mod ops;
pub mod orient;
pub mod overwrite_guard;
pub mod params;
pub mod primitives;
pub mod quad_ring;
pub mod remesh;
pub mod repair;
pub mod render;
pub mod scene;
pub mod selector;
pub mod sketch;
pub(crate) mod simd;
pub(crate) mod sort_util;
pub mod spatial;
pub mod stage;
pub mod step_brep;
pub mod studio;
pub mod svg_outline;
pub mod texture;
pub mod polyfill;
pub mod trace;
pub mod ttf;
pub mod units;
pub mod uv;
pub mod uv_policy;
pub mod viewer;

pub use analytic::{AnalyticSurface, SurfaceRef, MIN_ANALYTIC_CURVED_SEGS};
pub use export_opts::{ExportSettings, GlbOptions};
pub use features::{CylindricalFeature, MeshFeatures, PlanarRegion, WallThicknessReport};
pub use invariants::{LintFinding, LintOptions, LintProfile, LintReport, LintSeverity, MeshInvariants};
pub use mesh::{Face, LineageId, Material, Pivot, PolyMesh, Tag};
pub use scene::{ChordFeatureReport, Observation, Scene, SceneError};
pub use selector::{EdgeSelector, FaceSelector};
pub use spatial::{ClearanceReport, ContactKind, PartContact, SectionReport};
pub use units::Unit;

/// The CodeSculpt version (`Cargo.toml`), for every file header and metadata field that names one.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// `codesculpt-core <VERSION>`: the generator written into OBJ, STL, STEP and glTF headers.
pub const GENERATOR: &str = concat!("codesculpt-core ", env!("CARGO_PKG_VERSION"));
