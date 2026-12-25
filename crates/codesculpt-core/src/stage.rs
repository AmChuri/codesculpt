//! The scene's camera, lights and world (`camera()`, `light()`, `lights()`, `world()`), stored on
//! the [`Scene`](crate::Scene) and read by every renderer and exporter: the raster `.png` preview
//! (camera, first light as its key), the path-traced `.studio.png` (all of it), `.glb` (a camera
//! node and `KHR_lights_punctual`), and the `.html` viewer (starts at the camera).
//!
//! Anything left out is filled in from the parts being rendered when they are rendered: a camera
//! or light with no position is placed from their bounds, a light with no `power=` gets the power
//! that exposes them well, `look` defaults to their centre. So `camera("hero")` and
//! `lights("studio")` work on any model, at any unit, and follow it when it changes.
//!
//! Units: positions in model units, Z up. Area, point and spot power in watts (radiant flux, as
//! Blender); sun strength in W/m² (irradiance, as Blender's sun). The renderer's radiance is
//! W/(m²·sr) shown at exposure 0, so 3 W/m² on a white part reads as a bright, unclipped grey.

use crate::math::Vec3;
use crate::mesh::PolyMesh;
use crate::studio::Backdrop;
use std::sync::{Arc, Mutex, OnceLock};

/// Irradiance (W/m²) a light with no `power=` gives at the parts: a well exposed key light.
pub const TARGET_IRRADIANCE: f64 = 3.0;
/// Luminous efficacy used to turn watts into the photometric units of glTF (lm/W, as Blender).
pub const LUMENS_PER_WATT: f64 = 683.0;
/// Where a light with no position sits, seen from the parts: front-left, above (the studio key).
pub const KEY_DIR: Vec3 = Vec3::new(-0.9, -0.7, 1.5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightKind {
    Area,
    Point,
    Spot,
    Sun,
}

impl LightKind {
    pub const NAMES: &'static str = "area, point, spot, sun";

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "area" => Self::Area,
            "point" => Self::Point,
            "spot" => Self::Spot,
            "sun" => Self::Sun,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Area => "area",
            Self::Point => "point",
            Self::Spot => "spot",
            Self::Sun => "sun",
        }
    }
}

/// Shape of an area light: a rectangle (`size=(w, h)`, or a square `size=s`) or a disc (`size` =
/// its diameter).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AreaShape {
    #[default]
    Rect,
    Disc,
}

/// One light. `None` fields are filled from the rendered parts (see the module docs).
#[derive(Clone, Debug, PartialEq)]
pub struct SceneLight {
    pub name: String,
    pub kind: LightKind,
    /// Position (model units).
    pub at: Option<Vec3>,
    /// Where the light sits seen from what it lights (auto placement; the sun's direction).
    pub dir: Option<Vec3>,
    /// Auto placement distance, in bounding radii of the parts.
    pub dist: f64,
    /// What it points at (default: the parts' centre).
    pub look: Option<Vec3>,
    /// Watts (area/point/spot) or W/m² (sun); `None` = [`TARGET_IRRADIANCE`] times `exposure`.
    pub power: Option<f64>,
    /// Multiplier of the automatic power (presets use it for fills and rims).
    pub exposure: f64,
    /// sRGB 0..1, like `mat(color=)`.
    pub color: [f64; 3],
    /// Area: width and height (model units); point/spot: soft radius; `None` = `size_frac` of the
    /// distance to the target.
    pub size: Option<[f64; 2]>,
    pub size_frac: [f64; 2],
    pub shape: AreaShape,
    /// Spot: full cone angle; sun: angular diameter (degrees).
    pub angle: Option<f64>,
    /// Made by `lights("preset")`; the next preset replaces it.
    pub preset: bool,
}

impl SceneLight {
    /// A light of `kind` with every placement left automatic.
    pub fn new(name: impl Into<String>, kind: LightKind) -> Self {
        let size_frac = match kind {
            LightKind::Area => [0.3, 0.3],
            _ => [0.03, 0.03],
        };
        Self {
            name: name.into(),
            kind,
            at: None,
            dir: None,
            dist: 3.0,
            look: None,
            power: None,
            exposure: 1.0,
            color: [1.0; 3],
            size: None,
            size_frac,
            shape: AreaShape::Rect,
            angle: None,
            preset: false,
        }
    }
}

/// Where the camera is.
#[derive(Clone, Debug, PartialEq)]
pub enum CamPlace {
    /// Eye position (model units).
    At(Vec3),
    /// Frame the parts from this direction (where the camera sits, seen from them).
    Dir(Vec3),
    /// Frame the parts from a named view: iso, hero, front, back, left, right, top.
    View(&'static str),
}

/// Camera view names for `camera("...")`.
pub const CAMERA_VIEWS: &[&str] = &["iso", "hero", "front", "back", "left", "right", "top"];

#[derive(Clone, Debug, PartialEq)]
pub struct SceneCamera {
    pub place: CamPlace,
    /// Aim point; `None` = the middle of the framed parts.
    pub look: Option<Vec3>,
    pub up: Vec3,
    /// Vertical field of view in degrees (as glTF and three.js).
    pub fov: f64,
    pub ortho: bool,
    /// Orthographic view height (model units); `None` fits the parts.
    pub scale: Option<f64>,
    /// Frame this part instead of everything rendered.
    pub part: Option<String>,
}

impl Default for SceneCamera {
    fn default() -> Self {
        Self { place: CamPlace::View("iso"), look: None, up: Vec3::Z, fov: 35.0, ortho: false, scale: None, part: None }
    }
}

/// What the world around the parts is.
#[derive(Clone, Debug, PartialEq)]
pub enum WorldKind {
    /// The built-in studio (`world("studio")` light, `world("dark")` dark).
    Studio(Backdrop),
    /// A uniform colour (`world(color=...)`, `world("white")`).
    Color,
    /// A procedural daylight sky (`world("sky")`).
    Sky,
    /// An equirectangular `.hdr` map (`world(hdri="x.hdr")`).
    Hdri(Arc<EnvMap>),
}

/// World presets for `world("...")`.
pub const WORLD_PRESETS: &str = "studio, dark, white, sky";

#[derive(Clone, Debug, PartialEq)]
pub struct World {
    pub kind: WorldKind,
    /// sRGB 0..1: the uniform world colour, or the plain backdrop and floor of an HDRI world.
    pub color: Option<[f64; 3]>,
    pub strength: f64,
    /// HDRI turn about Z in degrees (counter-clockwise seen from above).
    pub rotate: f64,
    /// A floor under the parts that fades into the background; `false`: no floor, and an HDRI
    /// itself shows behind the parts.
    pub backdrop: bool,
}

impl World {
    pub fn preset(name: &str) -> Option<Self> {
        let (kind, color) = match name.trim().to_ascii_lowercase().as_str() {
            "studio" | "light" => (WorldKind::Studio(Backdrop::Light), None),
            "dark" => (WorldKind::Studio(Backdrop::Dark), None),
            "white" => (WorldKind::Color, Some([0.95, 0.95, 0.95])),
            "sky" => (WorldKind::Sky, None),
            _ => return None,
        };
        Some(Self { kind, color, strength: 1.0, rotate: 0.0, backdrop: true })
    }

