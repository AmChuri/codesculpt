//! `camera()`, `light()`, `lights()` and `world()`: the scene's camera, lights and world
//! (see `codesculpt_core::stage`). They set the scene; they make no geometry.

use crate::pipeline::Val;
use codesculpt_core::math::Vec3;
use codesculpt_core::stage::{AreaShape, CamPlace, LightKind, SceneCamera, SceneLight, World, WorldKind, CAMERA_VIEWS, LIGHT_PRESETS, WORLD_PRESETS};
use codesculpt_core::Scene;
use std::collections::HashMap;

pub(crate) const CAMERA_KW: &[&str] = &["at", "look", "view", "dir", "fov", "up", "ortho", "scale", "part"];
pub(crate) const LIGHT_KW: &[&str] = &["kind", "at", "look", "dir", "power", "strength", "color", "size", "shape", "angle", "name"];
pub(crate) const LIGHTS_KW: &[&str] = &["preset", "name"];
pub(crate) const WORLD_KW: &[&str] = &["preset", "color", "strength", "hdri", "rotate", "backdrop"];

fn num(v: &Val, ctx: &str, arg: &str) -> Result<f64, String> {
    let x = v.as_num(&format!("{ctx}: {arg}"))?;
    if x.is_finite() {
        Ok(x)
    } else {
        Err(format!("{ctx}: {arg} must be a finite number"))
    }
}

fn vec3(v: &Val, ctx: &str, arg: &str) -> Result<Vec3, String> {
    match v {
        Val::List(items) if items.len() == 3 => Ok(Vec3::new(num(&items[0], ctx, arg)?, num(&items[1], ctx, arg)?, num(&items[2], ctx, arg)?)),
        _ => Err(format!("{ctx}: {arg} must be a point (x, y, z)")),
    }
}

fn dir3(v: &Val, ctx: &str, arg: &str) -> Result<Vec3, String> {
    let d = vec3(v, ctx, arg)?;
    if d.len_sq() < 1e-24 {
        return Err(format!("{ctx}: {arg} must not be (0, 0, 0)"));
    }
    Ok(d)
}

fn rgb(v: &Val, ctx: &str) -> Result<[f64; 3], String> {
    let c = match v {
        Val::List(items) if items.len() == 3 || items.len() == 4 => [num(&items[0], ctx, "color")?, num(&items[1], ctx, "color")?, num(&items[2], ctx, "color")?],
        _ => return Err(format!("{ctx}: color must be (r, g, b) with channels 0..1")),
    };
    if c.iter().any(|&x| !(0.0..=1.0).contains(&x)) {
        return Err(format!("{ctx}: color channels are 0..1, got ({}, {}, {}) (divide 0-255 values by 255)", c[0], c[1], c[2]));
    }
    Ok(c)
}

fn text<'a>(v: &'a Val, ctx: &str, arg: &str) -> Result<&'a str, String> {
    match v {
        Val::Str(s) | Val::BareAxis(s) => Ok(s.as_str()),
        _ => Err(format!("{ctx}: {arg} must be a string")),
    }
}

fn flag(v: &Val, ctx: &str, arg: &str) -> Result<bool, String> {
    v.as_bool(&format!("{ctx}: {arg}"))
}

