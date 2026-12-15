//! The desktop app owns the VR page for the lifetime of the core.
use astarot_app::{install_ui_language, start_realtime_controller, startup_log};
use astarot_core::{
    config::{Environment, keys, schema::FONT_FAMILY_DEFAULT},
    controller::{Services, messages::plan::files::FileStatus},
    dispatch::VR_PANEL_ORIGIN,
    protocol::{ReplyTo, Request},
    vr_overlay::{layout::VrLayout, surface::PageHandoff},
};
use astarot_overlay::{OverlayBackend, OverlayError};
use astarot_ui::RealtimeController;
use astarot_ui_vr::{VrPage, VrPanelHost};
use segal_cpui::{FontConfig, FontStrategy};
use serde_json::{Value, json};
use std::sync::{Arc, mpsc};
use std::time::Duration;

pub(super) struct Worker {
    stop: mpsc::Sender<()>,
    thread: std::thread::JoinHandle<()>,
}

impl Worker {
    pub(super) fn stop(self) {
        let _ = self.stop.send(());
        if self.thread.join().is_err() {
            startup_log::line("VR panel thread failed");
        }
    }
}

pub(super) fn start(
    env: Environment,
    memory_secrets: bool,
    mut services: Services,
    overlay: Result<Box<dyn OverlayBackend>, OverlayError>,
    fonts: FontStrategy,
) -> (Arc<RealtimeController>, Worker) {
    let page = Arc::new(PageHandoff::default());
    services.vr.panel_surface = Some(page.clone());
    let controller = start_realtime_controller(env, memory_secrets, Some(services), overlay);
    install_ui_language(&controller.config());
    let (stop, stopped) = mpsc::channel();
    let realtime = controller.clone();
    // Keep processing laser input even while the desktop window is hidden in the tray.
    let thread = std::thread::spawn(move || {
        let config = realtime.config();
        let mut host: Option<VrPanelHost<VrPage>> = None;
        let mut stops = astarot_ui::io_flow::IoFlow::new();
        let mut delay = Duration::ZERO;
        while stopped.recv_timeout(delay) == Err(mpsc::RecvTimeoutError::Timeout) {
            if stops.stop_notice() == Some(astarot_i18n::keys::io_flow::STOPPING)
                && !stops.finish_switch(&realtime)
                && let Some(host) = &mut host
            {
                host.app_mut().state_read = None;
            }
            if !realtime.is_ready() || !config.read(keys::OVERLAY_VR_PANEL) {
                host = None;
                delay = Duration::from_millis(150);
                continue;
            }
            delay = Duration::from_millis(16);
            if tick(&realtime, &page, &fonts, &mut host, &mut stops).is_err() {
                startup_log::line("VR panel could not draw its page");
                host = None;
                delay = Duration::from_secs(2);
            }
        }
    });
    (controller, Worker { stop, thread })
}

fn request(controller: &RealtimeController, endpoint: &str, data: Value) {
    controller.backend().dispatcher().receive(Request {
        endpoint: Some(endpoint.into()),
        data,
        reply_to: ReplyTo {
            origin: Some(json!(VR_PANEL_ORIGIN)),
            request_id: None,
        },
    });
}

fn file_warning(gaps: bool, relocated: bool, saving: bool) -> Option<astarot_i18n::Key> {
    use astarot_i18n::keys::io_flow as words;
    match (gaps, relocated) {
        (true, true) => Some(words::FILE_GAP_AND_LOCATION),
        (true, false) => Some(if saving { words::FILE_PARTIAL } else { words::FILE_INCOMPLETE }),
        (false, true) => Some(words::FILE_LOCATION_CHECK),
        (false, false) => None,
    }
}

