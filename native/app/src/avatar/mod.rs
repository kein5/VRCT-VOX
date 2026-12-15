//! The app starts this mode only for a direct conversation. The private pipe carries
//! the local file selection once, then facial cues. Closing it ends the worker.
mod materials;
mod model;
mod motion;
mod springs;
use astarot_overlay::{OverlayRect, OverlayWindowSpec, default_overlay_backend};
use bevy::asset::io::{
    AssetSourceBuilder, AssetSourceId,
    memory::{Dir, MemoryAssetReader},
};
use bevy::{
    camera::RenderTarget,
    core_pipeline::tonemapping::Tonemapping,
    mesh::morph::MorphWeights,
    prelude::*,
    render::{
        RenderPlugin,
        render_resource::TextureFormat,
        view::screenshot::{CapturedScreenshots, Screenshot},
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
};
use bevy_vrm::{VrmPlugins, instance::VrmInstance};
use model::Error;
use serde_json::{Value as V, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use std::{io::BufRead, time::Instant};
fn f(x: &V) -> f32 {
    x.as_f64().unwrap_or_default() as f32
}
fn mix(table: &V, input: &V) -> (HashMap<String, f32>, f32) {
    let mut out = HashMap::new();
    let mut mouth = 1f32;
    let mut blink = 1f32;
    let mut gaze = 1f32;
    for (k, g) in table.as_object().unwrap() {
        let mut w = f(&input[k]).clamp(0., 1.);
        if g["isBinary"] == true {
            w = if w > 0.5 { 1. } else { 0. }
        }
        let cut = |v: &V| match v.as_str() {
            Some("block") if w > 0. => 1.,
            Some("blend") => w,
            _ => 0.,
        };
        mouth -= cut(&g["overrideMouth"]);
        blink -= cut(&g["overrideBlink"]);
        gaze -= cut(&g["overrideLookAt"]);
        out.insert(k.clone(), w);
    }
    for (k, w) in &mut out {
        *w *= match k.as_str() {
            "aa" | "ih" | "ou" | "ee" | "oh" => mouth.max(0.),
            "blink" | "blinkLeft" | "blinkRight" => blink.max(0.),
            "lookLeft" | "lookRight" | "lookUp" | "lookDown" => gaze.max(0.),
            _ => 1.,
        };
        if table[k.as_str()]["isBinary"] == true && *w < 1. {
            *w = 0.
        }
    }
    (out, gaze.max(0.))
}

fn display_area(config: &V, native: Option<OverlayRect>) -> V {
    // Layer-shell positions the surface relative to the output edge. Before the
    // first main frame we need only a nominal logical size for the bitmap.
    match native {
        Some(_) if config["physical"].is_array() => config["physical"].clone(),
        Some(a) if config["area"].is_null() => json!([a.x, a.y, a.width, a.height]),
        None if config["area"].is_null() => json!([0, 0, 1280, 720]),
        _ => config["area"].clone(),
    }
}

#[test]
fn layer_shell_can_start_without_a_main_frame() {
    assert_eq!(
        display_area(&json!({"area":null}), None),
        json!([0, 0, 1280, 720])
    );
    let config = json!({"area":[1920,0,1280,720],"physical":[1920,0,2560,1440]});
    assert_eq!(display_area(&config, None), config["area"]);
    assert_eq!(
        display_area(&config, Some(placement(&config).0)),
        config["physical"]
    );
}

#[test]
fn look_overrides_apply_to_morphs_and_eye_bones() {
    for (kind, factor) in [("block", 0.), ("blend", 0.75), ("none", 1.)] {
        let table = json!({"happy":{"overrideLookAt":kind},"lookRight":{},"lookDown":{}});
        let (v, gaze) = mix(&table, &json!({"happy":0.25,"lookRight":0.5,"lookDown":1}));
        assert_eq!(
            (v["lookRight"], v["lookDown"], gaze),
            (0.5 * factor, factor, factor)
        );
    }
}

fn placement(config: &V) -> (OverlayRect, i32, bool) {
    let area = &config["area"];
    let screen = f(&area[3]).clamp(100., 16384.);
    let margin = (screen * 0.02) as i32;
    let height = (screen * f(&config["size"]).clamp(20., 80.) / 100.) as u32;
    let width = (height * 3 / 4).min((f(&area[2]) - 2. * margin as f32).max(1.) as u32);
    let left = config["left"] == true;
    let x = f(&area[0]) as i32
        + if left {
            margin
        } else {
            f(&area[2]) as i32 - margin - width as i32
        };
    let y = (f(&area[1]) + screen) as i32 - height as i32 - margin;
    (
        OverlayRect {
            x,
            y,
            width,
            height,
        },
        margin,
        left,
    )
}

// Multiple expressions can drive one target. Group them once so each frame
// overwrites only those slots, leaving the model's other morphs untouched.
type MorphTargets<'a> = HashMap<(usize, usize), Vec<(&'a str, f32)>>;

fn morph_targets(morphs: &HashMap<String, Vec<model::Morph>>) -> MorphTargets<'_> {
    let mut targets = MorphTargets::new();
    for (name, rows) in morphs {
        for row in rows {
            targets
                .entry((row.node, row.index))
                .or_default()
                .push((name, row.weight));
        }
    }
    targets
}

