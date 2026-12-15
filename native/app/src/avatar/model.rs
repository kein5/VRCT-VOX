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

pub struct Model {
    pub morphs: HashMap<String, Vec<Morph>>,
    pub bytes: Vec<u8>,
    pub head: usize,
    pub bones: HashMap<String, usize>,
    pub groups: Value,
    pub legacy: bool,
}

pub fn load(path: &str) -> Result<Model, Error> {
    let p = Path::new(path);
    if !p.is_absolute()
        || path.starts_with("\\\\")
        || path.starts_with("//")
        || path.chars().count() > 1024
        || path.chars().any(char::is_control)
        || !p.extension().is_some_and(|v| v.eq_ignore_ascii_case("vrm"))
    {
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

#[test]
fn rejects_non_object_materials() {
    let doc = serde_json::json!({"extensions":{"VRMC_vrm":{"humanoid":{"humanBones":{"head":{"node":0}}}}},"nodes":[{}],"buffers":[{"byteLength":0}],"materials":[false]});
    let data = doc.to_string();
    let mut bytes = b"glTF".to_vec();
    for n in [2, 28 + data.len() as u32, data.len() as u32] {
        bytes.extend(n.to_le_bytes());
    }
    bytes.extend(b"JSON");
    bytes.extend(data.as_bytes());
    bytes.extend(b"\0\0\0\0BIN\0");
    assert!(matches!(parse(&bytes), Err(Invalid)));
}