fn file_notices(files: &FileStatus) -> (Option<String>, Option<String>) {
    use astarot_i18n::keys::io_flow as words;
    let warning = file_warning(!files.gaps.is_empty(), !files.relocated.is_empty(), files.active.is_some())
        .map(|key| key.to_string());
    let numbers = |ids: &[u64]| ids.iter().map(u64::to_string).collect::<Vec<_>>().join(", ");
    let mut lines = Vec::new();
    if !files.finalizing.is_empty() {
        lines.push(astarot_i18n::tr!(words::FILE_FINISHING, n = numbers(&files.finalizing)).to_string());
    }
    if !files.finished.is_empty() {
        lines.push(astarot_i18n::tr!(words::FILE_FINISHED, n = numbers(&files.finished)).to_string());
    }
    let progress = (!lines.is_empty()).then(|| lines.join("\n"));
    (progress, warning)
}

fn tick(
    controller: &RealtimeController,
    page: &Arc<PageHandoff>,
    fonts: &FontStrategy,
    host: &mut Option<VrPanelHost<VrPage>>,
    stops: &mut astarot_ui::io_flow::IoFlow,
) -> Result<(), cpui::Error> {
    // The atlas dimensions alone do not identify the log size: several layouts
    // fit the same atlas. Use the layout the overlay itself announced.
    let Some(push) = controller.link().latest_push("/run/vr_panel_layout") else {
        return Ok(());
    };
    let panel = &push.result["regions"]["panel"];
    let (Some(w), Some(h)) = (panel[2].as_u64(), panel[3].as_u64()) else {
        return Ok(());
    };
    let layout = VrLayout::for_panel(w as u32, h as u32);
    let caption = controller.latest_caption();
    let language = astarot_i18n::language();
    let Some(host) = host.as_mut() else {
        let config = controller.config();
        let font =
            FontConfig::from_saved_family(&config.appearance().font_family, FONT_FAMILY_DEFAULT)
                .with_strategy(fonts.clone());
        // A desktop scaling preference must not shrink the wrist controls.
        let theme = astarot_ui::settings::theme_from_config(&config, true).with_ui_scaling(100);
        let app = VrPage::new(layout, theme, caption, language);
        *host = Some(VrPanelHost::attach(
            page.clone(),
            app,
            theme,
            &font,
            layout.atlas.0,
            layout.atlas.1,
        )?);
        request(
            controller,
            "/run/vr_panel_windows",
            json!({"log":false,"popup":false}),
        );
        request(controller, "/run/vr_panel_layout_rendered", json!([w, h]));
        return Ok(());
    };
    let changed = host.app().layout != layout;
    let open = host.app().open;
    let awaiting_resize = host.size() != layout.atlas;
    let core = controller.backend().core();
    if host.app().state_read.is_none_or(|at| at.elapsed() >= Duration::from_millis(500)) {
        let switches = core.active_features().into_iter().filter(|on| *on).count();
        host.app_mut().active_count = Some(switches + usize::from(core.talk_ai_active()));
        host.app_mut().state_read = Some(std::time::Instant::now());
    }
    let name = core.active_project_name().unwrap_or_else(|| words::PROJECT_DEFAULT.to_string());
    use astarot_i18n::keys::io_flow as words;
    let files = core.file_status();
    let (progress, warning) = file_notices(&files);
    let project = if let Some(notice) = stops.stop_notice() {
        notice.to_string()
    } else if files.active.is_some() {
        words::FILE_LIVE.to_string()
    } else if core.recording_phrase() {
        words::RECORDING_NOW.to_string()
    } else if let Some(count) = host.app().active_count {
        if count == 0 { astarot_i18n::tr!(words::IDLE_PLAN, name = name).to_string() }
        else { astarot_i18n::tr!(words::RUNNING_PLAN, name = name, count = count).to_string() }
    } else { astarot_i18n::tr!(words::ACTIVE_PROJECT, name = name).to_string() };
    host.pump_then_update(|page| {
        let changed = page.update(layout, caption, language);
        let notices_changed = page.update_notices(project, progress, warning);
        let redraw = changed || notices_changed || page.saving != files.active;
        page.saving = files.active;
        redraw
    })?;
    if host.size() == layout.atlas && (changed || awaiting_resize) {
        request(controller, "/run/vr_panel_layout_rendered", json!([w, h]));
    }
    if open != host.app().open {
        request(
            controller,
            "/run/vr_panel_windows",
            json!({"log":host.app().open,"popup":false}),
        );
    }
    if let Some(id) = host.app_mut().stop_files.take() {
        core.stop_file_run(id);
    }
    if std::mem::take(&mut host.app_mut().stop_all) {
        stops.switch(controller, astarot_ui::io_flow::ProjectAction::StopAll);
        host.app_mut().state_read = None;
    }
    if std::mem::take(&mut host.app_mut().recall) {
        request(controller, "/run/vr_panel_recall_log", Value::Null);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::vr_overlay::{
        layout::VrLayout, math, runtime::fake::FakeVr, surface::PointerInput,
    };
    use std::time::{Duration, Instant};

    fn wait(what: &str, ready: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        while !ready() {
            assert!(Instant::now() < until, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn old_warnings_leave_room_for_the_new_save_status() {
        let _language = astarot_i18n::testing::use_language("en");
        use astarot_i18n::keys::io_flow as words;
        let mut files = FileStatus {
            finalizing: vec![2],
            gaps: vec![("first".into(), 0)],
            relocated: vec![(1, "first".into())],
            ..Default::default()
        };
        let warning = Some(words::FILE_GAP_AND_LOCATION.to_string());
        assert_eq!(file_notices(&files), (Some(astarot_i18n::tr!(words::FILE_FINISHING, n = 2).to_string()), warning.clone()));
        files.finalizing.clear();
        files.finished.push(2);
        assert_eq!(file_notices(&files), (Some(astarot_i18n::tr!(words::FILE_FINISHED, n = 2).to_string()), warning.clone()));
        files.active = Some(5);
        files.finalizing = vec![3, 4];
        let message = file_notices(&files).0.unwrap();
        assert!(message.contains(&astarot_i18n::tr!(words::FILE_FINISHED, n = 2).to_string()));
        assert!(message.contains("3, 4"));
        files.finalizing.clear();
        files.finished.clear();
        files.gaps.push(("third".into(), 0));
        assert_eq!(file_notices(&files), (None, warning));
    }

    #[test]
    fn an_earlier_gap_does_not_hide_a_later_location_warning() {
        use astarot_i18n::keys::io_flow as words;
        for saving in [false, true] {
            assert_eq!(file_warning(true, true, saving), Some(words::FILE_GAP_AND_LOCATION));
            assert_eq!(file_warning(false, true, saving), Some(words::FILE_LOCATION_CHECK));
            assert_eq!(file_warning(false, false, saving), None);
        }
        assert_eq!(file_warning(true, false, true), Some(words::FILE_PARTIAL));
        assert_eq!(file_warning(true, false, false), Some(words::FILE_INCOMPLETE));
    }

    #[test]
    fn desktop_publishes_both_vr_regions_and_the_launcher_opens_the_panel() {
        let dir = tempfile::tempdir().unwrap();
        let env = Environment {
            version: env!("CARGO_PKG_VERSION").into(),
            state_dir: dir.path().into(),
            data_dir: dir.path().into(),
            app_dir: dir.path().into(),
            platform: astarot_core::config::Platform::current(),
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let settings = json!({
            "OSC_QUERY": false,
            "OVERLAY_VR_PANEL": true,
            "OVERLAY_VR_PANEL_SETTINGS": {"width": 1100, "height": 800}
        });
        std::fs::write(dir.path().join("config.json"), settings.to_string()).unwrap();
        let vr = FakeVr::running();
        vr.with(|s| s.page_pixels = Some(Vec::new()));
        let mut services = Services::default();
        services.vr.runtime = Arc::new(vr.clone());
        let (controller, worker) = start(
            env,
            true,
            services,
            Err(OverlayError::Unsupported("headless")),
            FontStrategy::OsJapanese,
        );
        assert!(controller.wait_ready(Duration::from_secs(15)));
        let page = controller
            .backend()
            .core()
            .services()
            .vr
            .panel_surface
            .as_ref()
            .expect("desktop must install the VR page before core startup");
        let layout = VrLayout::for_panel(1100, 800);
        wait("launcher texture", || {
            vr.handle("ASTAROT3")
                .is_some_and(|h| vr.with(|s| s.visible.contains(&h) && s.textures.contains_key(&h)))
        });
        let id = page.find().unwrap();
        let frame = page.capture(id).unwrap();
        assert_eq!((frame.width, frame.height), layout.atlas);
        // The first upload deliberately clears the launcher during the pending intro.
        // Wait for a visible button before sending any input that could force a repaint.
        let (lx, ly, lw, lh) = layout.launcher;
        wait("launcher mask lifted", || {
            vr.with(|s| {
                let row = ((ly + lh / 2) * frame.width + lx) as usize * 4;
                s.page_pixels
                    .as_ref()
                    .unwrap()
                    .get(row..row + lw as usize * 4)
                    .is_some_and(|line| line.chunks_exact(4).any(|p| p[3] != 0))
            })
        });
        let pixels = vr.with(|s| s.page_pixels.take().unwrap());
        assert_eq!(pixels.len(), frame.bgra.len());
        for (x, y, w, h) in [layout.panel, layout.launcher] {
            let ink = (y..y + h)
                .flat_map(|row| {
                    let start = ((row * frame.width + x) * 4) as usize;
                    pixels[start..start + (w * 4) as usize].chunks_exact(4)
                })
                .filter(|p| p[3] > 0 && p[..3].iter().all(|c| *c > 160))
                .count();
            eprintln!("VR region {x},{y} {w}x{h}: {ink} bright visible pixels");
            assert!(ink > 20, "no visible text at {x},{y}: {ink}");
        }
        let panel = vr.handle("ASTAROT2").unwrap();
        assert!(!vr.with(|s| s.visible.contains(&panel)));
        let click = |offset| {
            let (x, y) = (i64::from(lx + offset), i64::from(ly + lh / 2));
            page.pointer(id, PointerInput::Down { x, y });
            page.pointer(id, PointerInput::Up { x, y });
        };
        click(120);
        wait("log opened", || {
            vr.with(|s| s.visible.contains(&panel) && s.textures.contains_key(&panel))
        });
        let (px, py, width, _) = layout.panel;
        // CPUI insets the overlay by 4 px. Hit both ends of the 56 px control.
        for offset in [4, 59] {
            let epoch = controller.backend().core().delivery_epoch();
            let (x, y) = (i64::from(px + width - 65), i64::from(py + offset));
            page.pointer(id, PointerInput::Down { x, y });
            page.pointer(id, PointerInput::Up { x, y });
            wait("the VR stop reaches the same plan", || controller.backend().core().delivery_epoch() > epoch);
        }
        let before = vr.with(|s| s.placed[&panel]);
        let mut head = math::IDENTITY;
        math::set_axis(&mut head, 3, [1.0, 0.0, 0.0]);
        vr.set_pose(0, Some(head));
        click(600);
        wait("log recalled", || vr.with(|s| s.placed[&panel] != before));
        click(120);
        wait("log closed", || vr.with(|s| !s.visible.contains(&panel)));
        controller.send_request("/set/disable/overlay_vr_panel", None);
        wait("page released", || !page.alive(id));
        controller.send_request("/set/enable/overlay_vr_panel", None);
        wait("new page", || page.find().is_some_and(|new| new != id));
        worker.stop();
        controller.shutdown();
    }
}