fn apply_morphs(
    w: &mut World,
    targets: &MorphTargets<'_>,
    values: &HashMap<String, f32>,
    entity: impl Fn(usize) -> Option<Entity>,
) {
    for (&(node, index), bindings) in targets {
        if let Some(e) = entity(node)
            && let Some(mut weights) = w.get_mut::<MorphWeights>(e)
            && let Some(weight) = weights.weights_mut().get_mut(index)
        {
            *weight = bindings
                .iter()
                .map(|(key, factor)| values.get(*key).copied().unwrap_or_default() * factor)
                .sum();
        }
    }
}

#[test]
fn expression_morphs_reset_without_clearing_the_models_other_weights() {
    let mut w = World::new();
    let e = w
        .spawn(MorphWeights::new(vec![0.6, 0.], None).unwrap())
        .id();
    let row = || model::Morph {
        node: 0,
        index: 1,
        weight: 0.5,
    };
    let morphs = HashMap::from([("happy".into(), vec![row()]), ("blink".into(), vec![row()])]);
    let targets = morph_targets(&morphs);
    for value in [1., 0.] {
        let values = HashMap::from([("happy".into(), value), ("blink".into(), value)]);
        apply_morphs(&mut w, &targets, &values, |_| Some(e));
        assert_eq!(w.get::<MorphWeights>(e).unwrap().weights(), &[0.6, value]);
    }
}