    fn label(&self) -> String {
        let mut s = match &self.kind {
            WorldKind::Studio(Backdrop::Light) => "studio".to_string(),
            WorldKind::Studio(Backdrop::Dark) => "dark".to_string(),
            WorldKind::Sky => "sky".to_string(),
            WorldKind::Color => {
                let c = self.color.unwrap_or([1.0; 3]);
                if c == [0.95; 3] {
                    "white".to_string()
                } else {
                    format!("({},{},{})", num(c[0]), num(c[1]), num(c[2]))
                }
            }
            WorldKind::Hdri(m) => format!("hdri {} {}x{}", m.name, m.img.width, m.img.height),
        };
        if (self.strength - 1.0).abs() > 1e-9 {
            s.push_str(&format!(" x{}", num(self.strength)));
        }
        if !self.backdrop {
            s.push_str(" no-floor");
        }
        s
    }
}

/// Camera, lights and world of a scene. Empty = the renderers' built-in views and studio.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stage {
    pub camera: Option<SceneCamera>,
    pub lights: Vec<SceneLight>,
    pub world: Option<World>,
}

impl Stage {
    pub fn is_empty(&self) -> bool {
        self.camera.is_none() && self.lights.is_empty() && self.world.is_none()
    }

    /// Add `light`, replacing one of the same name in place.
    pub fn set_light(&mut self, light: SceneLight) {
        match self.lights.iter_mut().find(|l| l.name == light.name) {
            Some(old) => *old = light,
            None => self.lights.push(light),
        }
    }

    /// Remove a light by name (`*` removes all); the error lists the lights there are.
    pub fn remove_light(&mut self, name: &str) -> Result<(), String> {
        if name == "*" {
            self.lights.clear();
            return Ok(());
        }
        let before = self.lights.len();
        self.lights.retain(|l| l.name != name);
        if self.lights.len() == before {
            return Err(format!("unknown light '{name}' (lights: {})", self.light_names()));
        }
        Ok(())
    }

    fn light_names(&self) -> String {
        if self.lights.is_empty() {
            "none".into()
        } else {
            self.lights.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(", ")
        }
    }

    /// Replace the lights of an earlier preset with the rig `name` (`none` removes every light).
    pub fn apply_light_preset(&mut self, name: &str) -> Result<usize, String> {
        let key = name.trim().to_ascii_lowercase();
        if key == "none" || key == "off" {
            self.lights.clear();
            return Ok(0);
        }
        let rig = light_preset(&key).ok_or_else(|| format!("unknown lights preset '{name}' (presets: {LIGHT_PRESETS})"))?;
        // the new rig takes the old one's place in the list, so a re-run keeps the order (the
        // first light keys the raster preview)
        let mut at = self.lights.iter().position(|l| l.preset).unwrap_or(self.lights.len());
        self.lights.retain(|l| !l.preset);
        let n = rig.len();
        for l in rig {
            match self.lights.iter_mut().find(|o| o.name == l.name) {
                Some(old) => *old = l,
                None => {
                    self.lights.insert(at, l);
                    at += 1;
                }
            }
        }
        Ok(n)
    }

