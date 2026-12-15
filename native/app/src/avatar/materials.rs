//! MToon has no expression UV transform. Keep a copy of the affected meshes' original UVs.
use super::{HashMap, V, f};
use bevy::{gltf::GltfMaterialName, mesh::VertexAttributeValues, prelude::*};
use bevy_shader_mtoon::MtoonMaterial;

pub struct Binding {
    index: usize,
    mesh: Handle<Mesh>,
    uv: Vec<[f32; 2]>,
    last: (Vec2, Vec2),
    color: Option<(Handle<MtoonMaterial>, Color)>,
}

pub fn bindings(w: &mut World, table: &V) -> Vec<Binding> {
    let mut out = vec![];
    for (name, mesh, material) in w
        .query::<(
            &GltfMaterialName,
            &Mesh3d,
            Option<&MeshMaterial3d<MtoonMaterial>>,
        )>()
        .iter(w)
    {
        let Some(index) = name
            .0
            .strip_prefix("vrmMaterial")
            .and_then(|n| n.parse::<usize>().ok())
        else {
            continue;
        };
        let used = |key: &str| {
            table.as_object().unwrap().values().any(|g| {
                g[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|b| b["material"] == index)
            })
        };
        if !used("textureTransformBinds") && !used("materialColorBinds") {
            continue;
        }
        let uv = match w
            .resource::<Assets<Mesh>>()
            .get(&mesh.0)
            .and_then(|m| m.attribute(Mesh::ATTRIBUTE_UV_0))
        {
            Some(VertexAttributeValues::Float32x2(values)) => values.clone(),
            _ => vec![],
        };
        let color = material.and_then(|m| {
            Some((
                m.0.clone(),
                w.resource::<Assets<MtoonMaterial>>().get(&m.0)?.base_color,
            ))
        });
        out.push(Binding {
            index,
            mesh: mesh.0.clone(),
            uv,
            last: (Vec2::ONE, Vec2::ZERO),
            color,
        });
    }
    out
}

impl Binding {
    pub fn update(&mut self, w: &mut World, table: &V, values: &HashMap<String, f32>) {
        let (mut scale, mut offset) = (Vec2::ONE, Vec2::ZERO);
        let mut color = self.color.as_ref().map(|(_, c)| c.to_linear().to_vec4());
        for (name, weight) in values {
            let group = &table[name];
            for bind in group["textureTransformBinds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|b| b["material"] == self.index)
            {
                let pair = |v: &V| Vec2::new(f(&v[0]), f(&v[1]));
                if let Some(s) = bind.get("scale") {
                    scale += (pair(s) - Vec2::ONE) * *weight;
                }
                offset += pair(&bind["offset"]) * *weight;
            }
            for bind in group["materialColorBinds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|b| b["material"] == self.index && b["type"] == "color")
            {
                if let (Some((_, base)), Some(current)) = (&self.color, &mut color) {
                    let target = &bind["targetValue"];
                    *current += (Vec4::from_array(std::array::from_fn(|i| f(&target[i])))
                        - base.to_linear().to_vec4())
                        * *weight;
                }
            }
        }
        if let (Some((handle, _)), Some(value)) = (&self.color, color)
            && let Some(mut material) = w.resource_mut::<Assets<MtoonMaterial>>().get_mut(handle)
            && material.base_color.to_linear().to_vec4() != value
        {
            material.base_color = Color::linear_rgba(value.x, value.y, value.z, value.w);
        }
        if self.last != (scale, offset)
            && !self.uv.is_empty()
            && let Some(mut mesh) = w.resource_mut::<Assets<Mesh>>().get_mut(&self.mesh)
        {
            mesh.insert_attribute(
                Mesh::ATTRIBUTE_UV_0,
                self.uv
                    .iter()
                    .map(|v| (Vec2::from(*v) * scale + offset).to_array())
                    .collect::<Vec<_>>(),
            );
            self.last = (scale, offset);
        }
    }
}
