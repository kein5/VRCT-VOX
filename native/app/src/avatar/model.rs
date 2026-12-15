//! Validate the selected bytes once. The loader only sees the rewritten in-memory GLB.
use serde_json::Value;
use std::collections::HashMap;
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

const LIMIT: u64 = 256 * 1024 * 1024;
#[derive(Debug, PartialEq)]
#[repr(u8)]
pub enum Error {
    Missing = 10,
    Size,
    Read,
    Invalid,
    External,
    Images,
    Display,
}
use Error::*;

pub struct Morph {
    pub node: usize,
    pub index: usize,
    pub weight: f32,
}

// VRM 0 stores Unity keyframes as time, value, incoming slope and outgoing slope.
struct Key {
    time: f32,
    value: f32,
    incoming: f32,
    outgoing: f32,
}

fn read_curve(curve: &Value) -> Option<Vec<Key>> {
    let values = curve.as_array()?;
    if values.is_empty() || !values.len().is_multiple_of(4) {
        return None;
    }
    let number = |v: &Value| v.as_f64().map(|n| n as f32).filter(|n| n.is_finite());
    let mut keys = Vec::with_capacity(values.len() / 4);
    for k in values.chunks_exact(4) {
        keys.push(Key {
            time: number(&k[0])?,
            value: number(&k[1])?,
            incoming: number(&k[2])?,
            outgoing: number(&k[3])?,
        });
    }
    keys.sort_by(|a, b| a.time.total_cmp(&b.time));
    keys.dedup_by(|a, b| a.time == b.time);
    Some(keys)
}

struct Range {
    input: f32,
    output: f32,
    curve: Vec<Key>,
}

impl Range {
    fn evaluate(&self, x: f32) -> f32 {
        let i = self.curve.partition_point(|key| key.time <= x);
        let (before, after) = self.curve.split_at(i);
        match (before.last(), after.first()) {
            (None, None) => x,
            (Some(key), None) | (None, Some(key)) => key.value,
            (Some(a), Some(b)) => {
                // Cubic Hermite interpolation. Slopes are per unit of key time.
                let span = b.time - a.time;
                let t = (x - a.time) / span;
                let u = 1. - t;
                a.value * (1. + 2. * t) * u * u
                    + b.value * (1. + 2. * u) * t * t
                    + span * t * u * (u * a.outgoing - t * b.incoming)
            }
        }
    }

    fn map(&self, degrees: f32) -> f32 {
        let x = (degrees.abs() / self.input).min(1.);
        degrees.signum() * self.evaluate(x) * self.output
    }
}

pub struct LookAt {
    pub expression: bool,
    inner: Range,
    outer: Range,
    up: Range,
    down: Range,
}

impl LookAt {
    fn read(look: &Value, groups: &Value, legacy: bool) -> Self {
        let mode = if legacy { "lookAtTypeName" } else { "type" };
        let expression = match look[mode].as_str() {
            Some("bone" | "Bone") => false,
            Some("expression" | "BlendShape" | "blendShape") => true,
            _ => ["lookLeft", "lookRight", "lookUp", "lookDown"]
                .iter()
                .any(|k| groups.get(*k).is_some()),
        };
        let (input, output) = if legacy {
            ("xRange", "yRange")
        } else {
            ("inputMaxValue", "outputScale")
        };
        let range = |direction: &str| {
            let prefix = if legacy { "lookAt" } else { "rangeMap" };
            let key = format!("{prefix}{direction}");
            let range_number = |name: &str| {
                look[&key][name]
                    .as_f64()
                    .map(|v| v as f32)
                    .filter(|v| v.is_finite())
            };
            let curve = if legacy {
                read_curve(&look[&key]["curve"]).unwrap_or_default()
            } else {
                Vec::new()
            };
            let input = range_number(input).unwrap_or(90.);
            Range {
                input: if !curve.is_empty() {
                    input.max(0.001)
                } else if input > 0. {
                    input
                } else {
                    90.
                },
                curve,
                output: range_number(output)
                    .filter(|v| *v >= 0.)
                    .unwrap_or(if expression { 1. } else { 10. }),
            }
        };
        Self {
            expression,
            inner: range("HorizontalInner"),
            outer: range("HorizontalOuter"),
            up: range("VerticalUp"),
            down: range("VerticalDown"),
        }
    }

