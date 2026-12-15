//! Advance on the playback clock, even when a GPU frame takes longer than a tone sample.
use super::{V, f, json};
use std::collections::VecDeque;

#[derive(Default)]
pub struct Motion {
    cue: V,
    queue: VecDeque<(f32, f32, f32, f32)>,
    pitches: VecDeque<f32>,
    last: f32,
    ended: f32,
    face: V,
    pose: [f32; 4],
    nod: f32,
}

fn ease(value: &mut f32, goal: f32, dt: f32, tau: f32) {
    *value += (goal - *value) * (1. - (-dt / tau).exp());
}

impl Motion {
    pub fn hear(&mut self, cue: V, now: f32) {
        if cue["state"] != "speaking" {
            self.queue.clear();
            if let Some(elapsed) = cue["elapsed_since_speech_ms"].as_u64() {
                self.ended = now - elapsed as f32;
            } else if self.cue["state"] == "speaking" {
                self.ended = now;
            }
        } else {
            let tone = &cue["tone"];
            let ms = f(&tone["frame_ms"]).clamp(10., 200.);
            let mut end = self.queue.back().map_or(now, |x| x.0.max(now));
            for (i, level) in tone["level"]
                .as_array()
                .into_iter()
                .flatten()
                .take(250)
                .enumerate()
            {
                let pitch = f(&tone["pitch"][i]);
                if pitch > 0. {
                    self.pitches.push_back(pitch);
                    if self.pitches.len() > 60 {
                        self.pitches.pop_front();
                    }
                }
                end += ms;
                self.queue
                    .push_back((end, f(level), pitch, f(&tone["brightness"][i])));
            }
        }
        self.cue = cue;
    }

    pub fn frame(&mut self, now: f32) -> V {
        let dt = (now - self.last).max(0.);
        self.last = now;
        while self.queue.front().is_some_and(|x| x.0 <= now) {
            self.queue.pop_front();
        }
        let (_, level, pitch, bright) = self.queue.front().copied().unwrap_or_default();
        let mut pitches = Vec::from(self.pitches.clone());
        pitches.sort_by(f32::total_cmp);
        let high = if pitch > 0. && pitches.len() >= 5 {
            ((pitch / pitches[pitches.len() / 2]).log2() * 2.5).clamp(-1., 1.)
        } else {
            0.
        };
        let lively = if self.queue.is_empty() {
            0.
        } else {
            (level - 0.5) * 0.6 + high * 0.5
        };
        let state = self.cue["state"].as_str().unwrap_or("idle");
        let amount = f(&self.cue["emotion_weight"])
            * match state {
                "speaking" | "thinking" => 0.7 + 0.3 * lively,
                "listening" => 0.7 * (1. - (now - self.ended - 1500.) / 4000.).clamp(0., 1.),
                _ => 0.,
            };
        for key in ["happy", "sad", "angry", "relaxed", "surprised"] {
            let mut value = f(&self.face[key]);
            ease(
                &mut value,
                if self.cue["emotion"] == key {
                    amount
                } else {
                    0.
                },
                dt,
                260.,
            );
            self.face[key] = json!(value);
        }
        let open = ((level - 0.08) / 0.7).clamp(0., 1.).powf(0.8);
        let shapes = [
            ("ou", 0.1, 0.22),
            ("oh", 0.27, 0.2),
            ("aa", 0.42, 0.22),
            ("ee", 0.6, 0.2),
            ("ih", 0.8, 0.25),
        ]
        .map(|(name, center, width)| (name, (1. - (bright - center).abs() / width).max(0.)));
        let sum = shapes.iter().map(|x| x.1).sum::<f32>().max(f32::EPSILON);
        for (key, part) in shapes {
            let mut value = f(&self.face[key]);
            let goal = open * part / sum;
            let tau = if goal > value { 45. } else { 90. };
            ease(&mut value, goal, dt, tau);
            self.face[key] = json!(if state == "speaking" { value } else { 0. });
        }
        let blink = now % 4300.;
        let closed = if blink < 60. {
            blink / 60.
        } else {
            (1. - (blink - 60.) / 100.).max(0.)
        };
        self.face["blink"] = json!(closed * (1. - f(&self.face["happy"])));
        let rest = match state {
            "thinking" => [-0.12, 0.16, 0.06, 0.35],
            "listening" => [0.05, 0., 0.07, 0.],
            _ => [0.; 4],
        };
        for (value, goal) in self.pose.iter_mut().zip(rest) {
            ease(value, goal, dt, 450.);
        }
        let nod = if self.queue.is_empty() {
            0.
        } else {
            (level - 0.35) * 0.09 * (1. + 0.5 * lively.max(0.))
        };
        ease(&mut self.nod, nod, dt, 120.);
        let t = now / 1000.;
        self.face["lookUp"] = json!(self.pose[3]);
        json!({"expressions":self.face,"head":{"pitch":self.pose[0]+self.nod+0.02*(t*0.7).sin(),
            "yaw":self.pose[1]+0.04*(t*0.5).sin(),"roll":self.pose[2]+0.03*(t*0.37+1.).sin()},
            "chest":{"pitch":0.015*(t*std::f32::consts::FRAC_PI_2).sin()}})
    }
}

#[test]
fn interrupt_discards_the_rest_of_the_voice_and_closes_the_mouth() {
    let mut m = Motion::default();
    m.hear(
        json!({"state":"speaking","emotion":"happy","emotion_weight":1,
        "tone":{"frame_ms":40,"level":[1,1],"brightness":[0.42,0.8]}}),
        0.,
    );
    let first = m.frame(35.);
    assert!(f(&first["expressions"]["aa"]) > 0.2 && f(&first["expressions"]["happy"]) > 0.);
    m.hear(json!({"state":"listening"}), 36.);
    assert_eq!(m.frame(37.)["expressions"]["aa"], 0.);
    assert_eq!(m.frame(60.)["expressions"]["ih"], 0.);
}

#[test]
fn replacing_the_renderer_keeps_the_original_expression_clock() {
    let restart = |state: &str, elapsed: u64| {
        let mut motion = Motion::default();
        motion.hear(json!({"state":state,"emotion":"happy","emotion_weight":1,"elapsed_since_speech_ms":elapsed}),0.);
        f(&motion.frame(100.)["expressions"]["happy"])
    };
    assert_eq!(restart("listening", 6000), 0.);
    assert!(restart("listening", 3000) > 0.);
    assert!(restart("listening", 3000) < restart("listening", 1000));
    assert!(restart("thinking", 6000) > 0.);
}
