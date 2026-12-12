//! The list of models offered for download and the review that asks for consent, drawn off
//! screen from a made-up catalog: what the review shows, that nothing can start before the
//! consent and every restriction are ticked, and that the boxes are cleared when it opens again.
//!
//! The requests reaching a running core are covered in `native/app/tests/model_downloads.rs`.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment as CoreEnvironment, Platform as CorePlatform, keys};
use astarot_i18n::keys::{model_catalog, model_downloads as text};
use astarot_i18n::tr;
use astarot_platform::RecordingUrlOpener;
use astarot_ui::model_downloads::ModelDownloads;
use astarot_ui::tab_stops::TabStops;
use cpui::accesskit::{Node, NodeId, Role, Toggled};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::SegalTheme;
use serde_json::{Value, json};

fn open_config(dir: &Path) -> Arc<Config> {
    let env = CoreEnvironment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        platform: CorePlatform::current(),
        compute_devices: vec![CoreEnvironment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".to_string()),
    };
    Config::open_with(env, MemoryStore::new())
}

struct Host {
    config: Option<Arc<Config>>,
    downloads: ModelDownloads,
    theme: SegalTheme,
    urls: RecordingUrlOpener,
    stops: TabStops,
    group: Option<bool>,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        self.stops.begin();
        let (_, area) = ui.scroll().fill().p(12.0).bg(theme.palette.canvas).children_with_response(|ui| {
            let mut stops = |button: &cpui::Response| self.stops.add(button);
            if let Some(open) = &mut self.group {
                if let Some(config) = &self.config {
                    ModelDownloads::layout_switch(ui, &theme, config, &mut stops);
                }
                self.downloads.show_group(ui, &theme, self.config.as_deref(), None, &mut stops, "asr", open);
            } else {
                self.downloads.show_with_config(ui, &theme, self.config.as_deref(), None, &self.urls, Instant::now(), &mut stops);
            }
        });
        self.stops.end_in(ui, &area);
    }
}

struct Stage {
    ctx: Context,
    target: Offscreen,
    app: Host,
    start: Instant,
    ms: u64,
}

fn catalog() -> Value {
    json!({
        "catalog_version": "v3",
        "models": [
            {
                "id": "free", "name": "Free Voice", "target": "tts", "total_bytes": 30 * 1024 * 1024,
                "provider": "Example Lab", "license": "Apache-2.0", "source": "https://huggingface.co/example/free",
                "licenses": ["https://huggingface.co/example/free"], "destination": "downloaded_models/free/1",
                "notice": "qwen", "artifacts": [{ "filename": "voice.gguf", "size": 31457280 }], "restrictions": [],
            },
            {
                "id": "nc", "name": "NC Translator", "target": "translation", "total_bytes": 650000000u64,
                "provider": "Example Lab", "license": "CC-BY-NC-4.0", "source": "https://huggingface.co/example/nc",
                "licenses": ["https://huggingface.co/example/nc"], "destination": "downloaded_models/nc/1",
                "notice": "none", "artifacts": [{ "filename": "model.bin", "size": 650000000u64 }],
                "restrictions": ["non_commercial"], "profile": { "memory_bytes": 8u64 * 1024 * 1024 * 1024 },
            },
            {
                "id": "odd", "name": "Odd Terms", "target": "tts", "total_bytes": 1024, "license": "Odd-1.0",
                "licenses": [], "destination": "downloaded_models/odd/1", "notice": "none", "artifacts": [],
                "restrictions": ["made_up_terms"],
            },
        ],
    })
}

fn voices(count: usize) -> Value {
    let models: Vec<_> = (1..=count).map(|i| json!({"id": i.to_string(), "name": format!("Voice {i}")})).collect();
    json!({"models": models})
}