/// `camera("hero")`, `camera(dir=(1,-1,0.6))`, `camera((x,y,z), (x,y,z), fov=35)`,
/// `camera("top", ortho=true)`, `camera(part="lid")`.
pub(crate) fn eval_camera(scene: &mut Scene, pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<Val, String> {
    if pos.len() > 2 {
        return Err(format!("{ctx}: takes at most 2 positional arguments (a view name or at, then look)"));
    }
    let mut cam = SceneCamera::default();
    let mut place: Option<(CamPlace, &str)> = None;
    let mut set = |p: CamPlace, what: &'static str| -> Result<(), String> {
        if let Some((_, had)) = &place {
            return Err(format!("{ctx}: give one of at=, dir= or a view name, not both {had} and {what}"));
        }
        place = Some((p, what));
        Ok(())
    };
    let view_of = |s: &str| -> Result<CamPlace, String> {
        let v = s.trim().to_ascii_lowercase();
        CAMERA_VIEWS
            .iter()
            .find(|n| **n == v)
            .map(|n| CamPlace::View(n))
            .ok_or_else(|| format!("{ctx}: unknown view '{s}' (views: {})", CAMERA_VIEWS.join(", ")))
    };
    match pos.first() {
        Some(Val::Str(s)) | Some(Val::BareAxis(s)) => set(view_of(s)?, "a view name")?,
        Some(v) => set(CamPlace::At(vec3(v, ctx, "at")?), "at")?,
        None => {}
    }
    if let Some(v) = kw.get("at") {
        set(CamPlace::At(vec3(v, ctx, "at")?), "at")?;
    }
    if let Some(v) = kw.get("view") {
        set(view_of(text(v, ctx, "view")?)?, "a view name")?;
    }
    if let Some(v) = kw.get("dir") {
        set(CamPlace::Dir(dir3(v, ctx, "dir")?), "dir")?;
    }
    if let Some((p, _)) = place {
        cam.place = p;
    }
    if pos.len() > 1 && kw.contains_key("look") {
        return Err(format!("{ctx}: look given twice (second positional and look=)"));
    }
    if let Some(v) = pos.get(1).or_else(|| kw.get("look")) {
        cam.look = Some(vec3(v, ctx, "look")?);
    }
    if let Some(v) = kw.get("fov") {
        let f = num(v, ctx, "fov")?;
        if !(1.0..=170.0).contains(&f) {
            return Err(format!("{ctx}: fov is the vertical view angle in degrees, 1..170, got {f}"));
        }
        cam.fov = f;
    }
    if let Some(v) = kw.get("up") {
        cam.up = dir3(v, ctx, "up")?;
    }
    if let Some(v) = kw.get("scale") {
        let s = num(v, ctx, "scale")?;
        if s <= 0.0 {
            return Err(format!("{ctx}: scale (orthographic view height) must be > 0, got {s}"));
        }
        cam.scale = Some(s);
        cam.ortho = true;
    }
    if let Some(v) = kw.get("ortho") {
        cam.ortho = flag(v, ctx, "ortho")?;
        if !cam.ortho && cam.scale.is_some() {
            return Err(format!("{ctx}: scale= is the orthographic view height; drop it or set ortho=true"));
        }
    }
    if let Some(v) = kw.get("part") {
        let p = text(v, ctx, "part")?;
        if scene.get_part(p).is_err() {
            return Err(format!("{ctx}: part '{p}' does not exist (parts: {})", part_list(scene)));
        }
        cam.part = Some(p.to_string());
    }
    if let (CamPlace::At(at), Some(look)) = (&cam.place, cam.look) {
        if (look - *at).len_sq() < 1e-24 {
            return Err(format!("{ctx}: at and look are the same point"));
        }
    }
    scene.stage.camera = Some(cam);
    Ok(Val::Bool(true))
}

fn part_list(scene: &Scene) -> String {
    let names = scene.part_names();
    if names.is_empty() {
        "none".into()
    } else {
        names.join(", ")
    }
}