    // Both inputs are in degrees, positive towards the model's left and up.
    // Expression gaze uses the outer range for both horizontal directions.
    pub fn map(&self, yaw: f32, pitch: f32, left: bool) -> (f32, f32) {
        let horizontal = if self.expression || left == (yaw > 0.) {
            &self.outer
        } else {
            &self.inner
        };
        let vertical = if pitch > 0. { &self.up } else { &self.down };
        (horizontal.map(yaw), vertical.map(pitch))
    }
}

pub struct Model {
    pub look: LookAt,
    pub morphs: HashMap<String, Vec<Morph>>,
    pub bytes: Vec<u8>,
    pub head: usize,
    pub bones: HashMap<String, usize>,
    pub groups: Value,
    pub legacy: bool,
}

pub fn load(path: &str) -> Result<Model, Error> {
    let p = Path::new(path);
    if path.is_empty() || !astarot_core::controller::talk_ai::valid_avatar_model(path) {
        return Err(Invalid);
    }
    let meta = p.metadata().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Missing,
        _ => Read,
    })?;
    if !meta.is_file() {
        return Err(Read);
    }
    if meta.len() > LIMIT {
        return Err(Size);
    }
    let mut bytes = Vec::new();
    File::open(p)
        .map_err(|_| Read)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Read)?;
    if bytes.len() as u64 > LIMIT {
        return Err(Size);
    }
    parse(&bytes)
}

fn number(v: &Value) -> Result<usize, Error> {
    v.as_u64().and_then(|n| n.try_into().ok()).ok_or(Invalid)
}
fn word(bytes: &[u8], i: usize) -> Result<usize, Error> {
    Ok(u32::from_le_bytes(
        bytes
            .get(i..i + 4)
            .ok_or(Invalid)?
            .try_into()
            .map_err(|_| Invalid)?,
    ) as usize)
}
fn textures(j: &Value, data: &[u8]) -> Result<(), Error> {
    let buffers = j["buffers"].as_array().ok_or(Invalid)?;
    if buffers.len() != 1 || buffers[0].get("uri").is_some() {
        return Err(External);
    }
    if number(&buffers[0]["byteLength"])? > data.len() {
        return Err(Invalid);
    }
    let mut total = 0u64;
    for im in j["images"].as_array().into_iter().flatten() {
        if im.get("uri").is_some() {
            return Err(External);
        }
        let view = &j["bufferViews"][number(&im["bufferView"])?];
        if number(&view["buffer"])? != 0 {
            return Err(Invalid);
        }
        let offset = view.get("byteOffset").map(number).transpose()?.unwrap_or(0);
        let end = offset
            .checked_add(number(&view["byteLength"])?)
            .ok_or(Invalid)?;
        let bytes = data.get(offset..end).ok_or(Invalid)?;
        let fmt = image::guess_format(bytes).map_err(|_| Invalid)?;
        if !matches!(fmt, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
            return Err(Invalid);
        }
        let (w, h) = image::ImageReader::with_format(Cursor::new(bytes), fmt)
            .into_dimensions()
            .map_err(|_| Invalid)?;
        total = add_pixels(total, w, h)?;
    }
    Ok(())
}

fn add_pixels(mut total: u64, w: u32, h: u32) -> Result<u64, Error> {
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
        return Err(Images);
    }
    total += u64::from(w) * u64::from(h);
    if total > 134_217_728 {
        return Err(Images);
    }
    Ok(total)
}