impl Stage {
    fn new(state: Value) -> Self {
        let theme = SegalTheme::dark_studio().with_reduced_motion(true);
        let mut downloads = ModelDownloads::new();
        downloads.set_for_test(&catalog(), &state);
        let app = Host { config: None, downloads, theme, urls: RecordingUrlOpener::default(), stops: TabStops::new(), group: None };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let target = Offscreen::new(640.0, 900.0, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, start: Instant::now(), ms: 0 };
        stage.frames(3);
        stage
    }

    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.ms += 16;
            self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
            let _ = self.ctx.frame(&mut self.target, &mut self.app);
        }
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frames(3);
    }

    fn nodes(&self) -> Vec<(NodeId, Node)> {
        self.ctx.accessibility().nodes
    }

    fn named(&self, role: Role, label: &str) -> Vec<Node> {
        self.nodes().into_iter().filter(|(_, n)| n.role() == role && n.label() == Some(label)).map(|(_, n)| n).collect()
    }

    fn node(&self, role: Role, label: &str) -> Node {
        self.named(role, label).into_iter().next().unwrap_or_else(|| panic!("no {role:?} named {label}: {:?}", self.names()))
    }

    fn names(&self) -> Vec<(Role, String)> {
        self.nodes().into_iter().filter_map(|(_, n)| Some((n.role(), n.label()?.to_owned()))).collect()
    }

    fn says(&self, words: &str) -> bool {
        self.nodes().iter().any(|(_, n)| [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(words)))
    }

    fn press(&mut self, node: &Node) {
        let b = node.bounds().expect("bounds");
        let r = Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32);
        self.ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
        self.frames(1);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frames(1);
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frames(1);
        self.ctx.input.pointer = None;
        self.frames(3);
    }

    fn click(&mut self, role: Role, label: &str) {
        let node = self.node(role, label);
        self.press(&node);
    }

    /// Opens the review of the model at `index` in the list.
    fn review(&mut self, index: usize) {
        let names = ["Free Voice", "NC Translator", "Odd Terms"];
        let label = tr!(model_catalog::REVIEW_NAMED, name = names[index]).to_string();
        self.click(Role::Button, &label);
    }

    fn focused(&self) -> Option<(Role, String)> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned()))
    }
}

#[test]
fn the_list_names_each_model_with_its_license_and_size_and_starts_nothing() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let stage = Stage::new(json!({}));
        assert!(stage.says("Free Voice") && stage.says("NC Translator"), "{language}: {:?}", stage.names());
        assert!(stage.says("Apache-2.0 · 30.0 MiB"), "{language}: {:?}", stage.names());
        assert!(stage.says("CC-BY-NC-4.0 · 0.61 GiB"), "{language}");
        for name in ["Free Voice", "NC Translator", "Odd Terms"] {
            let label = tr!(model_catalog::REVIEW_NAMED, name = name).to_string();
            assert_eq!(stage.named(Role::Button, &label).len(), 1, "{language}: review button named for {name}");
        }
        assert!(stage.named(Role::Button, &text::START.to_string()).is_empty(), "{language}: no start outside a review");
        assert_eq!(stage.app.downloads.reviewed(), None);
    }
}

#[test]
fn the_review_shows_the_file_its_license_and_size_and_cannot_start_before_the_consent() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    stage.review(0);
    assert_eq!(stage.app.downloads.reviewed(), Some("free"));
    assert!(stage.says("Model download and terms"), "{:?}", stage.names());
    assert!(stage.says("Free Voice · Apache-2.0 · 30.0 MiB"), "{:?}", stage.names());
    assert!(stage.says("This connects to Hugging Face"), "what the download connects to is said");
    // Back has the keyboard: Enter starts nothing.
    assert_eq!(stage.focused(), Some((Role::Button, text::BACK.to_string())));
    let consent = text::CONSENT.to_string();
    assert_eq!(stage.node(Role::CheckBox, &consent).toggled(), Some(Toggled::False));
    assert!(stage.node(Role::Button, &text::START.to_string()).is_disabled());

    stage.click(Role::CheckBox, &consent);
    assert!(!stage.node(Role::Button, &text::START.to_string()).is_disabled(), "the consent alone is enough for a free model");
}

