//! A sub-micrometre tail can round back to the bone's origin at head height.
//! For single, fully damped joints use the direction before projecting the length.
use bevy::prelude::*;
use bevy_vrm::spring_bones::SpringBones;

#[derive(Component)]
pub struct ShortJoint {
    rest: Transform,
    offset: Vec3,
    stiffness: f32,
    tail: Option<Vec3>,
}

pub fn claim(
    mut commands: Commands,
    mut springs: Query<&mut SpringBones, Added<SpringBones>>,
    nodes: Query<(&Transform, &ChildOf)>,
) {
    for mut bones in &mut springs {
        for chain in &mut bones.0 {
            let [joint] = chain.joints.as_slice() else {
                continue;
            };
            let Ok((tail, parent)) = nodes.get(joint.tail) else {
                continue;
            };
            let Ok((rest, _)) = nodes.get(joint.bone) else {
                continue;
            };
            if parent.parent() != joint.bone
                || joint.settings.drag_force != 1.
                || joint.settings.gravity_power != 0.
                || !(0.0..1e-6).contains(&tail.translation.length())
                || tail.translation == Vec3::ZERO
            {
                continue;
            }
            commands.entity(joint.bone).insert(ShortJoint {
                rest: *rest,
                offset: tail.translation,
                stiffness: joint.settings.stiffness,
                tail: None,
            });
            chain.joints.clear();
        }
    }
}

impl ShortJoint {
    fn solve(&mut self, parent: Mat4, dt: f32) -> Quat {
        let m = parent * self.rest.to_matrix();
        let base = m.w_axis.truncate();
        let axis = self.offset.normalize();
        let restoring = m.transform_vector3(axis).normalize();
        let tail = self.tail.unwrap_or_else(|| m.transform_point3(self.offset));
        let Some(dir) = ((tail - base) + dt * restoring * self.stiffness).try_normalize() else {
            return self.rest.rotation;
        };
        self.tail = Some(base + dir * self.offset.length());
        let local = m.inverse().transform_vector3(dir).normalize();
        self.rest.rotation * Quat::from_rotation_arc(axis, local)
    }
}

pub fn pose(world: &mut World, reset: bool) {
    let joints: Vec<_> = world
        .query_filtered::<Entity, With<ShortJoint>>()
        .iter(world)
        .collect();
    for entity in joints {
        let mut parent = Mat4::IDENTITY;
        let mut node = entity;
        while let Some(next) = world.get::<ChildOf>(node) {
            node = next.parent();
            if let Some(t) = world.get::<Transform>(node) {
                parent = t.to_matrix() * parent;
            }
        }
        let mut joint = world.get_mut::<ShortJoint>(entity).unwrap();
        if reset {
            joint.tail = Some((parent * joint.rest.to_matrix()).transform_point3(joint.offset));
        } else {
            let q = joint.solve(parent, 0.04);
            world.get_mut::<Transform>(entity).unwrap().rotation = q;
        }
    }
}

#[test]
fn tiny_joint_keeps_its_rest_direction_at_head_height() {
    let mut joint = ShortJoint {
        rest: Transform::default(),
        offset: Vec3::new(0., 1.7e-7, 0.),
        stiffness: 1.,
        tail: None,
    };
    for i in 0..100 {
        let parent = Mat4::from_rotation_translation(
            Quat::from_rotation_z(i as f32 * 0.01),
            Vec3::Y * 1.378,
        );
        assert!(joint.solve(parent, 0.04).angle_between(Quat::IDENTITY) < 0.001);
    }
}