fn alias(name: &str) -> &str {
    match name {
        "joy" => "happy",
        "sorrow" => "sad",
        "fun" => "relaxed",
        "a" => "aa",
        "i" => "ih",
        "u" => "ou",
        "e" => "ee",
        "o" => "oh",
        "blink_l" => "blinkLeft",
        "blink_r" => "blinkRight",
        "lookup" => "lookUp",
        "lookdown" => "lookDown",
        "lookleft" => "lookLeft",
        "lookright" => "lookRight",
        other => other,
    }
}
fn parse(bytes: &[u8]) -> Result<Model, Error> {
    if !bytes.starts_with(b"glTF")
        || word(bytes, 4)? != 2
        || word(bytes, 8)? != bytes.len()
        || bytes.get(16..20) != Some(b"JSON")
    {
        return Err(Invalid);
    }
    let end = 20 + word(bytes, 12)?;
    let mut j: Value =
        serde_json::from_slice(bytes.get(20..end).ok_or(Invalid)?).map_err(|_| Invalid)?;
    let data = bytes.get(end + 8..).ok_or(Invalid)?;
    if bytes.get(end + 4..end + 8) != Some(b"BIN\0") || word(bytes, end)? != data.len() {
        return Err(Invalid);
    }
    textures(&j, data)?;
    let legacy = j["extensions"].get("VRM").is_some();
    let vrm = &j["extensions"][if legacy { "VRM" } else { "VRMC_vrm" }];
    let human = &vrm["humanoid"]["humanBones"];
    let mut bones = HashMap::new();
    let mut groups = serde_json::json!({});
    if legacy {
        for b in human.as_array().ok_or(Invalid)? {
            bones.insert(
                b["bone"].as_str().ok_or(Invalid)?.to_owned(),
                number(&b["node"])?,
            );
        }
        for g in vrm["blendShapeMaster"]["blendShapeGroups"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some(k) = g["presetName"].as_str().filter(|k| *k != "unknown") {
                groups[alias(k)] = g.clone()
            }
        }
    } else {
        for (k, b) in human.as_object().ok_or(Invalid)? {
            bones.insert(k.clone(), number(&b["node"])?);
        }
        if let Some(presets) = vrm["expressions"]["preset"].as_object() {
            groups = Value::Object(presets.clone())
        }
    }
    let look = LookAt::read(
        &vrm[if legacy { "firstPerson" } else { "lookAt" }],
        &groups,
        legacy,
    );
    let head = *bones.get("head").ok_or(Invalid)?;
    let nodes = j["nodes"].as_array_mut().ok_or(Invalid)?;
    if head >= nodes.len() {
        return Err(Invalid);
    }
    // Names need not be unique. Preserve each node's index through Bevy's scene spawn.
    for (i, n) in nodes.iter_mut().enumerate() {
        n.as_object_mut()
            .ok_or(Invalid)?
            .insert("name".into(), format!("vrmNode{i}").into());
    }
    let mut by_mesh: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if let Some(mesh) = n.get("mesh") {
            by_mesh.entry(number(mesh)?).or_default().push(i);
        }
    }
    let mut morphs = HashMap::new();
    for (name, group) in groups.as_object().ok_or(Invalid)? {
        let mut rows = Vec::new();
        for b in group[if legacy { "binds" } else { "morphTargetBinds" }]
            .as_array()
            .into_iter()
            .flatten()
        {
            let index = number(&b["index"])?;
            let weight = b["weight"].as_f64().ok_or(Invalid)? / if legacy { 100. } else { 1. };
            if !(0.0..=1.0).contains(&weight) {
                return Err(Invalid);
            }
            let target = number(&b[if legacy { "mesh" } else { "node" }])?;
            let bound = if legacy {
                by_mesh.get(&target).ok_or(Invalid)?.as_slice()
            } else {
                std::slice::from_ref(&target)
            };
            for &node in bound {
                let mesh = number(&j["nodes"][node]["mesh"])?;
                let primitives = j["meshes"][mesh]["primitives"].as_array().ok_or(Invalid)?;
                if primitives.is_empty()
                    || primitives.iter().any(|p| p["targets"].get(index).is_none())
                {
                    return Err(Invalid);
                }
                rows.push(Morph {
                    node,
                    index,
                    weight: weight as f32,
                });
            }
        }
        morphs.insert(name.clone(), rows);
    }
    if !legacy {
        for (i, material) in j["materials"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .enumerate()
        {
            material
                .as_object_mut()
                .ok_or(Invalid)?
                .insert("name".into(), format!("vrmMaterial{i}").into());
        }
    }
    let mut out = bytes[..20].to_vec();
    serde_json::to_writer(&mut out, &j).map_err(|_| Invalid)?;
    while !out.len().is_multiple_of(4) {
        out.push(b' ')
    }
    let len = out.len() as u32 - 20;
    out[12..16].copy_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&bytes[end..]);
    let len = out.len() as u32;
    out[8..12].copy_from_slice(&len.to_le_bytes());
    Ok(Model {
        look,
        morphs,
        bytes: out,
        head,
        bones,
        groups,
        legacy,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn image_limits_apply_to_the_whole_model() {
        let first = add_pixels(0, 8192, 8192).unwrap();
        let full = add_pixels(first, 8192, 8192).unwrap();
        assert_eq!(add_pixels(full, 1, 1), Err(Images));
        assert_eq!(add_pixels(0, 8193, 1), Err(Images));
        assert_eq!(add_pixels(0, 1, 0), Err(Images));
    }

    #[test]
    fn rejects_external_and_overflowing_views_before_loading() {
        assert_eq!(
            textures(&json!({"buffers":[{"uri":"file:other"}]}), &[]),
            Err(External)
        );
        let mut doc =
            json!({"buffers":[{"byteLength":0}],"images":[{"uri":"https://example.invalid"}]});
        assert_eq!(textures(&doc, &[]), Err(External));
        doc["images"] = json!([{"bufferView":0}]);
        doc["bufferViews"] = json!([{"buffer":0,"byteOffset":u64::MAX,"byteLength":2}]);
        assert_eq!(textures(&doc, &[]), Err(Invalid));
        assert!(matches!(parse(b"glTF"), Err(Invalid)));
    }
}

#[cfg(test)]
fn glb(doc: &Value) -> Vec<u8> {
    let mut data = doc.to_string();
    while !data.len().is_multiple_of(4) {
        data.push(' ');
    }
    let mut bytes = b"glTF".to_vec();
    for n in [2, 28 + data.len() as u32, data.len() as u32] {
        bytes.extend(n.to_le_bytes());
    }
    bytes.extend(b"JSON");
    bytes.extend(data.as_bytes());
    bytes.extend(b"\0\0\0\0BIN\0");
    bytes
}

#[test]
fn rejects_non_object_materials() {
    let doc = serde_json::json!({"extensions":{"VRMC_vrm":{"humanoid":{"humanBones":{"head":{"node":0}}}}},"nodes":[{}],"buffers":[{"byteLength":0}],"materials":[false]});
    assert!(matches!(parse(&glb(&doc)), Err(Invalid)));
}

#[test]
fn a_saved_relative_path_reaches_the_local_filesystem() {
    let relative = "nonexistent-partner-for-avatar-test.vrm";
    assert!(astarot_core::controller::talk_ai::valid_avatar_model(
        relative
    ));
    assert!(matches!(load(relative), Err(Missing)));
    for bad in [
        "//host/share.vrm",
        r"\\host\share.vrm",
        " model.vrm",
        "model.vrm/",
        "https://host/file.vrm",
    ] {
        assert!(!astarot_core::controller::talk_ai::valid_avatar_model(bad));
        assert!(matches!(load(bad), Err(Invalid)));
    }
}

#[test]
fn gaze_uses_the_declared_mode_and_directional_ranges() {
    let mut spec = serde_json::json!({"type":"bone",
        "rangeMapHorizontalOuter":{"inputMaxValue":30,"outputScale":12,"curve":[0,0,0,0,1,0,0,0]},
        "rangeMapHorizontalInner":{"inputMaxValue":60,"outputScale":8},
        "rangeMapVerticalUp":{"inputMaxValue":30,"outputScale":4},
        "rangeMapVerticalDown":{"inputMaxValue":45,"outputScale":9}});
    let bone = LookAt::read(&spec, &serde_json::json!({"lookLeft":{}}), false);
    assert!(!bone.expression);
    assert_eq!(bone.map(30., 15., true), (12., 2.));
    assert_eq!(bone.map(30., -90., false), (4., -9.));
    assert_eq!(bone.map(-30., 0., true), (-4., 0.));
    spec["type"] = "expression".into();
    spec["rangeMapHorizontalOuter"]["outputScale"] = 0.5.into();
    let expressions = LookAt::read(&spec, &Value::Null, false);
    assert!(expressions.expression);
    assert_eq!(expressions.map(-15., 0., true), (-0.25, 0.));
    assert_eq!(expressions.map(90., 0., false), (0.5, 0.));
}

#[test]
fn legacy_first_person_selects_bones_or_blend_shapes_and_their_ranges() {
    let mut first = serde_json::json!({
        "lookAtTypeName":"Bone",
        "lookAtHorizontalOuter":{"xRange":60,"yRange":30},
        "lookAtHorizontalInner":{"xRange":60,"yRange":8},
        "lookAtVerticalUp":{"xRange":20,"yRange":12},
        "lookAtVerticalDown":{"xRange":40,"yRange":16}
    });
    let legacy = |first: &Value| {
        let doc = serde_json::json!({"extensions":{"VRM":{
            "humanoid":{"humanBones":[{"bone":"head","node":0}]},
            "firstPerson":first,
            "blendShapeMaster":{"blendShapeGroups":[{"presetName":"lookleft"}]}
        }},"nodes":[{}],"buffers":[{"byteLength":0}]});
        parse(&glb(&doc)).unwrap().look
    };
    let bone = legacy(&first);
    assert!(!bone.expression);
    assert_eq!(bone.map(90., 10., true), (30., 6.));
    assert_eq!(bone.map(30., -20., false), (4., -8.));
    first["lookAtHorizontalOuter"]["curve"] = serde_json::json!([0, 0, 0, 0, 1, 1, 0, 0]);
    first["lookAtHorizontalInner"]["curve"] =
        serde_json::json!([0, 0, 0, 2, 0.5, 1, 0, 0, 1, 1, 0, 0]);
    first["lookAtVerticalUp"]["curve"] = serde_json::json!([0, 0, 0, 0, 1, 1, 2, 0]);
    first["lookAtVerticalDown"]["curve"] = serde_json::json!([0, 0, 0, 0, 1, 1, 0, 0]);
    let curved = legacy(&first);
    assert_eq!(curved.map(15., 10., true), (4.6875, 3.));
    assert_eq!(curved.map(-15., -10., true), (-5., -2.5));
    assert_eq!(curved.map(-90., -50., false), (-30., -16.));
    first["lookAtVerticalUp"]["xRange"] = 0.into();
    assert_eq!(legacy(&first).map(0., 0.0005, true).1, 3.);
    first["lookAtTypeName"] = "BlendShape".into();
    first["lookAtHorizontalOuter"]["yRange"] = 0.8.into();
    let face = legacy(&first);
    assert!(face.expression);
    assert_eq!(face.map(-15., 0., true), (-0.125, 0.));
    first["lookAtHorizontalOuter"]["curve"] = serde_json::json!([1, 2, 3]);
    assert_eq!(legacy(&first).map(-15., 0., true), (-0.2, 0.));
}