    /// One summary line (`scene: camera ... | 3 lights (...) | world ...`) for a scene with a
    /// camera, light or world, else `None`. `bounds` (min, max) of the parts fill in auto powers.
    pub fn summary(&self, bounds: Option<(Vec3, Vec3)>, mpu: f64) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let mut items = Vec::new();
        if let Some(c) = &self.camera {
            let mut s = String::from("camera");
            match &c.place {
                CamPlace::At(p) => s.push_str(&format!(" at={}", vec_str(*p))),
                CamPlace::Dir(d) => s.push_str(&format!(" dir={}", vec_str(*d))),
                CamPlace::View(v) => s.push_str(&format!(" {v}")),
            }
            if let Some(l) = c.look {
                s.push_str(&format!(" look={}", vec_str(l)));
            }
            if c.ortho {
                s.push_str(" ortho");
                if let Some(h) = c.scale {
                    s.push_str(&format!(" scale={}", num(h)));
                }
            } else {
                s.push_str(&format!(" fov={}", num(c.fov)));
            }
            if let Some(p) = &c.part {
                s.push_str(&format!(" part={p}"));
            }
            items.push(s);
        }
        if !self.lights.is_empty() {
            let (lo, hi) = bounds.unwrap_or((Vec3::new(-1.0, -1.0, -1.0), Vec3::new(1.0, 1.0, 1.0)));
            let resolved = resolve_lights(&self.lights, lo, hi, mpu);
            let mut list: Vec<String> = resolved
                .iter()
                .take(4)
                .map(|l| {
                    let unit = if l.kind == LightKind::Sun { "W/m²" } else { "W" };
                    let name = if l.name == l.kind.label() { String::new() } else { format!(" {}", l.name) };
                    format!("{}{name} {}{} {unit}", l.kind.label(), if l.auto { "~" } else { "" }, num(l.power))
                })
                .collect();
            if resolved.len() > 4 {
                list.push(format!("+{}", resolved.len() - 4));
            }
            let n = self.lights.len();
            items.push(format!("{n} light{} ({})", if n == 1 { "" } else { "s" }, list.join(", ")));
        }
        if let Some(w) = &self.world {
            items.push(format!("world {}", w.label()));
        }
        Some(format!("scene: {}", items.join(" | ")))
    }

    /// Warnings for lights whose explicit power is far from a usable exposure at the parts.
    pub fn exposure_warnings(&self, lo: Vec3, hi: Vec3, mpu: f64) -> Vec<String> {
        let resolved = resolve_lights(&self.lights, lo, hi, mpu);
        let mut out = Vec::new();
        for (l, r) in self.lights.iter().zip(&resolved) {
            if r.auto || r.irradiance <= 0.0 {
                continue;
            }
            let ratio = r.irradiance / TARGET_IRRADIANCE;
            let auto = r.power / ratio;
            let unit = if l.kind == LightKind::Sun { "W/m²" } else { "W" };
            if ratio > 12.0 {
                out.push(format!(
                    "light '{}': {} {unit} is ~{}x a normal exposure at the parts (no power= picks ~{} {unit})",
                    l.name, num(r.power), num(ratio), num(auto)
                ));
            } else if ratio < 1.0 / 40.0 {
                out.push(format!(
                    "light '{}': {} {unit} barely lights the parts (~1/{} of a normal exposure; no power= picks ~{} {unit})",
                    l.name, num(r.power), num(1.0 / ratio), num(auto)
                ));
            }
        }
        out
    }

    /// Resolve against the parts being rendered (`meshes`), `part` = the mesh of the camera's
    /// `part=` when it has one. `aspect` = image width / height.
    pub fn resolve(&self, meshes: &[&PolyMesh], part: Option<&PolyMesh>, mpu: f64, aspect: f64) -> ResolvedStage {
        let (lo, hi) = bounds_of(meshes.iter().flat_map(|m| m.verts.iter().copied()));
        let camera = self.camera.as_ref().map(|c| {
            let framed: Vec<&PolyMesh> = match part {
                Some(p) => vec![p],
                None => meshes.to_vec(),
            };
            resolve_camera(c, &framed, aspect)
        });
        ResolvedStage { camera, lights: resolve_lights(&self.lights, lo, hi, mpu), world: self.world.clone(), mpu }
    }
}

/// Light presets for `lights("...")`.
pub const LIGHT_PRESETS: &str = "studio, product, rim, outdoor, night, none";

fn light_preset(name: &str) -> Option<Vec<SceneLight>> {
    // (name, kind, where it sits seen from the parts, exposure, colour, size as a fraction of
    // the distance (area w, h / point radius), angle)
    type Spec = (&'static str, LightKind, [f64; 3], f64, [f64; 3], [f64; 2], Option<f64>);
    let warm = [1.0, 0.93, 0.85];
    let cool = [0.85, 0.92, 1.0];
    let white = [1.0; 3];
    let rig: &[Spec] = match name {
        // three softboxes: key front-left above, low fill front-right, rim behind
        "studio" => &[
            ("key", LightKind::Area, [-0.9, -0.7, 1.5], 1.0, white, [0.35, 0.35], None),
            ("fill", LightKind::Area, [1.2, -0.6, 0.4], 0.35, white, [0.5, 0.5], None),
            ("rim", LightKind::Area, [0.3, 1.4, 1.0], 0.6, white, [0.25, 0.25], None),
        ],
        // a big soft top-front box and two tall strips that draw long highlights on metal
        "product" => &[
            ("key", LightKind::Area, [-0.3, -0.9, 1.5], 1.0, white, [0.6, 0.6], None),
            ("left", LightKind::Area, [-1.4, 0.2, 0.45], 0.45, white, [0.12, 0.8], None),
            ("right", LightKind::Area, [1.4, 0.3, 0.5], 0.45, white, [0.12, 0.8], None),
        ],
        // back-lit silhouette with a faint front fill
        "rim" => &[
            ("rim", LightKind::Area, [0.25, 1.3, 0.9], 1.4, cool, [0.3, 0.3], None),
            ("rim2", LightKind::Area, [-1.1, 0.9, 0.6], 0.9, white, [0.2, 0.4], None),
            ("fill", LightKind::Area, [0.4, -1.3, 0.5], 0.12, white, [0.6, 0.6], None),
        ],
        // warm sun with a cool sky fill from above
        "outdoor" => &[
            ("sun", LightKind::Sun, [-0.8, -0.5, 1.2], 1.1, warm, [0.0, 0.0], Some(1.5)),
            ("sky", LightKind::Area, [0.0, 0.0, 1.0], 0.35, cool, [1.2, 1.2], None),
        ],
        // cool moonlight and a warm lamp
        "night" => &[
            ("moon", LightKind::Sun, [0.6, 0.9, 1.1], 0.18, [0.6, 0.7, 1.0], [0.0, 0.0], Some(1.0)),
            ("lamp", LightKind::Point, [1.0, -0.6, 0.8], 0.9, [1.0, 0.72, 0.42], [0.05, 0.05], None),
        ],
        _ => return None,
    };
    Some(
        rig.iter()
            .map(|&(name, kind, dir, exposure, color, frac, angle)| SceneLight {
                dir: Some(Vec3::new(dir[0], dir[1], dir[2])),
                dist: if name == "lamp" { 2.5 } else { 3.5 },
                exposure,
                color,
                size_frac: frac,
                angle,
                preset: true,
                ..SceneLight::new(name, kind)
            })
            .collect(),
    )
}

/// A camera ready to render: everything in model units, Z up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedCamera {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    /// Vertical field of view (degrees).
    pub fov: f64,
    /// Orthographic view height; `None` = perspective.
    pub ortho: Option<f64>,
}

