//! MToon has no expression UV transform. Keep a copy of the affected meshes' original UVs.
use super::{HashMap, V, f};
use bevy::{gltf::GltfMaterialName, mesh::VertexAttributeValues, prelude::*};
use bevy_shader_mtoon::MtoonMaterial;

const CHANNELS: [&str; 6] = [
    "color",
    "shadeColor",
    "emissionColor",
    "rimColor",
    "outlineColor",
    "matcapColor",
];
type Colors = [Vec4; 6];

fn colors(m: &MtoonMaterial) -> Colors {
    let linear = |c: Color| c.to_linear().to_vec4();
    [
        linear(m.base_color),
        linear(m.shade_factor),
        linear(m.emissive_factor),
        linear(m.parametric_rim_color),
        linear(m.outline_color),
        m.matcap_factor.extend(1.),
    ]
}

fn set_colors(m: &mut MtoonMaterial, values: Colors) {
    let color = |v: Vec4| Color::linear_rgba(v.x, v.y, v.z, v.w);
    let [base, shade, emission, rim, outline, matcap] = values;
    m.base_color = color(base);
    m.shade_factor = color(shade);
    m.emissive_factor = color(emission);
    m.parametric_rim_color = color(rim);
    m.outline_color = color(outline);
    m.matcap_factor = matcap.truncate();
}

enum Material {
    Toon(Handle<MtoonMaterial>),
    Standard(Handle<StandardMaterial>),
}

fn standard_colors(m: &StandardMaterial) -> Colors {
    let mut values = [Vec4::ZERO; 6];
    values[0] = m.base_color.to_linear().to_vec4();
    values[2] = m.emissive.to_vec4();
    values
}

impl Material {
    fn apply(&self, w: &mut World, value: Colors) {
        match self {
            Self::Toon(handle) => {
                if let Some(mut m) = w.resource_mut::<Assets<MtoonMaterial>>().get_mut(handle)
                    && colors(&m) != value
                {
                    set_colors(&mut m, value);
                }
            }
            Self::Standard(handle) => {
                if let Some(mut m) = w.resource_mut::<Assets<StandardMaterial>>().get_mut(handle) {
                    if m.base_color.to_linear().to_vec4() != value[0] {
                        m.base_color = Color::from(LinearRgba::from_vec4(value[0]));
                    }
                    if m.emissive.to_vec4() != value[2] {
                        m.emissive = LinearRgba::from_vec4(value[2]);
                    }
                }
            }
        }
    }
}

pub struct Binding {
    index: usize,
    mesh: Handle<Mesh>,
    uv: Vec<[f32; 2]>,
    last: (Vec2, Vec2),
    color: Option<(Material, Colors)>,
}

pub fn bindings(w: &mut World, table: &V) -> Vec<Binding> {
    let mut out = vec![];
    for (name, mesh, material, standard) in w
        .query::<(
            &GltfMaterialName,
            &Mesh3d,
            Option<&MeshMaterial3d<MtoonMaterial>>,
            Option<&MeshMaterial3d<StandardMaterial>>,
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
        let color = material
            .and_then(|m| {
                Some((
                    Material::Toon(m.0.clone()),
                    colors(w.resource::<Assets<MtoonMaterial>>().get(&m.0)?),
                ))
            })
            .or_else(|| {
                let handle = standard?.0.clone();
                let m = w.resource::<Assets<StandardMaterial>>().get(&handle)?;
                Some((Material::Standard(handle), standard_colors(m)))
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
        let mut color = self.color.as_ref().map(|(_, c)| *c);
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
                .filter(|b| b["material"] == self.index)
            {
                if let (Some((_, base)), Some(current)) = (&self.color, &mut color)
                    && let Some(i) = CHANNELS.iter().position(|kind| bind["type"] == *kind)
                {
                    let target = &bind["targetValue"];
                    let mut value = Vec4::from_array(std::array::from_fn(|j| f(&target[j])));
                    if i != 0 {
                        value.w = base[i].w;
                    }
                    current[i] += (value - base[i]) * *weight;
                }
            }
        }
        if let (Some((material, _)), Some(value)) = (&self.color, color) {
            material.apply(w, value);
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

#[test]
fn each_mtoon_channel_blends_from_and_returns_to_its_original_color() {
    let mut world = World::new();
    let mut assets = Assets::<MtoonMaterial>::default();
    let mut mat = MtoonMaterial::default();
    let original = [Vec4::new(0., 0., 0., 1.); 6];
    set_colors(&mut mat, original);
    let handle = assets.add(mat);
    world.insert_resource(assets);
    let mut binding = Binding {
        index: 0,
        mesh: default(),
        uv: vec![],
        last: (Vec2::ONE, Vec2::ZERO),
        color: Some((Material::Toon(handle.clone()), original)),
    };
    for (i, kind) in CHANNELS.iter().enumerate() {
        let table = serde_json::json!({"happy":{"materialColorBinds":[{"material":0,"type":kind,"targetValue":[1,0,0,1]}]}});
        for weight in [0.5, 0.] {
            binding.update(
                &mut world,
                &table,
                &HashMap::from([("happy".into(), weight)]),
            );
            let mut expected = original;
            expected[i].x = weight;
            assert_eq!(
                colors(
                    world
                        .resource::<Assets<MtoonMaterial>>()
                        .get(&handle)
                        .unwrap()
                ),
                expected
            );
        }
    }
}

#[test]
fn standard_material_is_collected_blended_and_restored() {
    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    let mut assets = Assets::<StandardMaterial>::default();
    let material = StandardMaterial::default();
    let base = standard_colors(&material);
    let handle = assets.add(material);
    world.insert_resource(assets);
    world.spawn((
        GltfMaterialName("vrmMaterial0".into()),
        Mesh3d::default(),
        MeshMaterial3d(handle.clone()),
    ));
    let table = serde_json::json!({"happy":{"materialColorBinds":[
        {"material":0,"type":"color","targetValue":[1,0,0,1]},
        {"material":0,"type":"emissionColor","targetValue":[0,1,0,1]}]}});
    let mut rows = bindings(&mut world, &table);
    assert_eq!(rows.len(), 1);
    for weight in [0.5, 0.] {
        rows[0].update(
            &mut world,
            &table,
            &HashMap::from([("happy".into(), weight)]),
        );
        let result = standard_colors(
            world
                .resource::<Assets<StandardMaterial>>()
                .get(&handle)
                .unwrap(),
        );
        assert_eq!(result[0], base[0].lerp(Vec4::new(1., 0., 0., 1.), weight));
        assert_eq!(
            result[2],
            base[2].lerp(Vec4::new(0., 1., 0., base[2].w), weight)
        );
    }
}