/// `light("area", at=(x,y,z), look=, power=, color=, size=, angle=, name=)`; `seq` numbers the
/// lights of this run (`light1`, `light2` ...) so a re-run replaces them instead of adding more.
pub(crate) fn eval_light(scene: &mut Scene, pos: &[Val], kw: &HashMap<String, Val>, ctx: &str, seq: &mut usize) -> Result<Val, String> {
    if pos.len() > 3 {
        return Err(format!("{ctx}: takes at most 3 positional arguments (kind, at, look)"));
    }
    let kind_s = match pos.first().or_else(|| kw.get("kind")) {
        Some(v) => text(v, ctx, "kind")?,
        None => return Err(format!("{ctx}: missing light kind ({})", LightKind::NAMES)),
    };
    let kind = LightKind::parse(kind_s).ok_or_else(|| format!("{ctx}: unknown light kind '{kind_s}' (kinds: {})", LightKind::NAMES))?;
    let name = match kw.get("name") {
        Some(v) => {
            let n = text(v, ctx, "name")?.trim();
            if n.is_empty() || n.contains(':') {
                return Err(format!("{ctx}: name must be a non-empty word without ':'"));
            }
            n.to_string()
        }
        None => {
            *seq += 1;
            format!("light{seq}")
        }
    };
    let mut l = SceneLight::new(name, kind);
    if pos.len() > 1 && kw.contains_key("at") {
        return Err(format!("{ctx}: at given twice (second positional and at=)"));
    }
    if pos.len() > 2 && kw.contains_key("look") {
        return Err(format!("{ctx}: look given twice (third positional and look=)"));
    }
    if let Some(v) = pos.get(1).or_else(|| kw.get("at")) {
        l.at = Some(vec3(v, ctx, "at")?);
    }
    if let Some(v) = pos.get(2).or_else(|| kw.get("look")) {
        l.look = Some(vec3(v, ctx, "look")?);
    }
    if let Some(v) = kw.get("dir") {
        if l.at.is_some() {
            return Err(format!("{ctx}: give at= or dir=, not both"));
        }
        l.dir = Some(dir3(v, ctx, "dir")?);
    }
    if let (Some(at), Some(look)) = (l.at, l.look) {
        if (look - at).len_sq() < 1e-24 {
            return Err(format!("{ctx}: at and look are the same point"));
        }
    }
    let power = match (kw.get("power"), kw.get("strength")) {
        (Some(_), Some(_)) => return Err(format!("{ctx}: give power= or strength=, not both")),
        (Some(v), None) => Some((num(v, ctx, "power")?, "power")),
        (None, Some(v)) => Some((num(v, ctx, "strength")?, "strength")),
        (None, None) => None,
    };
    if let Some((p, arg)) = power {
        if p < 0.0 {
            return Err(format!("{ctx}: {arg} must be >= 0, got {p}"));
        }
        l.power = Some(p);
    }
    if let Some(v) = kw.get("color") {
        l.color = rgb(v, ctx)?;
    }
    if let Some(v) = kw.get("shape") {
        l.shape = match text(v, ctx, "shape")?.trim().to_ascii_lowercase().as_str() {
            "rect" | "square" | "rectangle" => AreaShape::Rect,
            "disc" | "disk" | "circle" => AreaShape::Disc,
            other => return Err(format!("{ctx}: unknown shape '{other}' (shapes: rect, disc)")),
        };
        if kind != LightKind::Area {
            return Err(format!("{ctx}: shape= is for area lights"));
        }
    }
    if let Some(v) = kw.get("size") {
        if kind == LightKind::Sun {
            return Err(format!("{ctx}: a sun has no size; angle= sets how soft its shadows are (degrees)"));
        }
        let s = match v {
            Val::List(items) if items.len() == 2 && kind == LightKind::Area => [num(&items[0], ctx, "size")?, num(&items[1], ctx, "size")?],
            Val::List(_) => return Err(format!("{ctx}: size must be a number{}", if kind == LightKind::Area { " or (w, h)" } else { " (soft radius)" })),
            v => {
                let x = num(v, ctx, "size")?;
                [x, x]
            }
        };
        if s.iter().any(|&x| x < 0.0) || (kind == LightKind::Area && s.iter().any(|&x| x <= 0.0)) {
            return Err(format!("{ctx}: size must be > 0"));
        }
        l.size = Some(s);
    }
    if let Some(v) = kw.get("angle") {
        let a = num(v, ctx, "angle")?;
        match kind {
            LightKind::Spot if a > 0.0 && a < 180.0 => {}
            LightKind::Sun if (0.0..=45.0).contains(&a) => {}
            LightKind::Spot => return Err(format!("{ctx}: angle is the spot's full cone in degrees, 0..180, got {a}")),
            LightKind::Sun => return Err(format!("{ctx}: angle is the sun's angular size in degrees, 0..45, got {a}")),
            _ => return Err(format!("{ctx}: angle= is for spot and sun lights")),
        }
        l.angle = Some(a);
    }
    scene.stage.set_light(l);
    Ok(Val::Bool(true))
}