#[test]
fn a_restricted_model_needs_its_restriction_ticked_as_well_as_the_consent() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    stage.review(1);
    assert!(stage.says("Non-commercial use only."), "{:?}", stage.names());
    assert!(stage.says("CC-BY-NC-4.0, allows only non-commercial use"), "the note names the license");
    let consent = text::CONSENT.to_string();
    let acknowledge = "I will use this model only for non-commercial purposes, as CC-BY-NC-4.0 requires.";
    let start = text::START.to_string();

    stage.click(Role::CheckBox, &consent);
    assert!(stage.node(Role::Button, &start).is_disabled(), "the consent does not stand for the restriction");
    stage.click(Role::CheckBox, acknowledge);
    assert!(!stage.node(Role::Button, &start).is_disabled());
    stage.click(Role::CheckBox, &consent);
    assert!(stage.node(Role::Button, &start).is_disabled(), "nor the restriction for the consent");
}

#[test]
fn a_restriction_without_words_is_shown_and_can_never_be_started() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    stage.review(2);
    assert!(stage.says("Its license restricts its use."), "{:?}", stage.names());
    assert!(stage.says("It cannot be downloaded here."));
    stage.click(Role::CheckBox, &text::CONSENT.to_string());
    assert_eq!(stage.nodes().iter().filter(|(_, n)| n.role() == Role::CheckBox).count(), 1, "no box to acknowledge it with");
    assert!(stage.node(Role::Button, &text::START.to_string()).is_disabled());
}

#[test]
fn closing_the_review_forgets_what_was_ticked() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    let consent = text::CONSENT.to_string();
    stage.review(0);
    stage.click(Role::CheckBox, &consent);
    assert_eq!(stage.node(Role::CheckBox, &consent).toggled(), Some(Toggled::True));

    // Back closes it, and so does Escape. Each time it opens with nothing ticked.
    stage.click(Role::Button, &text::BACK.to_string());
    assert_eq!(stage.app.downloads.reviewed(), None);
    assert!(stage.named(Role::CheckBox, &consent).is_empty());
    stage.review(0);
    assert_eq!(stage.node(Role::CheckBox, &consent).toggled(), Some(Toggled::False));
    stage.click(Role::CheckBox, &consent);
    stage.key(Key::Escape);
    assert_eq!(stage.app.downloads.reviewed(), None);
    stage.review(0);
    assert_eq!(stage.node(Role::CheckBox, &consent).toggled(), Some(Toggled::False));
}

#[test]
fn a_running_download_shows_its_progress_and_offers_no_other_review() {
    let _language = astarot_i18n::testing::use_language("en");
    let state = json!({
        "jobs": { "free": { "job_id": "j1", "action": "download", "phase": "downloading", "received_bytes": 15728640, "total_bytes": 31457280 } },
        "downloaded": { "nc": { "model": "somewhere" } },
    });
    let stage = Stage::new(state);
    assert!(stage.says("Downloading model… · 15.0 MiB / 30.0 MiB"), "{:?}", stage.names());
    assert!(stage.nodes().iter().any(|(_, n)| n.role() == Role::ProgressIndicator));
    assert_eq!(stage.named(Role::Button, &tr!(text::CANCEL_NAMED, name = "Free Voice").to_string()).len(), 1);
    // The downloaded model says so and has no review; the remaining one waits for the download.
    assert!(stage.says("Downloaded"));
    let reviews = stage.named(Role::Button, &tr!(model_catalog::REVIEW_NAMED, name = "Odd Terms").to_string());
    assert_eq!(reviews.len(), 1);
    assert!(reviews[0].is_disabled(), "one download at a time");
}