impl ResolvedCamera {
    /// Unit forward, right and up vectors.
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let fwd = (self.target - self.eye).normalized();
        let right = fwd.cross(self.up).normalized();
        (fwd, right, right.cross(fwd))
    }
}

/// A light ready to render.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedLight {
    pub name: String,
    pub kind: LightKind,
    /// Position (the sun: a point toward it, for exporters).
    pub pos: Vec3,
    /// Unit direction the light faces (area/spot) or travels (sun); toward the target for points.
    pub aim: Vec3,
    /// Watts, or W/m² for the sun.
    pub power: f64,
    /// The power was picked automatically.
    pub auto: bool,
    /// Linear RGB.
    pub color: Vec3,
    /// Area width/height; point/spot radius in `size[0]` (model units).
    pub size: [f64; 2],
    pub shape: AreaShape,
    /// Spot full cone / sun angular diameter (degrees).
    pub angle: f64,
    /// Irradiance (W/m²) it gives facing it at its target, for exposure checks.
    pub irradiance: f64,
}

/// The stage resolved for one render.
#[derive(Clone, Debug, Default)]
pub struct ResolvedStage {
    pub camera: Option<ResolvedCamera>,
    pub lights: Vec<ResolvedLight>,
    pub world: Option<World>,
    /// Metres per model unit (light falloff is computed in metres).
    pub mpu: f64,
}

impl ResolvedStage {
    pub fn is_empty(&self) -> bool {
        self.camera.is_none() && self.lights.is_empty() && self.world.is_none()
    }

    /// Direction from the parts' centre toward the first light, for the raster preview's key.
    pub fn key_dir(&self) -> Option<Vec3> {
        self.lights.first().map(|l| -l.aim)
    }
}