/// `lights("studio")`: a named rig scaled to the parts (replaces the lights of an earlier preset).
pub(crate) fn eval_lights(scene: &mut Scene, pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<Val, String> {
    let name = match pos.first().or_else(|| kw.get("preset")).or_else(|| kw.get("name")) {
        Some(v) => text(v, ctx, "preset")?,
        None => return Err(format!("{ctx}: missing preset ({LIGHT_PRESETS})")),
    };
    let n = scene.stage.apply_light_preset(name).map_err(|e| format!("{ctx}: {e}"))?;
    Ok(Val::Num(n as f64))
}

/// `world("sky")`, `world(color=(r,g,b), strength=1, backdrop=true)`,
/// `world(hdri="studio.hdr", strength=1, rotate=0, backdrop=true)`.
pub(crate) fn eval_world(scene: &mut Scene, pos: &[Val], kw: &HashMap<String, Val>, ctx: &str) -> Result<Val, String> {
    if pos.len() > 1 {
        return Err(format!("{ctx}: takes at most 1 positional argument (a preset, a colour or an .hdr file)"));
    }
    let mut hdri = kw.get("hdri").map(|v| text(v, ctx, "hdri")).transpose()?.map(str::to_string);
    let mut color = kw.get("color").map(|v| rgb(v, ctx)).transpose()?;
    let mut preset = kw.get("preset").map(|v| text(v, ctx, "preset")).transpose()?.map(str::to_string);
    match pos.first() {
        Some(Val::List(_)) if color.is_none() => color = Some(rgb(&pos[0], ctx)?),
        Some(v @ (Val::Str(_) | Val::BareAxis(_))) => {
            let s = text(v, ctx, "preset")?;
            let lower = s.to_ascii_lowercase();
            if lower.ends_with(".hdr") || lower.ends_with(".exr") || lower.ends_with(".pic") {
                if hdri.is_some() {
                    return Err(format!("{ctx}: hdri given twice"));
                }
                hdri = Some(s.to_string());
            } else if preset.is_none() {
                preset = Some(s.to_string());
            } else {
                return Err(format!("{ctx}: preset given twice"));
            }
        }
        Some(_) => return Err(format!("{ctx}: the first argument is a preset ({WORLD_PRESETS}), a colour (r, g, b) or an .hdr file")),
        None => {}
    }
    let mut world = match (&preset, &hdri) {
        (Some(_), Some(_)) => return Err(format!("{ctx}: give a preset or hdri=, not both")),
        (Some(p), None) => World::preset(p).ok_or_else(|| format!("{ctx}: unknown world preset '{p}' (presets: {WORLD_PRESETS}; or color=, hdri=)"))?,
        (None, Some(path)) => {
            if path.to_ascii_lowercase().ends_with(".exr") {
                return Err(format!("{ctx}: OpenEXR (.exr) is not supported: save the map as Radiance .hdr"));
            }
            let bytes = scene.load_asset_bytes(path).map_err(|e| format!("{ctx}: {e}"))?;
            let map = codesculpt_core::stage::load_env_map(path, &bytes).map_err(|e| format!("{ctx}: {path}: {e}"))?;
            World { kind: WorldKind::Hdri(map), color: None, strength: 1.0, rotate: 0.0, backdrop: true }
        }
        (None, None) if color.is_some() => World { kind: WorldKind::Color, color: None, strength: 1.0, rotate: 0.0, backdrop: true },
        (None, None) => World::preset("studio").expect("studio preset"),
    };
    if let Some(c) = color {
        if matches!(world.kind, WorldKind::Studio(_) | WorldKind::Sky) {
            return Err(format!("{ctx}: color= is for a colour or HDRI world, not the '{}' preset", preset.as_deref().unwrap_or("studio")));
        }
        world.color = Some(c);
    }
    if let Some(v) = kw.get("strength") {
        let s = num(v, ctx, "strength")?;
        if s < 0.0 {
            return Err(format!("{ctx}: strength must be >= 0, got {s}"));
        }
        world.strength = s;
    }
    if let Some(v) = kw.get("rotate") {
        if !matches!(world.kind, WorldKind::Hdri(_)) {
            return Err(format!("{ctx}: rotate= turns an HDRI (hdri=\"x.hdr\")"));
        }
        world.rotate = num(v, ctx, "rotate")?;
    }
    if let Some(v) = kw.get("backdrop") {
        world.backdrop = flag(v, ctx, "backdrop")?;
    }
    scene.stage.world = Some(world);
    Ok(Val::Bool(true))
}

/// `del("light:key")`, `del("light:*")`, `del("camera")`, `del("world")`: `Some` when `target`
/// names stage items (a part with the name `camera` or `world` is removed as a part instead).
pub(crate) fn del_stage(scene: &mut Scene, target: &str) -> Option<Result<(), String>> {
    if let Some(name) = target.strip_prefix("light:") {
        return Some(scene.stage.remove_light(name.trim()));
    }
    if scene.get_part(target).is_ok() {
        return None;
    }
    match target {
        // like `lights`, removing what is not there is fine, so a script can be run again
        "camera" => {
            scene.stage.camera = None;
            Some(Ok(()))
        }
        "world" => {
            scene.stage.world = None;
            Some(Ok(()))
        }
        "lights" => {
            scene.stage.lights.clear();
            Some(Ok(()))
        }
        _ => None,
    }
}