#[test]
fn a_failed_download_says_why_and_is_started_again_through_a_new_review() {
    let _language = astarot_i18n::testing::use_language("ja");
    let state = json!({ "jobs": { "free": { "job_id": "j1", "action": "download", "phase": "failed", "error_code": "hash_mismatch" } } });
    let stage = Stage::new(state);
    assert!(stage.says(&text::PHASE_FAILED.to_string()), "{:?}", stage.names());
    assert!(stage.says(&text::errors::HASH_MISMATCH.to_string()));
    for name in ["Free Voice", "NC Translator", "Odd Terms"] {
        let label = tr!(model_catalog::REVIEW_NAMED, name = name).to_string();
        assert_eq!(stage.named(Role::Button, &label).len(), 1, "the review is offered again for {name}");
    }
}
#[test]
fn a_model_too_heavy_for_the_pc_measured_is_warned_of_on_its_row_and_in_its_review() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    // Nothing measured, nothing said.
    assert!(!stage.says("May be too heavy"), "{:?}", stage.names());
    // A PC with 16 GiB of RAM and no GPU: the translation runs on the CPU, and 8 GiB × 1.25 with
    // the 13 GiB kept for the OS and VRChat does not fit.
    let gib = 1024u64 * 1024 * 1024;
    stage.app.downloads.set_hardware_for_test(&json!({
        "phase": "ready", "devices": [{ "name": "CPU", "description": "CPU", "kind": "cpu", "memory_total": 16 * gib, "memory_free": 8 * gib }],
    }));
    stage.frames(3);
    assert!(stage.says("May be too heavy"), "{:?}", stage.names());
    let note = "Your PC may not be powerful enough for this model. It uses about 8.00 GiB of memory. With about 13.00 GiB kept for the OS and VRChat, the 16.00 GiB found in total leaves little room. This is only a guide. You can still choose and try it.";
    assert!(stage.says(note), "{:?}", stage.names());
    // Only a guide: the review says it too, and the download can still be agreed to.
    stage.review(1);
    assert!(stage.says(note));
    stage.click(Role::CheckBox, &text::CONSENT.to_string());
    stage.click(Role::CheckBox, "I will use this model only for non-commercial purposes, as CC-BY-NC-4.0 requires.");
    assert!(!stage.node(Role::Button, &text::START.to_string()).is_disabled());
}

#[test]
fn the_probe_is_measured_again_only_on_its_button() {
    let _language = astarot_i18n::testing::use_language("en");
    let stage = Stage::new(json!({}));
    // Without a core the button cannot be pressed, and nothing else measures.
    assert!(stage.node(Role::Button, &text::HARDWARE_REFRESH.to_string()).is_disabled());
}
#[test]
fn a_long_catalog_expands_without_hiding_an_active_download_or_starting_a_review() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    stage.target = Offscreen::new(640.0, 2600.0, 1.0).expect("offscreen");
    let catalog = voices(14);
    let state = json!({"jobs": {"14": {"job_id": "j1", "action": "download", "phase": "downloading"}}});
    stage.app.downloads.set_for_test(&catalog, &state);
    stage.frames(3);
    let cancel = tr!(text::CANCEL_NAMED, name = "Voice 14").to_string();
    assert!(stage.says("Voice 12"));
    assert!(!stage.says("Voice 13"));
    assert_eq!(stage.named(Role::Button, &cancel).len(), 1);
    stage.click(Role::Button, "Show more models");
    assert!(stage.says("Voice 13"));
    assert_eq!(stage.named(Role::Button, &cancel).len(), 1);
    assert!(!stage.says("Show more models"));
    assert!(stage.app.downloads.reviewed().is_none());
}

#[test]
fn cards_reflow_and_keep_the_focused_model_in_view() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    let catalog = voices(12);
    stage.app.downloads.set_for_test(&catalog, &json!({}));
    let review = |i| tr!(model_catalog::REVIEW_NAMED, name = format!("Voice {i}")).to_string();
    let bounds = |stage: &Stage, i| stage.node(Role::Button, &review(i)).bounds().unwrap();
    stage.target = Offscreen::new(980.0, 400.0, 1.0).unwrap();
    stage.frames(4);
    assert!(bounds(&stage, 1).x1 < bounds(&stage, 3).x0);
    assert_eq!(bounds(&stage, 1).y0, bounds(&stage, 3).y0);
    for i in 1..=8 {
        stage.key(Key::Tab);
        assert_eq!(stage.focused(), Some((Role::Button, review(i))));
    }
    stage.target = Offscreen::new(380.0, 400.0, 1.0).unwrap();
    stage.frames(5);
    assert_eq!(stage.focused(), Some((Role::Button, review(8))));
    let current = bounds(&stage, 8);
    assert!(current.y0 >= 0.0 && current.y1 <= 400.0, "{current:?}");
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::Button, review(9))));
    assert!(bounds(&stage, 9).y0 > bounds(&stage, 8).y1);
}