fn bounds_of(pts: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
    let (mut lo, mut hi) = (Vec3::new(f64::MAX, f64::MAX, f64::MAX), Vec3::new(f64::MIN, f64::MIN, f64::MIN));
    for p in pts {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    if lo.x > hi.x {
        (Vec3::new(-1.0, -1.0, -1.0), Vec3::new(1.0, 1.0, 1.0))
    } else {
        (lo, hi)
    }
}

/// sRGB 0..1 to linear.
pub fn srgb_to_linear(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn resolve_lights(lights: &[SceneLight], lo: Vec3, hi: Vec3, mpu: f64) -> Vec<ResolvedLight> {
    let center = (lo + hi) * 0.5;
    let radius = ((hi - lo).len() * 0.5).max(1e-9);
    let mpu = if mpu > 0.0 { mpu } else { 1.0 };
    lights
        .iter()
        .map(|l| {
            let target = l.look.unwrap_or(center);
            let dir = l.dir.unwrap_or(KEY_DIR).normalized();
            let dir = if dir.len_sq() > 0.5 { dir } else { KEY_DIR.normalized() };
            let pos = l.at.unwrap_or(target + dir * (l.dist * radius));
            let (aim, dist) = if l.kind == LightKind::Sun {
                // the sun travels from `at` toward `look`, else from `dir`
                let a = match l.at {
                    Some(at) => (target - at).normalized(),
                    None => -dir,
                };
                let a = if a.len_sq() > 0.5 { a } else { -KEY_DIR.normalized() };
                (a, radius * 3.0)
            } else {
                let d = target - pos;
                let a = if d.len_sq() > 1e-24 { d.normalized() } else { Vec3::new(0.0, 0.0, -1.0) };
                (a, d.len().max(radius * 1e-3))
            };
            let d_m = dist * mpu;
            // irradiance at the target per unit power, facing the light
            let per_watt = match l.kind {
                LightKind::Area => 1.0 / (std::f64::consts::PI * d_m * d_m),
                LightKind::Point | LightKind::Spot => 1.0 / (4.0 * std::f64::consts::PI * d_m * d_m),
                LightKind::Sun => 1.0,
            };
            let auto = l.power.is_none();
            let power = l.power.unwrap_or(TARGET_IRRADIANCE * l.exposure / per_watt).max(0.0);
            let size = l.size.unwrap_or([l.size_frac[0] * dist, l.size_frac[1] * dist]);
            let angle = l.angle.unwrap_or(match l.kind {
                LightKind::Spot => 40.0,
                LightKind::Sun => 1.0,
                _ => 0.0,
            });
            ResolvedLight {
                name: l.name.clone(),
                kind: l.kind,
                pos: if l.kind == LightKind::Sun { target - aim * dist } else { pos },
                aim,
                power,
                auto,
                color: Vec3::new(srgb_to_linear(l.color[0]), srgb_to_linear(l.color[1]), srgb_to_linear(l.color[2])),
                size,
                shape: l.shape,
                angle,
                irradiance: power * per_watt,
            }
        })
        .collect()
}

/// Camera direction (where it sits, seen from the parts) for a view name; flat parts are seen
/// from higher up on the side views, as in the studio renderer.
fn view_dir(view: &str, flat: bool) -> Vec3 {
    let el = if flat { 0.6 } else { 0.18 };
    match view {
        "hero" => Vec3::new(0.75, -1.6, 0.62),
        "front" => Vec3::new(0.0, -1.0, el),
        "back" => Vec3::new(0.0, 1.0, el),
        "left" => Vec3::new(-1.0, 0.0, el),
        "right" => Vec3::new(1.0, 0.0, el),
        "top" => Vec3::new(0.0, -0.001, 1.0),
        _ => Vec3::new(0.95, -1.25, 0.95),
    }
    .normalized()
}

/// A usable up vector for looking along `fwd`: `up`, or +Y (+X) when `up` is parallel to it.
fn fix_up(fwd: Vec3, up: Vec3) -> Vec3 {
    let up = if up.len_sq() > 1e-24 { up.normalized() } else { Vec3::Z };
    if fwd.cross(up).len() > 1e-3 {
        up
    } else if fwd.cross(Vec3::Y).len() > 1e-3 {
        Vec3::Y
    } else {
        Vec3::X
    }
}

fn resolve_camera(c: &SceneCamera, meshes: &[&PolyMesh], aspect: f64) -> ResolvedCamera {
    let pts = || meshes.iter().flat_map(|m| m.verts.iter().copied());
    let (lo, hi) = bounds_of(pts());
    let center = (lo + hi) * 0.5;
    let radius = ((hi - lo).len() * 0.5).max(1e-9);
    let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { 9.0 / 7.0 };
    let fov = c.fov.clamp(1.0, 170.0);
    let th = (fov.to_radians() * 0.5).tan();
    // extents of the parts on the view plane of (fwd, right, up) about `target`
    let extents = |target: Vec3, right: Vec3, up: Vec3| {
        let (mut rx, mut ry) = ((f64::MAX, f64::MIN), (f64::MAX, f64::MIN));
        for p in pts() {
            let q = p - target;
            let (x, y) = (q.dot(right), q.dot(up));
            rx = (rx.0.min(x), rx.1.max(x));
            ry = (ry.0.min(y), ry.1.max(y));
        }
        if rx.0 > rx.1 {
            ((-radius, radius), (-radius, radius))
        } else {
            (rx, ry)
        }
    };
    match &c.place {
        CamPlace::At(eye) => {
            let target = c.look.unwrap_or(center);
            let fwd = (target - *eye).normalized();
            let fwd = if fwd.len_sq() > 0.5 { fwd } else { Vec3::new(0.0, 1.0, 0.0) };
            let up = fix_up(fwd, c.up);
            let ortho = c.ortho.then(|| {
                c.scale.unwrap_or_else(|| {
                    let right = fwd.cross(up).normalized();
                    let (rx, ry) = extents(target, right, right.cross(fwd));
                    // centred on the target: twice the larger side
                    let w = 2.0 * rx.0.abs().max(rx.1.abs());
                    let h = 2.0 * ry.0.abs().max(ry.1.abs());
                    (h.max(w / aspect) * 1.08).max(radius * 1e-3)
                })
            });
            ResolvedCamera { eye: *eye, target, up, fov, ortho }
        }
        CamPlace::Dir(_) | CamPlace::View(_) => {
            let flat = (hi.z - lo.z) < 0.3 * (hi.x - lo.x).max(hi.y - lo.y);
            let dir = match &c.place {
                CamPlace::Dir(d) if d.len_sq() > 1e-24 => d.normalized(),
                CamPlace::View(v) => view_dir(v, flat),
                _ => view_dir("iso", flat),
            };
            let fwd = -dir;
            let up = fix_up(fwd, c.up);
            let right = fwd.cross(up).normalized();
            let upv = right.cross(fwd);
            // aim at `look`, or at the middle of the parts as seen from this side
            let target = match c.look {
                Some(l) => l,
                None => {
                    let (rx, ry) = extents(center, right, upv);
                    center + right * ((rx.0 + rx.1) * 0.5) + upv * ((ry.0 + ry.1) * 0.5)
                }
            };
            if c.ortho {
                let (rx, ry) = extents(target, right, upv);
                let h = c.scale.unwrap_or_else(|| {
                    let w = 2.0 * rx.0.abs().max(rx.1.abs());
                    let h = 2.0 * ry.0.abs().max(ry.1.abs());
                    (h.max(w / aspect) * 1.08).max(radius * 1e-3)
                });
                return ResolvedCamera { eye: target + dir * (radius * 4.0), target, up, fov, ortho: Some(h) };
            }
            // the closest distance at which every vertex stays inside the frame (8% margin)
            let mut dist = radius * 0.5;
            for p in pts() {
                let q = p - target;
                let (x, y, z) = (q.dot(right).abs(), q.dot(upv).abs(), q.dot(fwd));
                dist = dist.max(x / (th * aspect * 0.92) - z).max(y / (th * 0.92) - z);
            }
            ResolvedCamera { eye: target + dir * dist, target, up, fov, ortho: None }
        }
    }
}

/// Short number for summaries: 3 significant digits, no trailing zeros.
pub fn num(x: f64) -> String {
    if !x.is_finite() {
        return "0".into();
    }
    let a = x.abs();
    let s = if a >= 100.0 {
        format!("{x:.0}")
    } else if a >= 10.0 {
        format!("{x:.1}")
    } else if a >= 1.0 || a == 0.0 {
        format!("{x:.2}")
    } else {
        let d = (2 - a.log10().floor() as i32).clamp(2, 8) as usize;
        format!("{x:.d$}")
    };
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" { "0".into() } else { s }
}

fn vec_str(v: Vec3) -> String {
    format!("({},{},{})", num(v.x), num(v.y), num(v.z))
}

// ---------------------------------------------------------------- glTF

/// Add a resolved stage to a `.glb`: the camera as a glTF camera node (target in its `extras`,
/// for viewers that orbit), and the lights as `KHR_lights_punctual` nodes. glTF lights point down
/// their local -Z. Units: point and spot intensity in candela = W x 683 / 4π (as Blender's
/// importer reads it back); a sun's strength is written as lux unchanged (Blender's convention).
/// glTF has no area light: an area light becomes a 90° spot with the on-axis intensity of a
/// Lambertian panel (W x 683 / π cd); its size goes in the node's `extras`. `yup` must match the
/// file (`(x, y, z) -> (x, z, -y)`).
pub fn add_glb_stage(glb: &[u8], st: &ResolvedStage, yup: bool) -> Result<Vec<u8>, String> {
    use serde_json::json;
    let k = if st.mpu > 0.0 { st.mpu } else { 1.0 };
    let conv = move |v: Vec3| if yup { Vec3::new(v.x, v.z, -v.y) } else { v };
    let arr = |v: Vec3| json!([v.x, v.y, v.z]);
    // rotation (x, y, z, w) whose local -Z is `fwd` and local +Y leans to `up` (glTF space)
    let rot = |fwd: Vec3, up: Vec3| {
        let f = fwd.normalized();
        let up = fix_up(f, up);
        let x = f.cross(up).normalized();
        let y = x.cross(f);
        let z = -f;
        let m = [[x.x, y.x, z.x], [x.y, y.y, z.y], [x.z, y.z, z.z]];
        let q = crate::instancing::mat3_to_quat(&m);
        json!(q)
    };
    let world_up = conv(Vec3::Z);
    crate::export_opts::patch_glb_json(glb, |root| {
        let mut nodes = Vec::new();
        if let Some(c) = st.camera {
            let (eye, target) = (conv(c.eye * k), conv(c.target * k));
            let d = (target - eye).len().max(1e-6);
            let aspect = 9.0 / 7.0;
            let cam = match c.ortho {
                Some(h) => json!({"type": "orthographic", "name": "camera", "orthographic": {
                    "xmag": h * 0.5 * k * aspect, "ymag": h * 0.5 * k, "znear": d * 1e-3, "zfar": d * 100.0}}),
                None => json!({"type": "perspective", "name": "camera", "perspective": {
                    "yfov": c.fov.to_radians(), "aspectRatio": aspect, "znear": d * 1e-2, "zfar": d * 100.0}}),
            };
            let cams = root["cameras"].as_array().map_or(0, Vec::len);
            if !root["cameras"].is_array() {
                root["cameras"] = json!([]);
            }
            if let Some(a) = root["cameras"].as_array_mut() {
                a.push(cam);
            }
            nodes.push(json!({
                "name": "camera", "camera": cams, "translation": arr(eye),
                "rotation": rot(target - eye, conv(c.up)),
                "extras": {"codesculpt": {"target": arr(target)}}
            }));
        }
        let mut lights = Vec::new();
        for l in &st.lights {
            let color = json!([l.color.x, l.color.y, l.color.z]);
            let half = (l.angle.to_radians() * 0.5).clamp(1e-3, std::f64::consts::FRAC_PI_2);
            let cd = l.power * LUMENS_PER_WATT / (4.0 * std::f64::consts::PI);
            let (def, extras) = match l.kind {
                LightKind::Point => (json!({"type": "point", "intensity": cd}), json!(null)),
                LightKind::Spot => (
                    json!({"type": "spot", "intensity": cd, "spot": {"innerConeAngle": half * 0.85, "outerConeAngle": half}}),
                    json!(null),
                ),
                LightKind::Sun => (json!({"type": "directional", "intensity": l.power}), json!(null)),
                LightKind::Area => (
                    json!({"type": "spot", "intensity": l.power * LUMENS_PER_WATT / std::f64::consts::PI,
                        "spot": {"innerConeAngle": 0.0, "outerConeAngle": std::f64::consts::FRAC_PI_2}}),
                    json!({"codesculpt": {"area": {
                        "shape": if l.shape == AreaShape::Disc { "disc" } else { "rect" },
                        "size_m": [l.size[0] * k, l.size[1] * k], "power_w": l.power}}}),
                ),
            };
            let mut def = def;
            def["name"] = json!(l.name);
            def["color"] = color;
            let mut node = json!({
                "name": format!("light_{}", l.name),
                "translation": arr(conv(l.pos * k)),
                "extensions": {"KHR_lights_punctual": {"light": lights.len()}}
            });
            if l.kind != LightKind::Point {
                node["rotation"] = rot(conv(l.aim), world_up);
            }
            if !extras.is_null() {
                node["extras"] = extras;
            }
            lights.push(def);
            nodes.push(node);
        }
        if !lights.is_empty() {
            if !root["extensions"].is_object() {
                root["extensions"] = json!({});
            }
            root["extensions"]["KHR_lights_punctual"] = json!({ "lights": lights });
            if !root["extensionsUsed"].is_array() {
                root["extensionsUsed"] = json!([]);
            }
            if let Some(used) = root["extensionsUsed"].as_array_mut() {
                if !used.iter().any(|u| u == "KHR_lights_punctual") {
                    used.push(json!("KHR_lights_punctual"));
                }
            }
        }
        if !root["nodes"].is_array() {
            root["nodes"] = json!([]);
        }
        let first = root["nodes"].as_array().map_or(0, Vec::len);
        let count = nodes.len();
        if let Some(a) = root["nodes"].as_array_mut() {
            a.extend(nodes);
        }
        let scene = root["scene"].as_u64().unwrap_or(0) as usize;
        if let Some(sc) = root["scenes"].get_mut(scene) {
            if !sc["nodes"].is_array() {
                sc["nodes"] = json!([]);
            }
            if let Some(list) = sc["nodes"].as_array_mut() {
                list.extend((first..first + count).map(|i| json!(i)));
            }
        }
    })
}

// ---------------------------------------------------------------- environment maps

/// A decoded equirectangular environment (Z up), shared between renders and evals: decoding is
/// cached by file content, and the importance-sampling tables are built on first use.
pub struct EnvMap {
    /// Content hash of the file (two maps are equal when their files are).
    pub key: u64,
    /// File name, for summaries.
    pub name: String,
    pub img: crate::hdr::HdrImage,
    sampler: OnceLock<EnvSampler>,
}

impl std::fmt::Debug for EnvMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "EnvMap({} {}x{})", self.name, self.img.width, self.img.height)
    }
}