pub fn run() -> Result<(), Error> {
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|_| Error::Read)?;
    let mut config: V = serde_json::from_str(&line).map_err(|_| Error::Invalid)?;
    let clock = Instant::now();
    let motion = Arc::new(Mutex::new(motion::Motion::default()));
    let input = motion.clone();
    let reader = std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if let Ok(cue) = serde_json::from_str(&line) {
                input
                    .lock()
                    .unwrap()
                    .hear(cue, clock.elapsed().as_secs_f32() * 1000.);
            }
        }
    });
    let model = model::load(config["path"].as_str().ok_or(Error::Invalid)?)?;
    let mut backend = default_overlay_backend().map_err(|_| Error::Display)?;
    config["area"] = display_area(&config, backend.work_area());
    let (bounds, margin, left) = placement(&config);
    let mut spec = OverlayWindowSpec::avatar_default(bounds);
    spec.bottom_margin = Some(margin);
    spec.avatar_left = left;
    spec.output_origin = serde_json::from_value(config["output"].clone()).ok();

    let path = "model.vrm";
    let root = Dir::default();
    root.insert_asset(std::path::Path::new(path), model.bytes);
    let mut app = App::new();
    app.register_asset_source(
        AssetSourceId::Default,
        AssetSourceBuilder::new(move || Box::new(MemoryAssetReader { root: root.clone() })),
    );
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .set(RenderPlugin {
                synchronous_pipeline_compilation: true,
                ..default()
            }),
    )
    .add_plugins(VrmPlugins)
    .add_systems(PreUpdate, springs::claim)
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        40,
    )))
    .insert_resource(GlobalAmbientLight {
        brightness: 500.,
        ..default()
    })
    .insert_resource(ClearColor(Color::NONE));
    app.finish();
    app.cleanup();
    let w = app.world_mut();
    let image = w
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            bounds.width,
            bounds.height,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    w.spawn((
        Camera3d::default(),
        RenderTarget::from(image.clone()),
        Projection::Perspective(PerspectiveProjection {
            fov: 22f32.to_radians(),
            ..default()
        }),
        Transform::default(),
        Tonemapping::None,
        bevy::core_pipeline::tonemapping::DebandDither::Disabled,
    ));
    w.spawn((
        DirectionalLight {
            illuminance: 3000.,
            ..default()
        },
        bevy_shader_mtoon::MtoonSun,
        Transform::from_xyz(0.6, 1.6, 2.).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    let asset = w.resource::<AssetServer>().load(path);
    w.spawn((
        VrmInstance(asset.clone()),
        Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI)),
        Visibility::default(),
    ));

    let loading = Instant::now();
    loop {
        if reader.is_finished() {
            return Ok(());
        }
        app.update();
        let w = app.world_mut();
        if w.resource::<AssetServer>()
            .load_state(asset.id())
            .is_failed()
            || loading.elapsed() > Duration::from_secs(30)
        {
            return Err(Error::Invalid);
        }
        if w.query::<&Mesh3d>().iter(w).next().is_some() {
            break;
        }
    }
    for _ in 0..8 {
        app.update()
    }
    let w = app.world_mut();
    let nodes: HashMap<usize, _> = w
        .query::<(Entity, &Name, &Transform, &GlobalTransform)>()
        .iter(w)
        .filter_map(|(e, n, t, g)| {
            Some((
                n.strip_prefix("vrmNode")?.parse().ok()?,
                (e, t.rotation, g.rotation()),
            ))
        })
        .collect();

    let head = nodes.get(&model.head).ok_or(Error::Invalid)?.0;
    let origin = w
        .get::<GlobalTransform>(head)
        .ok_or(Error::Invalid)?
        .translation();
    let pos = origin + Vec3::new(0., -0.08, 0.35 / 11f32.to_radians().tan());
    for mut camera in w
        .query_filtered::<&mut Transform, With<Camera3d>>()
        .iter_mut(w)
    {
        camera.translation = pos;
    }
    let bone = |k: &str| model.bones.get(k).and_then(|n| nodes.get(n)).copied();
    for (key, angle) in [("leftUpperArm", -1.2), ("rightUpperArm", 1.2)] {
        if let Some((e, r, g)) = bone(key) {
            w.get_mut::<Transform>(e).unwrap().rotation =
                r * g.inverse() * Quat::from_rotation_z(angle) * g;
        }
    }
    springs::pose(w, true);
    let mut materials = materials::bindings(w, &model.groups);
    let targets = morph_targets(&model.morphs);
    let rx = app.world().resource::<CapturedScreenshots>().0.clone();
    let device = app
        .world()
        .resource::<bevy::render::renderer::RenderDevice>()
        .clone();

    let mut opened = false;
    loop {
        if reader.is_finished() {
            if opened {
                backend
                    .close(astarot_overlay::OverlayKind::Avatar)
                    .map_err(|_| Error::Display)?;
            }
            return Ok(());
        }
        let start = Instant::now();
        let frame = motion
            .lock()
            .unwrap()
            .frame(clock.elapsed().as_secs_f32() * 1000.);
        let w = app.world_mut();
        let mut input = frame["expressions"].clone();
        let up = f(&input["lookUp"]);
        input["lookUp"] = json!(0.);
        let h = &frame["head"];
        let sign = if model.legacy { -1. } else { 1. };
        let turn = |a: f32| {
            Quat::from_euler(
                EulerRot::XYZ,
                sign * f(&h["pitch"]) * a,
                f(&h["yaw"]) * a,
                sign * f(&h["roll"]) * a,
            )
        };
        let chest = Quat::from_rotation_x(sign * f(&frame["chest"]["pitch"]));
        let mut apply = |k: &str, q: Quat| {
            let Some((e, r, g)) = bone(k) else { return };
            w.get_mut::<Transform>(e).unwrap().rotation = r * g.inverse() * q * g;
        };
        apply("head", turn(2. / 3.));
        apply("neck", turn(1. / 3.));
        apply("chest", chest);
        let q = chest * turn(1. / 3.) * turn(2. / 3.);
        let d = q.inverse() * (pos + Vec3::new(up * 0.6, up * 0.5, 0.) - origin) - Vec3::Y * 0.06;
        let yaw = d.x.atan2(d.z).to_degrees();
        let pitch = d.y.atan2(d.x.hypot(d.z)).to_degrees();
        let table = &model.groups;
        if model.look.expression {
            let (horizontal, vertical) = model.look.map(yaw, pitch, true);
            input[if yaw > 0. { "lookLeft" } else { "lookRight" }] = json!(horizontal.abs());
            input[if pitch > 0. { "lookUp" } else { "lookDown" }] = json!(vertical.abs());
        }
        input["blinkLeft"] = input["blink"].clone();
        input["blinkRight"] = input["blink"].clone();
        let (values, gaze) = mix(table, &input);
        if !model.look.expression {
            for eye in ["leftEye", "rightEye"] {
                let (horizontal, vertical) = model.look.map(yaw, pitch, eye == "leftEye");
                apply(
                    eye,
                    Quat::from_euler(
                        EulerRot::YXZ,
                        horizontal.to_radians() * gaze,
                        -vertical.to_radians() * gaze,
                        0.,
                    ),
                );
            }
        }
        for binding in &mut materials {
            binding.update(w, table, &values);
        }
        apply_morphs(w, &targets, &values, |node| nodes.get(&node).map(|n| n.0));
        springs::pose(w, false);
        let entity = w.spawn(Screenshot::image(image.clone())).id();
        app.update();
        let (id, shot) = loop {
            device
                .poll(bevy::render::render_resource::PollType::Poll)
                .map_err(|_| Error::Display)?;
            if let Ok(v) = rx.lock().unwrap().recv_timeout(Duration::from_micros(200)) {
                break v;
            }
            if start.elapsed() >= Duration::from_secs(3) {
                return Err(Error::Display);
            }
        };
        if id != entity || shot.texture_descriptor.format != TextureFormat::Rgba8UnormSrgb {
            return Err(Error::Display);
        }

        let mut pixels = shot.data.ok_or(Error::Display)?;
        convert(&mut pixels);
        spec.set_avatar_frame(pixels).map_err(|_| Error::Display)?;
        if opened {
            backend.update(&spec)
        } else {
            backend.open(&spec)
        }
        .map_err(|_| Error::Display)?;
        opened = true;
        app.world_mut().despawn(entity);
        std::thread::sleep(Duration::from_millis(40).saturating_sub(start.elapsed()));
    }
}
fn convert(buf: &mut [u8]) {
    for p in buf.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
}
#[test]
fn preserves_premultiplied_alpha() {
    let mut p = [128, 64, 0, 128, 0, 0, 0, 0, 1, 2, 3, 255];
    convert(&mut p);
    assert_eq!(p, [0, 64, 128, 128, 0, 0, 0, 0, 3, 2, 1, 255]);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_corners_use_the_monitor_work_area_and_saved_height() {
        for size in [20, 25, 40, 60, 80] {
            for left in [true, false] {
                let (rect, margin, _) =
                    placement(&json!({"area":[-1920,30,1920,1000],"size":size,"left":left}));
                assert_eq!(rect.height, size * 10);
                assert_eq!(rect.width, rect.height * 3 / 4);
                assert_eq!(
                    rect.x,
                    if left {
                        -1920 + margin
                    } else {
                        -margin - rect.width as i32
                    }
                );
                assert_eq!(rect.y + rect.height as i32, 1030 - margin);
            }
        }
    }

    #[test]
    fn overrides() {
        let g =
            json!({"happy":{"overrideBlink":"blend","overrideMouth":"block"},"blink":{},"aa":{}});
        let (v, _) = mix(&g, &json!({"blink":0.8,"aa":1,"happy":0.25,"surprised":1}));
        assert_eq!(v["aa"], 0.);
        assert!((v["blink"] - 0.6).abs() < 1e-6);
        assert!(!v.contains_key("surprised"));
    }
    #[test]
    fn threshold() {
        let g = json!({"happy":{"isBinary":true,"overrideBlink":"block"},"blink":{}});
        for (x, y) in [(0.49, 0.), (0.5, 0.), (0.51, 1.)] {
            let (v, _) = mix(&g, &json!({"happy":x,"blink":1}));
            assert_eq!(v["happy"], y);
            assert_eq!(v["blink"], 1. - y);
        }
    }
}