#[test]
fn a_download_beyond_the_first_page_stays_visible_at_double_size() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(json!({}));
    let catalog = voices(14);
    let state = |bytes| json!({"jobs": {"14": {
        "job_id": "j1", "action": "download", "phase": "downloading", "received_bytes": bytes, "total_bytes": 1000,
    }}});
    stage.app.downloads.set_for_test(&catalog, &state(100));
    stage.target = Offscreen::new(1020.0, 540.0, 1.0).unwrap();
    stage.frames(5);
    let cancel = tr!(text::CANCEL_NAMED, name = "Voice 14").to_string();
    let check = |stage: &Stage, width| {
        let b = stage.node(Role::Button, &cancel).bounds().unwrap();
        assert!(b.x0 >= 0.0 && b.x1 <= width && b.y0 >= 0.0 && b.y1 <= 540.0, "{b:?}");
        b
    };
    check(&stage, 1020.0);
    stage.app.theme = stage.app.theme.with_ui_scaling(200);
    stage.ctx.set_theme(stage.app.theme.to_cpui_theme());
    stage.target = Offscreen::new(600.0, 540.0, 1.0).unwrap();
    stage.frames(5);
    let before = check(&stage, 600.0);
    stage.app.downloads.set_for_test(&catalog, &state(500));
    stage.frames(4);
    assert_eq!(check(&stage, 600.0), before);
    assert!(stage.nodes().iter().any(|(_, n)| n.role() == Role::ProgressIndicator));
}

#[test]
fn a_group_keeps_its_cards_under_its_heading_and_excludes_other_targets() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    let mut models = catalog();
    for i in [0, 2] {
        models["models"][i]["target"] = json!("asr");
    }
    stage.app.downloads.set_for_test(&models, &json!({}));
    stage.app.group = Some(true);
    stage.target = Offscreen::new(840.0, 600.0, 1.0).unwrap();
    stage.frames(4);
    let heading = model_catalog::group::ASR.to_string();
    let nodes = stage.nodes();
    let title = nodes.iter().find(|(_, n)| n.label().is_some_and(|label| label.starts_with(&heading))).unwrap().1.bounds().unwrap();
    let button = |name: &str| stage.node(Role::Button, &tr!(model_catalog::REVIEW_NAMED, name = name).to_string()).bounds().unwrap();
    let left = button("Free Voice");
    let right = button("Odd Terms");
    assert!(title.y1 < left.y0 && left.y0 == right.y0 && left.x1 < right.x0);
    assert!(!stage.says("NC Translator"));
}

#[test]
fn tab_reaches_a_review_below_the_viewport_at_double_size() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(json!({}));
    stage.app.theme = stage.app.theme.with_ui_scaling(200);
    stage.ctx.set_theme(stage.app.theme.to_cpui_theme());
    stage.target = Offscreen::new(540.0, 440.0, 1.0).unwrap();
    stage.frames(4);
    for name in ["Free Voice", "NC Translator", "Odd Terms"] {
        stage.key(Key::Tab);
        let review = tr!(model_catalog::REVIEW_NAMED, name = name).to_string();
        assert_eq!(stage.focused(), Some((Role::Button, review.clone())));
        let b = stage.node(Role::Button, &review).bounds().unwrap();
        assert!(b.x0 >= 0.0 && b.x1 <= 540.0 && b.y0 >= 0.0 && b.y1 <= 440.0, "{b:?}");
    }
    stage.key(Key::Enter);
    assert_eq!(stage.app.downloads.reviewed(), Some("odd"));
}