impl PartialEq for EnvMap {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

/// Widest map kept for rendering (bigger maps are box-filtered down while they are read).
pub const ENV_MAX_WIDTH: usize = 2048;

/// Decode (or take from the cache) the `.hdr` file `bytes`, named `name`.
pub fn load_env_map(name: &str, bytes: &[u8]) -> Result<Arc<EnvMap>, String> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.len().hash(&mut h);
    bytes.hash(&mut h);
    let key = h.finish();
    static CACHE: OnceLock<Mutex<Vec<Arc<EnvMap>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Some(m) = cache.lock().ok().and_then(|c| c.iter().find(|m| m.key == key).cloned()) {
        return Ok(m);
    }
    let img = crate::hdr::decode_max_width(bytes, ENV_MAX_WIDTH)?;
    let short = name.rsplit(['/', '\\']).next().unwrap_or(name).to_string();
    let map = Arc::new(EnvMap { key, name: short, img, sampler: OnceLock::new() });
    if let Ok(mut c) = cache.lock() {
        // a few maps at most (each is up to 25 MB)
        if c.len() >= 3 {
            c.remove(0);
        }
        c.push(Arc::clone(&map));
    }
    Ok(map)
}

struct EnvSampler {
    /// Row CDF (len h + 1) and per-row column CDFs (h rows of w + 1).
    marginal: Vec<f64>,
    conditional: Vec<f64>,
    /// Sum of all pixel weights (luminance x sin(theta)); 0 = a black map.
    total: f64,
}

