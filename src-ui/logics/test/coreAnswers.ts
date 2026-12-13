import type { VcRuntimeCatalog } from "../voice/useVcRuntimes.ts";
import type { Hotkeys } from "../store.ts";
import { readFileSync } from "node:fs";
import type { ModelKinds } from "../voice/modelCatalog.ts";
import type { SetupCatalog } from "../setup/firstRunSetup.ts";

// The core's own answers on a fresh configuration (tests/contracts/core_payloads.json,
// written by native/core/tests/ui_payloads.rs), for the tests that need an answer of the core's
// shape (#1334).
const payloads: unknown = JSON.parse(readFileSync(new URL("../../../tests/contracts/core_payloads.json", import.meta.url), "utf8"));
export const CORE_ANSWERS = (typeof payloads === "object" && payloads !== null && "answers" in payloads
    ? payloads.answers : {}) as Readonly<Record<string, unknown>>;

// A write or a command that answers with the state it changed, and a change the core sends itself,
// has its read's answer, which the core gives as well. A message the core sends for the log has
// the shape of its answer to a typed message. The notices for the log are the core's own
// (ui_payloads.rs makes it send them).
export const READ_OF: Readonly<Record<string, string>> = {
    "/run/start_vc_runtime_setup": "/get/data/vc_runtime_state",
    "/run/cancel_vc_runtime_setup": "/get/data/vc_runtime_state",
    "/run/start_model_download": "/get/data/model_download_state",
    "/run/check_model_download": "/get/data/model_download_state",
    "/run/verify_model_download": "/get/data/model_download_state",
    "/run/cancel_model_download": "/get/data/model_download_state",
    "/run/apply_model_download": "/get/data/model_download_state",
    "/run/refresh_model_download_hardware": "/get/data/model_download_hardware",
    "/run/register_user_model": "/get/data/user_models",
    "/run/remove_user_model": "/get/data/user_models",
    "/run/apply_user_model": "/get/data/user_models",
    "/run/register_translation_catalog_entry": "/get/data/translation_catalog",
    "/run/remove_translation_catalog_entry": "/get/data/translation_catalog",
    "/run/use_translation_catalog_entry": "/get/data/translation_catalog",
    "/run/register_transcription_catalog_entry": "/get/data/transcription_catalog",
    "/run/remove_transcription_catalog_entry": "/get/data/transcription_catalog",
    "/run/use_transcription_catalog_entry": "/get/data/transcription_catalog",
    "/run/enable_tts": "/get/data/voice_status",
    "/run/disable_tts": "/get/data/voice_status",
    "/run/stop_voice": "/get/data/voice_status",
    "/run/mute_voice": "/get/data/voice_route",
    "/run/resume_voice": "/get/data/voice_route",
    "/set/disable/managed_route_rename_notice": "/get/data/voice_route",
    "/run/start_speech_server": "/get/data/speech_server_state",
    "/run/stop_speech_server": "/get/data/speech_server_state",
    "/run/start_direct_voice": "/get/data/direct_voice_state",
    "/run/overlay_small_log_settings": "/get/data/overlay_small_log_settings",
    "/run/overlay_large_log_settings": "/get/data/overlay_large_log_settings",
    "/run/stop_direct_voice": "/get/data/direct_voice_state",
    "/set/data/voice_settings": "/get/data/voice_settings",
    "/set/data/speech_server_settings": "/get/data/speech_server_settings",
    "/set/data/direct_voice_settings": "/get/data/direct_voice_state",
    "/set/data/realtime_asr_settings": "/get/data/realtime_asr_settings",
    "/set/data/selected_tab_no": "/get/data/selected_tab_no",
    "/set/data/selected_your_languages": "/get/data/selected_your_languages",
    "/run/selected_your_languages": "/get/data/selected_your_languages",
    "/set/data/selected_target_languages": "/get/data/selected_target_languages",
    "/run/selected_target_languages": "/get/data/selected_target_languages",
    "/set/data/selected_translation_engines": "/get/data/selected_translation_engines",
    "/run/selected_translation_engines": "/get/data/selected_translation_engines",
    "/run/translation_engines": "/get/data/selectable_translation_engines",
    "/run/selectable_language_list": "/get/data/selectable_language_list",
    "/run/vr_panel_layout": "/get/data/vr_panel_layout",
    "/run/transcription_send_mic_message": "/run/send_message_box",
    "/run/transcription_receive_speaker_message": "/run/send_message_box",
    "/run/transcription_ocr_message": "/run/send_message_box",
};

// The core's answer to an endpoint, or to the read whose answer a write gives; undefined without one.
export const coreAnswerOf = (endpoint: string): unknown => CORE_ANSWERS[READ_OF[endpoint] ?? endpoint];

// The core's model catalog, as the setup and the recommendations read it.
export const CORE_SETUP_CATALOG = coreAnswerOf("/get/data/model_download_catalog") as SetupCatalog;

// The kinds of model the core sends with its catalog (#1579), for a test's catalog of its own.
export const CORE_MODEL_KINDS = (coreAnswerOf("/get/data/model_download_catalog") as { kinds: ModelKinds }).kinds;

export const CORE_RUNTIME_ROLES = (coreAnswerOf("/get/data/vc_runtime_catalog") as VcRuntimeCatalog).roles;

// The hotkeys of a fresh configuration, as the core answers them.
export const CORE_HOTKEYS = coreAnswerOf("/get/data/hotkeys") as Hotkeys;