#[test]
fn expanding_with_the_keyboard_reaches_the_new_cards_in_order() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    stage.target = Offscreen::new(700.0, 360.0, 1.0).unwrap();
    let catalog = voices(14);
    stage.app.downloads.set_for_test(&catalog, &json!({}));
    stage.frames(4);
    for _ in 0..13 {
        stage.key(Key::Tab);
    }
    assert_eq!(stage.focused(), Some((Role::Button, "Show more models".to_owned())));
    stage.key(Key::Enter);
    assert_eq!(stage.focused(), Some((Role::Button, tr!(model_catalog::REVIEW_NAMED, name = "Voice 13").to_string())));
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::Button, tr!(model_catalog::REVIEW_NAMED, name = "Voice 14").to_string())));
}

#[test]
fn the_catalog_switch_reflows_now_and_reopens_with_the_same_choice_in_a_group() {
    let _language = astarot_i18n::testing::use_language("en");
    let dir = tempfile::tempdir().unwrap();
    let mut stage = Stage::new(json!({}));
    stage.target = Offscreen::new(980.0, 720.0, 1.0).unwrap();
    let mut models = catalog();
    for model in models["models"].as_array_mut().unwrap() {
        model["target"] = json!("asr");
    }
    stage.app.downloads.set_for_test(&models, &json!({}));
    stage.app.config = Some(open_config(dir.path()));
    stage.frames(4);
    let bounds = |stage: &Stage, name: &str| {
        stage.node(Role::Button, &tr!(model_catalog::REVIEW_NAMED, name = name).to_string()).bounds().unwrap()
    };
    assert_eq!(stage.node(Role::Button, "Grid").toggled(), Some(Toggled::True));
    assert_eq!(bounds(&stage, "Free Voice").y0, bounds(&stage, "NC Translator").y0);
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::Button, "Grid".to_owned())));
    stage.key(Key::Right);
    stage.key(Key::Enter);
    assert!(bounds(&stage, "Free Voice").y1 < bounds(&stage, "NC Translator").y0);
    assert_eq!(stage.node(Role::Button, "List").toggled(), Some(Toggled::True));
    stage.key(Key::Enter);
    assert_eq!(stage.node(Role::Button, "List").toggled(), Some(Toggled::True));
    stage.app.config.take().unwrap().close();
    stage.app.config = Some(open_config(dir.path()));
    stage.app.group = Some(true);
    stage.frames(4);
    assert_eq!(stage.app.config.as_ref().unwrap().read(keys::CATALOG_LAYOUT), "list");
    assert!(bounds(&stage, "Free Voice").y1 < bounds(&stage, "NC Translator").y0);
    stage.click(Role::Button, "Grid");
    assert_eq!(bounds(&stage, "Free Voice").y0, bounds(&stage, "NC Translator").y0);
    assert_eq!(stage.app.config.as_ref().unwrap().read(keys::CATALOG_LAYOUT), "grid");
    assert!(stage.app.downloads.reviewed().is_none());
    stage.app.config.take().unwrap().close();
}

#[test]
fn switching_layout_keeps_progress_and_cancel_at_double_size() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().unwrap();
    let mut stage = Stage::new(json!({"jobs":{"nc":{
        "job_id":"j1", "action":"download", "phase":"downloading", "received_bytes":500, "total_bytes":1000,
    }}}));
    stage.app.config = Some(open_config(dir.path()));
    stage.app.theme = stage.app.theme.with_ui_scaling(200);
    stage.ctx.set_theme(stage.app.theme.to_cpui_theme());
    stage.target = Offscreen::new(600.0, 1050.0, 1.0).unwrap();
    stage.frames(4);
    let cancel = tr!(text::CANCEL_NAMED, name = "NC Translator").to_string();
    for choice in [model_catalog::layout::LIST, model_catalog::layout::GRID] {
        stage.click(Role::Button, &choice.to_string());
        assert_eq!(stage.node(Role::Button, &choice.to_string()).toggled(), Some(Toggled::True));
        let b = stage.node(Role::Button, &cancel).bounds().unwrap();
        assert!(b.x0 >= 0.0 && b.x1 <= 600.0 && b.y0 >= 0.0 && b.y1 <= 1050.0, "{b:?}");
        assert_eq!(stage.nodes().iter().filter(|(_, n)| n.role() == Role::ProgressIndicator).count(), 1);
    }
    stage.app.config.take().unwrap().close();
}