fn lum(c: [f32; 3]) -> f64 {
    0.2126 * f64::from(c[0]) + 0.7152 * f64::from(c[1]) + 0.0722 * f64::from(c[2])
}

impl EnvMap {
    fn sampler(&self) -> &EnvSampler {
        self.sampler.get_or_init(|| {
            let (w, h) = (self.img.width, self.img.height);
            let mut conditional = vec![0.0; h * (w + 1)];
            let mut marginal = vec![0.0; h + 1];
            for y in 0..h {
                let s = (std::f64::consts::PI * (y as f64 + 0.5) / h as f64).sin();
                let row = &mut conditional[y * (w + 1)..(y + 1) * (w + 1)];
                for x in 0..w {
                    row[x + 1] = row[x] + lum(self.img.pixel(x, y)).max(0.0) * s;
                }
                marginal[y + 1] = marginal[y] + row[w];
            }
            let total = marginal[h];
            EnvSampler { marginal, conditional, total }
        })
    }

    /// Pixel (x, y) and the direction's sin(theta) for a world direction, turned by `-rot`.
    fn pixel_of(&self, d: Vec3, rot: f64) -> (usize, usize) {
        let (s, c) = (-rot).sin_cos();
        let (x, y) = (d.x * c - d.y * s, d.x * s + d.y * c);
        let u = (0.5 - y.atan2(x) / std::f64::consts::TAU).rem_euclid(1.0);
        let v = d.z.clamp(-1.0, 1.0).acos() / std::f64::consts::PI;
        let (w, h) = (self.img.width, self.img.height);
        (((u * w as f64) as usize).min(w - 1), ((v * h as f64) as usize).min(h - 1))
    }

    /// Radiance (linear) seen along world direction `d`, map turned by `rot` radians about Z.
    pub fn radiance(&self, d: Vec3, rot: f64) -> Vec3 {
        let (x, y) = self.pixel_of(d, rot);
        let p = self.img.pixel(x, y);
        Vec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]))
    }

    /// Solid-angle density of [`EnvMap::sample`] for direction `d`.
    pub fn pdf(&self, d: Vec3, rot: f64) -> f64 {
        let s = self.sampler();
        if s.total <= 0.0 {
            return 0.0;
        }
        let (x, y) = self.pixel_of(d, rot);
        let (w, h) = (self.img.width, self.img.height);
        let row = &s.conditional[y * (w + 1)..(y + 1) * (w + 1)];
        let p = (row[x + 1] - row[x]) / s.total;
        let sin_t = (std::f64::consts::PI * (y as f64 + 0.5) / h as f64).sin().max(1e-6);
        p * (w * h) as f64 / (2.0 * std::f64::consts::PI * std::f64::consts::PI * sin_t)
    }

    /// Pick a direction by brightness: (direction, solid-angle pdf), `None` for a black map.
    pub fn sample(&self, u1: f64, u2: f64, rot: f64) -> Option<(Vec3, f64)> {
        let s = self.sampler();
        if s.total <= 0.0 {
            return None;
        }
        let (w, h) = (self.img.width, self.img.height);
        let pick = |cdf: &[f64], u: f64| -> (usize, f64) {
            let n = cdf.len() - 1;
            let t = u * cdf[n];
            // first bin whose upper edge passes t
            let i = cdf.partition_point(|&c| c <= t).clamp(1, n) - 1;
            let span = cdf[i + 1] - cdf[i];
            (i, if span > 0.0 { ((t - cdf[i]) / span).clamp(0.0, 0.999_999) } else { 0.5 })
        };
        let (y, fy) = pick(&s.marginal, u1);
        let row = &s.conditional[y * (w + 1)..(y + 1) * (w + 1)];
        if row[w] <= 0.0 {
            return None;
        }
        let (x, fx) = pick(row, u2);
        let theta = std::f64::consts::PI * (y as f64 + fy) / h as f64;
        let phi = (0.5 - (x as f64 + fx) / w as f64) * std::f64::consts::TAU;
        let (st, ct) = theta.sin_cos();
        let local = Vec3::new(st * phi.cos(), st * phi.sin(), ct);
        let (sr, cr) = rot.sin_cos();
        let d = Vec3::new(local.x * cr - local.y * sr, local.x * sr + local.y * cr, local.z);
        let p = (row[x + 1] - row[x]) / s.total;
        let sin_c = (std::f64::consts::PI * (y as f64 + 0.5) / h as f64).sin().max(1e-6);
        Some((d, p * (w * h) as f64 / (2.0 * std::f64::consts::PI * std::f64::consts::PI * sin_c)))
    }

    /// Mean radiance (linear), for the raster preview's ambient.
    pub fn mean(&self) -> Vec3 {
        let n = (self.img.width * self.img.height).max(1) as f64;
        let mut acc = [0.0f64; 3];
        for p in self.img.rgb.chunks_exact(3) {
            for k in 0..3 {
                acc[k] += f64::from(p[k]);
            }
        }
        Vec3::new(acc[0] / n, acc[1] / n, acc[2] / n)
    }
}

/// The daylight sky of `world("sky")`: linear radiance along `d` (Z up).
pub fn sky_radiance(d: Vec3) -> Vec3 {
    let zenith = Vec3::new(0.16, 0.32, 0.78);
    let horizon = Vec3::new(0.78, 0.86, 0.96);
    let ground = Vec3::new(0.30, 0.28, 0.25);
    if d.z >= 0.0 {
        horizon.lerp(zenith, d.z.powf(0.55))
    } else {
        let t = (-d.z / 0.15).min(1.0);
        (horizon * 0.85).lerp(ground, t * t * (3.0 - 2.0 * t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::make_box;

    #[test]
    fn auto_power_exposes_the_parts_and_scales_with_distance() {
        let lo = Vec3::new(-0.05, -0.05, 0.0);
        let hi = Vec3::new(0.05, 0.05, 0.1);
        let mut l = SceneLight::new("k", LightKind::Point);
        let near = resolve_lights(std::slice::from_ref(&l), lo, hi, 1.0)[0].clone();
        l.dist = 6.0;
        let far = resolve_lights(std::slice::from_ref(&l), lo, hi, 1.0)[0].clone();
        assert!((near.irradiance - TARGET_IRRADIANCE).abs() < 1e-9 && near.auto);
        assert!((far.power / near.power - 4.0).abs() < 1e-6, "{} vs {}", far.power, near.power);
        // the same scene in millimetres gets the same watts
        let mm = resolve_lights(&[SceneLight::new("k", LightKind::Point)], lo * 1000.0, hi * 1000.0, 0.001)[0].clone();
        assert!((mm.power / near.power - 1.0).abs() < 1e-9);
    }

    #[test]
    fn view_camera_frames_the_parts_and_aims_at_their_middle() {
        let b = make_box(2.0, 1.0, 1.0, 1);
        let cam = SceneCamera { place: CamPlace::View("front"), ..Default::default() };
        let r = resolve_camera(&cam, &[&b], 1.0);
        assert!(r.target.len() < 1e-9, "{:?}", r.target);
        assert!(r.eye.y < -1.0 && r.eye.x.abs() < 1e-9, "{:?}", r.eye);
        let top = SceneCamera { place: CamPlace::View("top"), ortho: true, ..Default::default() };
        let r = resolve_camera(&top, &[&b], 1.0);
        let h = r.ortho.unwrap();
        assert!(h > 2.0 && h < 2.4, "{h}");
    }

    #[test]
    fn presets_replace_each_other_and_keep_hand_made_lights() {
        let mut s = Stage::default();
        s.set_light(SceneLight::new("mine", LightKind::Spot));
        assert_eq!(s.apply_light_preset("studio").unwrap(), 3);
        s.apply_light_preset("outdoor").unwrap();
        let names: Vec<&str> = s.lights.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["mine", "sun", "sky"]);
        assert!(s.apply_light_preset("disco").unwrap_err().contains("presets: studio, product"));
        assert!(s.remove_light("nope").unwrap_err().contains("lights: mine, sun, sky"));
        s.apply_light_preset("none").unwrap();
        assert!(s.lights.is_empty());
    }

    #[test]
    fn env_sampling_matches_its_pdf() {
        // one bright pixel: samples land on it, and the pdf integrates to ~1 over the sphere
        let (w, h) = (16, 8);
        let mut rgb = vec![0.1f32; w * h * 3];
        let i = (2 * w + 5) * 3;
        rgb[i..i + 3].copy_from_slice(&[50.0, 50.0, 50.0]);
        let map = load_env_map("t.hdr", &crate::hdr::encode(w, h, &rgb, true)).unwrap();
        let (d, pdf) = map.sample(0.5, 0.5, 0.0).unwrap();
        assert_eq!(map.pixel_of(d, 0.0), (5, 2));
        assert!((map.pdf(d, 0.0) / pdf - 1.0).abs() < 1e-6);
        let n = 200;
        let mut integral = 0.0;
        for a in 0..n {
            for b in 0..2 * n {
                let theta = std::f64::consts::PI * (a as f64 + 0.5) / n as f64;
                let phi = std::f64::consts::TAU * (b as f64 + 0.5) / (2 * n) as f64;
                let d = Vec3::new(theta.sin() * phi.cos(), theta.sin() * phi.sin(), theta.cos());
                integral += map.pdf(d, 0.3) * theta.sin() * (std::f64::consts::PI / n as f64) * (std::f64::consts::TAU / (2 * n) as f64);
            }
        }
        assert!((integral - 1.0).abs() < 0.02, "{integral}");
    }
}
