import { getDefaultStore, useAtomValue } from "jotai";
import type { Atom } from "jotai";
import { createAtomWithHook } from "@store";
import type { AtomPayload, AtomState, UpdateOptions } from "@store";
import { settingPendingControl } from "../../common/pendingRequestRecovery.ts";
import vr_layout from "../../../../tests/contracts/vr_layout.json";
import { DEFAULT_AVATAR_PARAMETERS } from "../../avatarParameters/avatarParameters.ts";
import { EMPTY_SAVED_PHRASES } from "../../savedPhrases/savedPhrases.ts";
import { DEFAULT_CORE_ROUTES } from "../../routes/routeSwitches.ts";

import {
    ctranslate2_weight_type_status,
    ui_configs,
} from "@ui_configs";

import {
    useSettingsLogics,
    useConfigFunctions,
} from "./useSettingsLogics";
import type { SettingFields, SettingLogicsEntry } from "./useSettingsLogics";
import { settingAnswers, settingRoutes } from "./settingAnswers.ts";
import type { SettingAnswer, SettingUpdate } from "./settingAnswers.ts";
import { registerReceivers } from "../../state/domainReceivers.ts";
import type { AnySettingDefinition, CategoryApi, ConfigFunctions, SettingCategory, SettingName, SettingValues } from "./settingTypes.ts";

// Talk AI's free-text settings (#1504: Gemini Live's model, the answer's voice, the instructions)
// start empty and are typed in a field. Their entries take these two keys from here, in the place
// the keys have in every entry, and still write out the keys the tests read as text.
const TALK_AI_TEXT = { default_value: "", ui_template_id: "input" } as const;

// Each entry's default_value is checked against its setting's type (SettingValues in settingTypes.ts).
// It is what the page shows before the backend's first answer, and after a read at start-up that
// failed: the core's default (tools/spec_core_catalog.json), or an empty value where the page waits
// for the core (a device, a model, a path, a number shown only once known). settingDefaults.test.ts
// checks it.
// Tests read these entries as text, so keep their keys in the order written.
export const SETTINGS_ARRAY = [
    {
        Category: "Device",
        Base_Name: "SpeakerDeviceOptions",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_speaker_device_options",
        response_transform: "deviceOptionsToObject",
    },
    {
        Category: "Device",
        Base_Name: "SelectedSpeakerDeviceId",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_speaker_device_id",
    },
    {
        Category: "Device",
        Base_Name: "MicDeviceOptions",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_mic_device_options",
        response_transform: "deviceOptionsToObject",
    },
    {
        Category: "Device",
        Base_Name: "SelectedMicDeviceId",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_mic_device_id",
    },
    // Device
    {
        Category: "Device",
        Base_Name: "EnableAutoMicSelect",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "auto_mic_select",
    },
    {
        Category: "Device",
        Base_Name: "MicHostList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_mic_host_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Device",
        Base_Name: "MicDeviceList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_mic_device_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Device",
        Base_Name: "SelectedMicHost",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_mic_host",
    },
    {
        Category: "Device",
        Base_Name: "SelectedMicDevice",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_mic_device",
    },
    // UI上は感度設定のラジオボタン（VAD/自動/手動）の一部として扱われるが、
    // バックエンド側はリスト形式ではなく単独のON/OFFエンドポイント（/set/enable, /set/disable）のため例外的に"toggle"として定義
    {
        Category: "Device",
        Base_Name: "MicVadFilter",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "mic_vad_filter",
    },
    {
        Category: "Device",
        Base_Name: "EnableAutomaticMicThreshold",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "mic_automatic_threshold",
    },
    {
        Category: "Device",
        Base_Name: "MicThreshold",
        default_value: 300,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "mic_threshold",
    },
    {
        Category: "Device",
        Base_Name: "EnableAutoSpeakerSelect",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "auto_speaker_select",
    },
    {
        Category: "Device",
        Base_Name: "SpeakerDeviceList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_speaker_device_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Device",
        Base_Name: "SelectedSpeakerDevice",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_speaker_device",
    },
    // UI上は感度設定のラジオボタン（VAD/自動/手動）の一部として扱われるが、
    // バックエンド側はリスト形式ではなく単独のON/OFFエンドポイント（/set/enable, /set/disable）のため例外的に"toggle"として定義
    {
        Category: "Device",
        Base_Name: "SpeakerVadFilter",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "speaker_vad_filter",
    },
    {
        // Whether this build has a VAD engine. Without one the VAD option is shown unavailable
        // and a saved VAD switch cuts nothing (phrases are cut by volume).
        Category: "Device",
        Base_Name: "VadAvailable",
        default_value: false,
        ui_template_id: "custom",
        logics_template_id: "get_only",
        base_endpoint_name: "vad_available",
    },
    {
        Category: "Device",
        Base_Name: "EnableAutomaticSpeakerThreshold",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "speaker_automatic_threshold",
    },
    {
        Category: "Device",
        Base_Name: "SpeakerThreshold",
        default_value: 300,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "speaker_threshold",
    },

    // Appearance
    {
        Category: "Appearance",
        Base_Name: "UiLanguage",
        default_value: "en",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "ui_language",
    },
    {
        Category: "Appearance",
        Base_Name: "UiScaling",
        default_value: 100,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "ui_scaling",
    },
    {
        Category: "Appearance",
        Base_Name: "MessageLogUiScaling",
        default_value: 100,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "textbox_ui_scaling",
    },
    {
        Category: "Appearance",
        Base_Name: "SendMessageButtonType",
        default_value: "show",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "send_message_button_type",
    },
    // How the model catalogs lay out their cards (the settings' catalogs, catalogLayout.tsx):
    // "grid" or "list", one for every catalog and saved. A new install starts with the grid.
    {
        Category: "Appearance",
        Base_Name: "CatalogLayout",
        default_value: "grid",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "catalog_layout",
    },
    // The app's theme (#965, logics/theme/themes.ts): the preset in use, or "custom", and the user's
    // own base and accent colours. The default is the brand's Dark Plum and Lilac.
    {
        Category: "Appearance",
        Base_Name: "Theme",
        default_value: { preset: "dark_plum", custom: { base: "#261633", accent: "#a47af5" } },
        ui_template_id: "custom",
        logics_template_id: "get_set",
        base_endpoint_name: "theme",
    },
    {
        Category: "Appearance",
        Base_Name: "ShowResendButton",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "show_resend_button",
    },
    {
        Category: "Appearance",
        Base_Name: "SelectedFontFamily",
        default_value: "Yu Gothic UI",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "font_family",
    },
    {
        Category: "Appearance",
        Base_Name: "Transparency",
        default_value: 100,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "transparency",
    },

    // The tray companion (#355), on the appearance page. A category of its own: the VR panel is sent
    // the appearance settings (vrPanelWire.ts), and it has no use for these.
    {
        // The hexagram at a screen edge (src-tauri/src/companion.rs), the one switch of the tray
        // companion: the tray icon and the control panel are there in every run. Off by default.
        // The tray companion used to be an experimental feature; the core carries a saved
        // EXPERIMENTAL_FEATURES.tray_companion over to this switch.
        Category: "TrayCompanion",
        Base_Name: "TrayCompanionHexagram",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "tray_companion_hexagram",
    },
    {
        // The screen edge the hexagram hides at.
        Category: "TrayCompanion",
        Base_Name: "TrayCompanionEdge",
        default_value: "right",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "tray_companion_edge",
    },
    {
        // The monitor the hexagram shows on; empty for the primary monitor.
        Category: "TrayCompanion",
        Base_Name: "TrayCompanionMonitor",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "tray_companion_monitor",
    },
    {
        // The hexagram has told, the first time it came out, that the wheel turns it (#536).
        Category: "TrayCompanion",
        Base_Name: "TrayCompanionWheelHintShown",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "get_set",
        base_endpoint_name: "tray_companion_wheel_hint_shown",
    },
    {
        // Where along its edge the hexagram is: start, center or end (#1502).
        Category: "TrayCompanion",
        Base_Name: "TrayCompanionPosition",
        default_value: "center",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "tray_companion_position",
    },
    {
        // How far the hexagram was turned, in points of 60° (0 to 5, #1502); the hexagram keeps it.
        Category: "TrayCompanion",
        Base_Name: "TrayCompanionRotation",
        default_value: 0,
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "tray_companion_rotation",
    },

    // Translation
    // CTranslate2/Whisper weights
    {
        Category: "Translation",
        Base_Name: "CTranslate2WeightTypeStatus",
        default_value: ctranslate2_weight_type_status,
        ui_template_id: "list",
        logics_template_id: "weight_download_status",
        base_endpoint_name: "ctranslate2_weight",
    },
    {
        Category: "Translation",
        Base_Name: "SelectedCTranslate2WeightType",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "selected_ctranslate2_weight_type",
    },
    {
        Category: "Translation",
        Base_Name: "SelectedTranslationComputeType",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_translation_compute_type",
    },
    {
        Category: "Translation",
        Base_Name: "SelectableTranslationComputeDeviceList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        base_endpoint_name: "selectable_translation_compute_device_list",
        response_transform: "transformToIndexedArray",
    },
    {
        Category: "Translation",
        Base_Name: "SelectedTranslationComputeDevice",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "selected_translation_compute_device",
    },
    // DeepL
    {
        Category: "Translation",
        Base_Name: "DeepLAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "deepl_auth_key",
    },
    // Google Cloud Translation (official API, core only)
    {
        Category: "Translation",
        Base_Name: "GoogleCloudAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "google_cloud_auth_key",
    },
    // Papago Translation of NAVER Cloud Platform (official API, core only)
    {
        Category: "Translation",
        Base_Name: "PapagoClientID",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "papago_client_id",
    },
    {
        Category: "Translation",
        Base_Name: "PapagoAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "papago_auth_key",
    },
    // Plamo
    {
        Category: "Translation",
        Base_Name: "PlamoAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "plamo_auth_key",
    },
    {
        Category: "Translation",
        Base_Name: "SelectablePlamoModelList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_plamo_model_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Translation",
        Base_Name: "SelectedPlamoModel",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_plamo_model",
    },
    // Gemini
    {
        Category: "Translation",
        Base_Name: "GeminiAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "gemini_auth_key",
    },
    {
        Category: "Translation",
        Base_Name: "SelectableGeminiModelList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_gemini_model_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Translation",
        Base_Name: "SelectedGeminiModel",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_gemini_model",
    },
    // OpenAI
    {
        Category: "Translation",
        Base_Name: "OpenAIAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "openai_auth_key",
    },
    {
        Category: "Translation",
        Base_Name: "SelectableOpenAIModelList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_openai_model_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Translation",
        Base_Name: "SelectedOpenAIModel",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_openai_model",
    },
    // Groq
    {
        Category: "Translation",
        Base_Name: "GroqAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "groq_auth_key",
    },
    {
        Category: "Translation",
        Base_Name: "SelectableGroqModelList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_groq_model_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Translation",
        Base_Name: "SelectedGroqModel",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_groq_model",
    },
    // Open Router
    {
        Category: "Translation",
        Base_Name: "OpenRouterAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "openrouter_auth_key",
    },
    {
        Category: "Translation",
        Base_Name: "SelectableOpenRouterModelList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_openrouter_model_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Translation",
        Base_Name: "SelectedOpenRouterModel",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_openrouter_model",
    },
    // LM Studio
    {
        Category: "Translation",
        Base_Name: "LMStudioURL",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "lmstudio_url",
    },
    {
        Category: "Translation",
        Base_Name: "SelectableLMStudioModelList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_lmstudio_model_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Translation",
        Base_Name: "SelectedLMStudioModel",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_lmstudio_model",
    },
    // OpenAI Compatible (URL + Auth Key)
    {
        Category: "Translation",
        Base_Name: "OpenAICompatibleURL",
        default_value: "https://api.openai.com/v1",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "openai_compatible_url",
    },
    {
        Category: "Translation",
        Base_Name: "OpenAICompatibleAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "openai_compatible_auth_key",
    },
    {
        Category: "Translation",
        Base_Name: "SelectableOpenAICompatibleModelList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_openai_compatible_model_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Translation",
        Base_Name: "SelectedOpenAICompatibleModel",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_openai_compatible_model",
    },
    // Ollama
    {
        Category: "Translation",
        Base_Name: "OllamaURL",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "ollama_url",
    },
    {
        Category: "Translation",
        Base_Name: "SelectableOllamaModelList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_ollama_model_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Translation",
        Base_Name: "SelectedOllamaModel",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_ollama_model",
    },
    // What the AI translation engines (the APIs with a model, LM Studio, Ollama, OpenAI compatible)
    // are asked besides the text (#392): a temperature as text ("" sends none) and instructions
    // added to their prompt ("" adds none).
    {
        Category: "Translation",
        Base_Name: "LLMTranslationTemperature",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "llm_translation_temperature",
    },
    {
        Category: "Translation",
        Base_Name: "LLMTranslationInstructions",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "llm_translation_instructions",
    },

    // Transcription
    // Mic
    {
        Category: "Transcription",
        Base_Name: "MicRecordTimeout",
        default_value: 0,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "mic_record_timeout",
    },
    {
        Category: "Transcription",
        Base_Name: "MicPhraseTimeout",
        default_value: 0,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "mic_phrase_timeout",
    },
    {
        Category: "Transcription",
        Base_Name: "MicMaxWords",
        default_value: 0,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "mic_max_phrases",
    },
    {
        // A recognized microphone line waits in the message box until the user sends it (#1622).
        Category: "Transcription",
        Base_Name: "EnableMicConfirmBeforeSend",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "mic_confirm_before_send",
    },
    {
        Category: "Transcription",
        Base_Name: "MicWordFilterList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        base_endpoint_name: "mic_word_filter",
    },
    // Speaker
    {
        Category: "Transcription",
        Base_Name: "SpeakerRecordTimeout",
        default_value: 0,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "speaker_record_timeout",
    },
    {
        Category: "Transcription",
        Base_Name: "SpeakerPhraseTimeout",
        default_value: 0,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "speaker_phrase_timeout",
    },
    {
        Category: "Transcription",
        Base_Name: "SpeakerMaxWords",
        default_value: 0,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "speaker_max_phrases",
    },
    // Engines
    {
        Category: "Transcription",
        Base_Name: "SelectedTranscriptionEngine",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "selected_transcription_engine",
    },
    // Engines the backend can use now: the local ones, plus each cloud engine
    // whose key it has accepted.
    {
        Category: "Transcription",
        Base_Name: "SelectableTranscriptionEngines",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_only",
        base_endpoint_name: "selectable_transcription_engines",
    },
    // Cloud transcription (Groq / OpenAI / custom Whisper server, Deepgram)
    {
        Category: "Transcription",
        Base_Name: "GroqWhisperAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "groq_whisper_auth_key",
    },
    {
        Category: "Transcription",
        Base_Name: "SelectableGroqWhisperModelList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_groq_whisper_model_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Transcription",
        Base_Name: "SelectedGroqWhisperModel",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_groq_whisper_model",
    },
    {
        Category: "Transcription",
        Base_Name: "OpenAIWhisperAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "openai_whisper_auth_key",
    },
    {
        Category: "Transcription",
        Base_Name: "SelectableOpenAIWhisperModelList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_openai_whisper_model_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Transcription",
        Base_Name: "SelectedOpenAIWhisperModel",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_openai_whisper_model",
    },
    {
        Category: "Transcription",
        Base_Name: "CustomWhisperURL",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "custom_whisper_url",
    },
    {
        Category: "Transcription",
        Base_Name: "CustomWhisperAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "custom_whisper_auth_key",
    },
    {
        Category: "Transcription",
        Base_Name: "SelectableCustomWhisperModelList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_custom_whisper_model_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Transcription",
        Base_Name: "SelectedCustomWhisperModel",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_custom_whisper_model",
    },
    {
        Category: "Transcription",
        Base_Name: "DeepgramAuthKey",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_set_delete",
        base_endpoint_name: "deepgram_auth_key",
    },
    {
        Category: "Transcription",
        Base_Name: "SelectableDeepgramModelList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selectable_deepgram_model_list",
        response_transform: "arrayToObject",
    },
    {
        Category: "Transcription",
        Base_Name: "SelectedDeepgramModel",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "selected_deepgram_model",
    },
    // The OpenAI-compatible cloud engines drop segments below these thresholds. The
    // transcription page shows them under the cloud engines (WhisperSegmentFilter_Box).
    {
        Category: "Transcription",
        Base_Name: "MicAvgLogprob",
        default_value: 0,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "mic_avg_logprob",
    },
    {
        Category: "Transcription",
        Base_Name: "MicNoSpeechProb",
        default_value: 0,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "mic_no_speech_prob",
    },
    {
        Category: "Transcription",
        Base_Name: "SpeakerAvgLogprob",
        default_value: 0,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "speaker_avg_logprob",
    },
    {
        Category: "Transcription",
        Base_Name: "SpeakerNoSpeechProb",
        default_value: 0,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "speaker_no_speech_prob",
    },

    // OCR
    {
        Category: "Ocr",
        Base_Name: "OcrWindowTitle",
        default_value: "VRChat",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "ocr_window_title",
    },
    {
        Category: "Ocr",
        Base_Name: "SelectableOcrSourceLanguageList",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_set",
        base_endpoint_name: "selectable_ocr_source_languages",
        response_transform: "arrayToObject",
    },
    {
        Category: "Ocr",
        Base_Name: "OcrSourceLanguage",
        default_value: "auto",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "ocr_source_language",
    },
    {
        Category: "Ocr",
        Base_Name: "OcrPollIntervalMs",
        default_value: 750,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "ocr_poll_interval_ms",
    },
    {
        Category: "Ocr",
        Base_Name: "OcrMinConfidence",
        default_value: 0.85,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "ocr_min_confidence",
    },
    {
        Category: "Ocr",
        Base_Name: "OcrBubbleMinTextLength",
        default_value: 2,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "ocr_bubble_min_text_length",
    },
    {
        Category: "Ocr",
        Base_Name: "OcrCaptureRegion",
        default_value: { x: 0, y: 0, width: 1, height: 1 },
        ui_template_id: "custom",
        logics_template_id: "get_set",
        base_endpoint_name: "ocr_capture_region",
    },
    {
        Category: "Ocr",
        Base_Name: "OcrVrCaptureRegion",
        default_value: { x: 0, y: 0, width: 1, height: 1 },
        ui_template_id: "custom",
        logics_template_id: "get_set",
        base_endpoint_name: "ocr_vr_capture_region",
    },
    {
        // Worker state only: polling this never opens a capture device.
        Category: "Ocr",
        Base_Name: "OcrCaptureStatus",
        default_value: null,
        ui_template_id: "custom",
        logics_template_id: "get_only",
        base_endpoint_name: "ocr_capture_status",
    },
    {
        Category: "Ocr",
        Base_Name: "OcrChatboxFilter",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "ocr_chatbox_filter",
    },
    {
        // Only takes effect once the detector download is present (see readiness).
        Category: "Ocr",
        Base_Name: "OcrUseChatboxDetector",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "ocr_use_chatbox_detector",
    },
    {
        // Linux: restores the shared window without the desktop's dialog. Not shown;
        // saved by useOcrSharedWindow after each sharing, so it has no "saved" notice.
        Category: "Ocr",
        Base_Name: "OcrPortalRestoreToken",
        default_value: "",
        ui_template_id: "custom",
        logics_template_id: "get_only",
        base_endpoint_name: "ocr_portal_restore_token",
    },
    {
        // Probes the window; requested by the OCR page, not at start-up.
        Category: "Ocr",
        Base_Name: "OcrReadiness",
        default_value: null,
        ui_template_id: "custom",
        logics_template_id: "get_only",
        base_endpoint_name: "ocr_readiness",
    },
    {
        // Only whether the language's models are here (files, no window probe):
        // collected at start-up for the main screen's chat reading switch.
        Category: "Ocr",
        Base_Name: "OcrModelReadiness",
        default_value: null,
        ui_template_id: "custom",
        logics_template_id: "get_only",
        base_endpoint_name: "ocr_model_readiness",
    },

    // Vr
    {
        Category: "Vr",
        Base_Name: "IsEnabledOverlaySmallLog",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "overlay_small_log",
    },
    {
        Category: "Vr",
        Base_Name: "OverlaySmallLogSettings",
        default_value: ui_configs.overlay_small_log_default_settings,
        ui_template_id: "object",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "overlay_small_log_settings",
    },
    {
        Category: "Vr",
        Base_Name: "IsEnabledOverlayLargeLog",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "overlay_large_log",
    },
    {
        Category: "Vr",
        Base_Name: "OverlayLargeLogSettings",
        default_value: ui_configs.overlay_large_log_default_settings,
        ui_template_id: "object",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "overlay_large_log_settings",
    },
    {
        // Captions over the desktop. The UI draws them in its own window
        // (CaptionOverlayController); the backend only keeps the setting.
        Category: "Vr",
        Base_Name: "IsEnabledOverlayDesktop",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "overlay_desktop",
    },
    {
        Category: "Vr",
        Base_Name: "OverlayDesktopSettings",
        default_value: ui_configs.overlay_desktop_default_settings,
        ui_template_id: "object",
        logics_template_id: "get_set",
        base_endpoint_name: "overlay_desktop_settings",
    },
    {
        // Where the caption window was dragged with Ctrl held; x and y are null on the band
        // the "position" setting picks.
        Category: "Vr",
        Base_Name: "OverlayDesktopPlacement",
        default_value: ui_configs.overlay_desktop_default_placement,
        ui_template_id: "object",
        logics_template_id: "get_set",
        base_endpoint_name: "overlay_desktop_placement",
    },
    {
        // The flow overlay: the desktop strip on or off, and how many recent inputs it and the
        // VR window list (1 by default, up to 3).
        Category: "Vr",
        Base_Name: "IoFlowOverlaySettings",
        default_value: { desktop: false, count: 1 },
        ui_template_id: "object",
        logics_template_id: "get_set",
        base_endpoint_name: "io_flow_overlay_settings",
    },
    {
        Category: "Vr",
        Base_Name: "OverlayShowOnlyTranslatedMessages",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "overlay_show_only_translated_messages",
    },
    {
        // The subtitles' font, one of this PC's ("" is automatic). No font is bundled.
        Category: "Vr",
        Base_Name: "OverlayFontFamily",
        default_value: "",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "overlay_font_family",
    },
    {
        // The languages no font on this PC can draw (Linux without CJK fonts, say). Asked for
        // when the settings open; not part of the start-up answer.
        Category: "Vr",
        Base_Name: "OverlayFontMissingLanguages",
        default_value: [],
        ui_template_id: "list",
        logics_template_id: "get_only",
        base_endpoint_name: "overlay_font_missing_languages",
    },
    {
        // VR UI (手首のランチャーと各ウィンドウ)。字幕のオーバーレイとは別にON/OFFする
        Category: "Vr",
        Base_Name: "IsEnabledOverlayVrPanel",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "overlay_vr_panel",
    },
    {
        // VR UIのログウィンドウの固定先 (Playspace / LeftHand / RightHand / HMD)。操作バーで変える。
        // 掴みや呼び戻しで変わったときもバックエンドから届く
        Category: "Vr",
        Base_Name: "OverlayVrPanelAnchor",
        default_value: "Playspace",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "overlay_vr_panel_anchor",
    },
    {
        // VR UIのログウィンドウのロック (掴めなくする)。操作バーで変える
        Category: "Vr",
        Base_Name: "OverlayVrPanelLocked",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "overlay_vr_panel_locked",
    },
    {
        // VR UIのログの文字の大きさ (14〜28px)。操作バーの A−／A＋ で変える
        Category: "Vr",
        Base_Name: "OverlayVrPanelFontSize",
        default_value: 17,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "overlay_vr_panel_font_size",
    },
    {
        // VR画面の並び (ログの大きさで変わる)。Python (models/overlay) が決めて知らせる。既定は vr_layout.json
        Category: "Vr",
        Base_Name: "VrPanelLayout",
        default_value: vr_layout,
        ui_template_id: "object",
        logics_template_id: "get_only",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "vr_panel_layout",
    },
    {
        // VR UIのランチャーを付ける手 (LeftHand / RightHand)。VR設定で変える
        Category: "Vr",
        Base_Name: "OverlayVrLauncherHand",
        default_value: "LeftHand",
        ui_template_id: "select",
        logics_template_id: "get_set",
        add_endpoint_run_array: ["from_backend"], // 「ランチャーを初期に戻す」で左手に戻ったときも届く
        base_endpoint_name: "overlay_vr_launcher_hand",
    },
    {
        // VR UIのランチャーを手首を見たときだけ出す
        Category: "Vr",
        Base_Name: "OverlayVrLauncherAutoHide",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "overlay_vr_launcher_auto_hide",
    },
    {
        // VR UIのボタンを指したときの吹き出し (操作名と状態)
        Category: "Vr",
        Base_Name: "OverlayVrTooltip",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "overlay_vr_tooltip",
    },
    {
        // VR UIのログウィンドウの不透明度 (0.2〜1.0)。VR設定ウィンドウでだけ変える
        Category: "Vr",
        Base_Name: "OverlayVrPanelOpacity",
        default_value: 1.0,
        ui_template_id: "slider",
        logics_template_id: "get_set",
        base_endpoint_name: "overlay_vr_panel_opacity",
    },
    {
        Category: "Vr",
        Base_Name: "VoiceTypingMode",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "clipboard",
    },
    {
        // Whether SteamVR can start this build (#1384): the Windows package's manifest is beside
        // the executable. It is in the start-up's answers, so the VR page knows from its first
        // draw whether it has the switch's row, and nothing moves when SteamVR answers (#912).
        Category: "Vr",
        Base_Name: "SteamVrAutoLaunchSupported",
        default_value: false,
        ui_template_id: "custom",
        logics_template_id: "get_only",
        base_endpoint_name: "steamvr_auto_launch_supported",
    },
    {
        // SteamVR starting ASTAROT with itself (#1384). SteamVR keeps the flag, and its own startup
        // settings change it too: each answer is what SteamVR holds now, or why nothing can be
        // shown ({ available, reason, enabled }). The VR page asks when it opens; the core tells
        // when SteamVR comes or goes. The switch says whether it is on by `enabled`.
        Category: "Vr",
        Base_Name: "SteamVrAutoLaunch",
        default_value: null,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        add_endpoint_run_array: ["from_backend"],
        base_endpoint_name: "steamvr_auto_launch",
    },

    // Others
    {
        Category: "Others",
        Base_Name: "EnableAutoClearMessageInputBox",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "auto_clear_message_box",
    },
    {
        // Whether the app asks for a new version at start (AppUpdateController).
        Category: "Others",
        Base_Name: "EnableCheckSoftwareUpdates",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "check_software_updates",
    },
    {
        // The update channel (#466): "stable" or "beta", chosen on the Updater page (#1537). The
        // backend keeps the one set there; until then it is the running build's, set again at every
        // start.
        Category: "Others",
        Base_Name: "ReleaseChannel",
        default_value: "stable",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "release_channel",
    },
    {
        Category: "Others",
        Base_Name: "EnableSendOnlyTranslatedMessages",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "send_only_translated_messages",
    },
    {
        Category: "Others",
        Base_Name: "EnableAutoExportMessageLogs",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "logger_feature",
    },
    {
        // What OSC discovery sees now; requested by the readout that shows it, not at start-up.
        Category: "Others",
        Base_Name: "VrchatOscPresence",
        default_value: null,
        ui_template_id: "custom",
        logics_template_id: "get_only",
        base_endpoint_name: "vrchat_osc_presence",
    },
    // The avatar link (#382, logics/avatarParameters/avatarParameters.ts): what goes to the user's
    // own avatar and what its toggles do. A set names what it changes.
    {
        Category: "Others",
        Base_Name: "AvatarParameters",
        default_value: DEFAULT_AVATAR_PARAMETERS,
        ui_template_id: "object",
        logics_template_id: "get_set",
        base_endpoint_name: "avatar_parameters",
    },
    {
        // Whether the app looks for VRChat on this PC (#1662). Off, for uses outside VRChat, the
        // presence is not asked and nothing says that VRChat was not found.
        Category: "Others",
        Base_Name: "EnableVrchatPresenceCheck",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "vrchat_presence_check",
    },
    {
        Category: "Others",
        Base_Name: "EnableVrcMicMuteSync",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "vrc_mic_mute_sync",
    },
    {
        Category: "Others",
        Base_Name: "EnableSendMessageToVrc",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "send_message_to_vrc",
    },
    {
        Category: "Others",
        Base_Name: "EnableNotificationVrcSfx",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "notification_vrc_sfx",
    },
    {
        Category: "Others",
        Base_Name: "EnableSendReceivedMessageToVrc",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "send_received_message_to_vrc",
    },
    {
        Category: "Others",
        Base_Name: "SendMessageFormatParts",
        default_value: ui_configs.send_message_format_parts,
        ui_template_id: "list",
        logics_template_id: "get_set",
        base_endpoint_name: "send_message_format_parts",
    },
    {
        Category: "Others",
        Base_Name: "ReceivedMessageFormatParts",
        default_value: ui_configs.received_message_format_parts,
        ui_template_id: "list",
        logics_template_id: "get_set",
        base_endpoint_name: "received_message_format_parts",
    },
    {
        Category: "Others",
        Base_Name: "ConvertMessageToRomaji",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "convert_message_to_romaji",
    },
    {
        Category: "Others",
        Base_Name: "ConvertMessageToHiragana",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "convert_message_to_hiragana",
    },
    {
        Category: "Others",
        Base_Name: "AutoDownloadModels",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "auto_download_models",
    },
    {
        // Usage events (the app started; an error by its code) go to ASTAROT's receiver unless this is off.
        Category: "Others",
        Base_Name: "Telemetry",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "telemetry",
    },
    {
        // The one-time notice about usage events: {pending, enabled}. Nothing is sent while it is pending.
        Category: "Others",
        Base_Name: "TelemetryNotice",
        // What the core answers with its defaults: a notice never answered (TELEMETRY_NOTICE 0) and
        // ENABLE_TELEMETRY on. The notice itself opens only on the core's answer (TelemetryNoticeController).
        default_value: { pending: true, enabled: true },
        ui_template_id: "object",
        logics_template_id: "get_set",
        base_endpoint_name: "telemetry_notice",
    },
    {
        // What a usage event from this PC holds, and what was sent: {endpoint, app_started, sent}.
        // Asked for only when the user opens it (the backend runs a child process to answer).
        Category: "Others",
        Base_Name: "TelemetryPreview",
        default_value: null,
        ui_template_id: "object",
        logics_template_id: "get_only",
        base_endpoint_name: "telemetry_preview",
    },
    // The release channel has no setting here: it follows the installed build (the core sets it
    // from the version at every start) and the app updater reads it from the install (#399).

    // AdvancedSettings
    {
        Category: "AdvancedSettings",
        Base_Name: "OscIpAddress",
        default_value: "127.0.0.1",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "osc_ip_address",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "OscPort",
        default_value: 9000,
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "osc_port",
    },
    {
        // OSCQuery (#559): finding VRChat and reading its mute state. Off, messages still go out.
        Category: "AdvancedSettings",
        Base_Name: "EnableOscQuery",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "osc_query",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "EnableWebsocket",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "websocket_server",
    },
    {
        // The names the user gave the voices, in the WebSocket and OBS captions (#1035). The
        // labels are always sent; the names only when this is on (off by default).
        Category: "AdvancedSettings",
        Base_Name: "EnableWebsocketSpeakerNames",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "websocket_speaker_names",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "WebsocketHost",
        default_value: "127.0.0.1",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "websocket_host",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "WebsocketPort",
        default_value: 2231,
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "websocket_port",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "WebsocketAuthToken",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_only",
        base_endpoint_name: "websocket_auth_token",
    },
    {
        // The certificate and key (paths) used when WebSocket and OBS listen beyond this PC.
        Category: "AdvancedSettings",
        Base_Name: "WebsocketTls",
        default_value: { cert_file: "", key_file: "" },
        ui_template_id: "object",
        logics_template_id: "get_set",
        base_endpoint_name: "websocket_tls",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "EnableObsBrowserSource",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "obs_browser_source",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "ObsBrowserSourcePort",
        default_value: 2232,
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "obs_browser_source_port",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "ObsBrowserSourceMaxMessages",
        default_value: 14,
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "obs_browser_source_max_messages",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "ObsBrowserSourceDisplayDuration",
        default_value: 60,
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "obs_browser_source_display_duration",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "ObsBrowserSourceFadeoutDuration",
        default_value: 12,
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "obs_browser_source_fadeout_duration",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "ObsBrowserSourceFontSize",
        default_value: 40,
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "obs_browser_source_font_size",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "ObsBrowserSourceFontColor",
        default_value: "#FFFFFF",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "obs_browser_source_font_color",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "ObsBrowserSourceFontOutlineThickness",
        default_value: 3,
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "obs_browser_source_font_outline_thickness",
    },
    {
        Category: "AdvancedSettings",
        Base_Name: "ObsBrowserSourceFontOutlineColor",
        default_value: "#000000",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "obs_browser_source_font_outline_color",
    },
    {
        // Read-only absolute path to config.json (#1096, #1118).
        Category: "AdvancedSettings",
        Base_Name: "PathConfig",
        default_value: "",
        ui_template_id: "input",
        logics_template_id: "get_only",
        base_endpoint_name: "path_config",
    },
    {
        // Effective conversation log directory and last fallback error_code (#1096, #1118).
        Category: "AdvancedSettings",
        Base_Name: "PathLogs",
        default_value: { path: "", error_code: null },
        ui_template_id: "object",
        logics_template_id: "get_set",
        base_endpoint_name: "path_logs",
    },
    {
        // The block an RVC conversion cuts the microphone into, in ms (#531); read at Start.
        // 0: Automatic, the worker's choice (the default).
        Category: "AdvancedSettings",
        Base_Name: "RvcBlockMs",
        default_value: 0,
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "rvc_block_ms",
    },
    {
        // Safe mode (#1971): a main switch whose predicted memory would pass the limit cannot be
        // turned on. On by default; the switches follow through /get/data/feature_readiness.
        Category: "AdvancedSettings",
        Base_Name: "SafeMode",
        default_value: true,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "safe_mode",
    },
    {
        // What safe mode's limit leaves of each memory for VRChat and the rest of the PC, in GiB
        // (#1925): 4 by default.
        Category: "AdvancedSettings",
        Base_Name: "ResourceBudgetDeductionGib",
        default_value: 4,
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "resource_budget_deduction_gib",
    },
    {
        // Whether the launch starts the bundled speech servers the switches would start, before
        // any switch is turned on (#1154). Off by default; it turns no switch on.
        Category: "AdvancedSettings",
        Base_Name: "StartSpeechServersAtLaunch",
        default_value: false,
        ui_template_id: "toggle",
        logics_template_id: "toggle_enable_disable",
        base_endpoint_name: "start_speech_servers_at_launch",
    },

    // { feature_id: bool }, every listed feature off by default (experimentalFeatures.ts).
    {
        Category: "ExperimentalFeatures",
        Base_Name: "ExperimentalFeatures",
        default_value: {},
        ui_template_id: "object",
        logics_template_id: "get_set",
        base_endpoint_name: "experimental_features",
    },

    // Talk AI (#388). Changing one of these ends a conversation in progress (the core stops it), so
    // the page offers them only while none runs.
    {
        Category: "TalkAi",
        Base_Name: "TalkAiProvider",
        default_value: "openai",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "talk_ai_provider",
    },
    {
        // The user's vLLM-Omni server: ws:// or wss:// on this PC or in the LAN.
        Category: "TalkAi",
        Base_Name: "TalkAiLocalUrl",
        default_value: "ws://127.0.0.1:8000/v1/realtime",
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "talk_ai_local_url",
    },
    // Whether that server is shown the screen: off until the user says its model takes images.
    { Category: "TalkAi", Base_Name: "TalkAiLocalVision", default_value: false, ui_template_id: "toggle", logics_template_id: "toggle_enable_disable", base_endpoint_name: "talk_ai_local_vision" },
    {
        Category: "TalkAi",
        Base_Name: "TalkAiScreenIntervalMs",
        default_value: 1000,
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "talk_ai_screen_interval_ms",
    },
    {
        Category: "TalkAi",
        Base_Name: "TalkAiScreenLongEdge",
        default_value: 1024,
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "talk_ai_screen_long_edge",
    },
    {
        Category: "TalkAi",
        Base_Name: "TalkAiScreenDetail",
        default_value: "auto",
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "talk_ai_screen_detail",
    },
    // Gemini Live's model, by Google's name for it (#1504); empty until the user names one.
    { Category: "TalkAi", Base_Name: "TalkAiGeminiModel", ...TALK_AI_TEXT, logics_template_id: "get_set", base_endpoint_name: "talk_ai_gemini_model" },
    // The answer's voice by the service's name for it; empty for the service's own (#1504).
    { Category: "TalkAi", Base_Name: "TalkAiVoice", ...TALK_AI_TEXT, logics_template_id: "get_set", base_endpoint_name: "talk_ai_voice" },
    // Short instructions for the AI; empty for none (#1504).
    { Category: "TalkAi", Base_Name: "TalkAiInstructions", ...TALK_AI_TEXT, logics_template_id: "get_set", base_endpoint_name: "talk_ai_instructions" },
    // The proxy conversation (#1563, #1564, the experimental feature talk_ai_proxy). Changing one of
    // these ends an open proxy session (the core stops it), so the page offers them only while none runs.
    // The call names: up to five.
    { Category: "TalkAi", Base_Name: "TalkAiProxyNames", default_value: [], ui_template_id: "object", logics_template_id: "get_set", base_endpoint_name: "talk_ai_proxy_names" },
    // The user's note about their situation; empty for none.
    { Category: "TalkAi", Base_Name: "TalkAiProxyInstructions", ...TALK_AI_TEXT, logics_template_id: "get_set", base_endpoint_name: "talk_ai_proxy_instructions" },
    // Where the answers are decided: "openai" or "local".
    { Category: "TalkAi", Base_Name: "TalkAiProxyBackend", default_value: "openai", ui_template_id: "select", logics_template_id: "get_set", base_endpoint_name: "talk_ai_proxy_backend" },
    // The engine's model; empty until the user names one.
    { Category: "TalkAi", Base_Name: "TalkAiProxyModel", ...TALK_AI_TEXT, logics_template_id: "get_set", base_endpoint_name: "talk_ai_proxy_model" },
    // An OpenAI-compatible server on the PC or in the LAN (Ollama's by default).
    { Category: "TalkAi", Base_Name: "TalkAiProxyLocalUrl", default_value: "http://127.0.0.1:11434/v1", ui_template_id: "input", logics_template_id: "get_set", base_endpoint_name: "talk_ai_proxy_local_url" },
    // The return after a step-in, the budget, the unattended limit, the quiet greeting and the chatbox.
    {
        Category: "TalkAi",
        Base_Name: "TalkAiProxyOptions",
        default_value: { resume_seconds: 20, per_minute: 6, per_ten_minutes: 30, auto_stop_minutes: 60, quiet_greeting: false, chatbox: false },
        ui_template_id: "object",
        logics_template_id: "get_set",
        base_endpoint_name: "talk_ai_proxy_options",
    },
    // The version of the first-run notice the user acknowledged; 0 for none yet.
    { Category: "TalkAi", Base_Name: "TalkAiProxyNoticeAck", default_value: 0, ui_template_id: "input", logics_template_id: "get_set", base_endpoint_name: "talk_ai_proxy_notice_ack" },
    // The AI's avatar on the screen (#977, AvatarOverlayController). None of these ends a conversation.
    { Category: "TalkAi", Base_Name: "TalkAiAvatarOverlay", default_value: false, ui_template_id: "toggle", logics_template_id: "toggle_enable_disable", base_endpoint_name: "talk_ai_avatar_overlay" },
    // The user's VRM file; empty for none yet.
    { Category: "TalkAi", Base_Name: "TalkAiAvatarModel", ...TALK_AI_TEXT, logics_template_id: "get_set", base_endpoint_name: "talk_ai_avatar_model" },
    // "bottom_right" or "bottom_left" of the monitor the main window is on.
    { Category: "TalkAi", Base_Name: "TalkAiAvatarCorner", default_value: "bottom_right", ui_template_id: "select", logics_template_id: "get_set", base_endpoint_name: "talk_ai_avatar_corner" },
    // The avatar's height, in percent of the screen's work area (20 to 80).
    { Category: "TalkAi", Base_Name: "TalkAiAvatarSize", default_value: 40, ui_template_id: "select", logics_template_id: "get_set", base_endpoint_name: "talk_ai_avatar_size" },

    // The saved phrases (#445, logics/savedPhrases/savedPhrases.ts): eight slots, each sent from its
    // hotkey or the tray companion's control panel. A set names the slots it changes.
    {
        Category: "SavedPhrases",
        Base_Name: "SavedPhrases",
        default_value: EMPTY_SAVED_PHRASES,
        ui_template_id: "object",
        logics_template_id: "get_set",
        base_endpoint_name: "saved_phrases",
    },

    // The usage presets the user picked (usagePresets.ts, #554). null until the engine answers:
    // nothing is hidden while it is not known.
    {
        Category: "UsagePresets",
        Base_Name: "UsagePresets",
        default_value: null,
        ui_template_id: "list",
        logics_template_id: "get_set",
        base_endpoint_name: "usage_presets",
    },
    // Where the app is used (usagePresets.ts, #1569): "vr", "desktop" or "both". null until the
    // engine answers: nothing is hidden while it is not known.
    {
        Category: "UsageEnvironment",
        Base_Name: "UsageEnvironment",
        default_value: null,
        ui_template_id: "select",
        logics_template_id: "get_set",
        base_endpoint_name: "usage_environment",
    },
    // The VR panel's route switches (#1077, logics/routes/routeSwitches.ts): whether the voice's and
    // typed chat's chatbox, and the other party's subtitles, take their input, and with the
    // translation or not. A set names the routes it changes.
    {
        Category: "Routes",
        Base_Name: "RouteSwitches",
        default_value: DEFAULT_CORE_ROUTES,
        ui_template_id: "object",
        logics_template_id: "get_set",
        base_endpoint_name: "route_switches",
    },
    // The volumes the core plays text to speech and the converted voice at (#1837): 50, 100 (the
    // default) or 200 percent. The VR panel's route window changes them (#1077); no settings page
    // shows them.
    {
        Category: "Routes",
        Base_Name: "TtsOutputVolume",
        default_value: 100,
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "tts_output_volume",
    },
    {
        Category: "Routes",
        Base_Name: "RvcOutputVolume",
        default_value: 100,
        ui_template_id: "input",
        logics_template_id: "get_set",
        base_endpoint_name: "rvc_output_volume",
    },

] satisfies readonly AnySettingDefinition[];


// A setting's update takes the value the core sent, as the routes always handed it on
// (docs/spec/ipc-protocol.md): the entry's transform checks a list, and nothing checks the rest.
// This overload is the one place that says so.
function asSettingUpdate<T>(update: (payload: AtomPayload<T>, options?: UpdateOptions) => void): SettingUpdate;
function asSettingUpdate(update: unknown): unknown {
    return update;
}

const settingAtoms = new Map<SettingName, Atom<unknown>>();
// SETTINGS_ARRAY lists every SettingName once, so each name has its update.
const settingUpdates: Record<string, SettingUpdate> = {};
for (const setting_data of SETTINGS_ARRAY) {
    const { atomInstance, update } = createAtomWithHook(setting_data.default_value, setting_data.Base_Name, { pending_control: settingPendingControl(setting_data) });
    settingAtoms.set(setting_data.Base_Name, atomInstance);
    settingUpdates[setting_data.Base_Name] = asSettingUpdate(update);
}

// A setting's update outside React, by its name.
const updateOf = (baseName: SettingName): SettingUpdate => settingUpdates[baseName];

// The answers of the core each category's settings take (#1326), registered for the category as
// its hook is named without "use" (useTranslation's are translation's, domainReceivers.ts): the
// routes of each setting's template (settingAnswers.ts), and the answers that set two settings or
// come from a button. A route whose function the setting's template does not have stops here, as
// the settings are made.
const answersOf = new Map<SettingName, Readonly<Record<string, SettingAnswer>>>();
const answerOf = (baseName: SettingName, name: string): SettingAnswer => {
    const answer = answersOf.get(baseName)?.[name];
    if (!answer) throw new TypeError(`${baseName} has no ${name}`);
    return answer;
};
const categoryAnswers = new Map<SettingCategory, Record<string, SettingAnswer>>();
for (const setting of SETTINGS_ARRAY) {
    answersOf.set(setting.Base_Name, settingAnswers(setting, updateOf(setting.Base_Name)));
    const handlers = categoryAnswers.get(setting.Category) ?? {};
    for (const [endpoint, name] of settingRoutes(setting)) handlers[endpoint] ??= answerOf(setting.Base_Name, name);
    categoryAnswers.set(setting.Category, handlers);
}
const isRecord = (value: unknown): value is Readonly<Record<string, unknown>> => typeof value === "object" && value !== null;
const fieldOf = (value: unknown, name: string): unknown => isRecord(value) ? value[name] : undefined;
// The URL of an OpenAI-compatible server or a custom Whisper server is saved with its auth key
// (#413): the answer carries both, and each goes to its setting, the URL first.
const saveWithUrl = { setSuccessOpenAICompatibleAuthKey: (value: unknown) => {
    updateOf("OpenAICompatibleURL")(fieldOf(value, "url"));
    updateOf("OpenAICompatibleAuthKey")(fieldOf(value, "auth_key"));
}, setSuccessCustomWhisperAuthKey: (value: unknown) => {
    updateOf("CustomWhisperURL")(fieldOf(value, "url"));
    updateOf("CustomWhisperAuthKey")(fieldOf(value, "auth_key"));
} };
const otherAnswers: Partial<Record<SettingCategory, Readonly<Record<string, SettingAnswer>>>> = {
    Translation: { "/set/data/openai_compatible_auth_key_and_url": saveWithUrl.setSuccessOpenAICompatibleAuthKey },
    Transcription: { "/set/data/custom_whisper_auth_key_and_url": saveWithUrl.setSuccessCustomWhisperAuthKey },
    // Saved after sharing a window, not from a settings control: no "saved" notice.
    Ocr: { "/set/data/ocr_portal_restore_token": answerOf("OcrPortalRestoreToken", "updateFromBackendOcrPortalRestoreToken") },
    // A new WebSocket and OBS token; the settings page says so where the button is.
    AdvancedSettings: { "/run/regenerate_websocket_auth_token": answerOf("WebsocketAuthToken", "updateFromBackendWebsocketAuthToken") },
    // A slot's audio chosen or removed (#1746): the answer is every slot, as a read's is. The page
    // says a refusal under the slot's row.
    SavedPhrases: {
        "/run/import_saved_phrases_audio": answerOf("SavedPhrases", "updateFromBackendSavedPhrases"),
        "/run/remove_saved_phrases_audio": answerOf("SavedPhrases", "updateFromBackendSavedPhrases"),
    },
};
for (const [category, handlers] of categoryAnswers) {
    registerReceivers(getDefaultStore(), `${category.charAt(0).toLowerCase()}${category.slice(1)}`, { ...otherAnswers[category], ...handlers });
}

// A setting's atom, for logic that reads it outside React (the route switches, #1077). Only the
// setting's hooks and its answers write it.
export const settingAtomOf = <N extends SettingName>(baseName: N): Atom<AtomState<SettingValues[N]>> => {
    const found = settingAtoms.get(baseName);
    if (!found) throw new TypeError(`No setting is named ${baseName}`);
    return asSettingAtom<SettingValues[N]>(found);
};
// The registry keeps every atom as Atom<unknown>; the atom of a name holds that setting's value
// (the overload states it, as useSettingValue's does).
function asSettingAtom<T>(found: Atom<unknown>): Atom<AtomState<T>>;
function asSettingAtom(found: Atom<unknown>): Atom<unknown> {
    return found;
}

// Read-only views subscribe to the setting they display, rather than every
// setting and setter in a category (which also includes window geometry).
// The overload states the value's type: the atom starts at the entry's default_value,
// which `satisfies` checks against SettingValues, and only the setting's hooks write it.
export function useSettingValue<N extends SettingName>(baseName: N): AtomState<SettingValues[N]>;
export function useSettingValue(baseName: SettingName): unknown {
    const atom = settingAtoms.get(baseName);
    if (!atom) throw new TypeError(`No setting is named ${baseName}`);
    return useAtomValue(atom);
}

// The fields are named at run time, from the entries; TypeScript types a computed key as
// string and cannot follow them. The overload states which fields there are (CategoryApi, worked
// out from the same entries), as field() in store.ts does for the fields of one atom.
function buildCategoryApiFromSettings<C extends SettingCategory>(settings: SettingFields,
    settingsArray: readonly SettingLogicsEntry[], Category: C, extraFunctions: ConfigFunctions): CategoryApi<C>;
function buildCategoryApiFromSettings(settings: SettingFields, settingsArray: readonly SettingLogicsEntry[],
    Category: SettingCategory, extraFunctions: ConfigFunctions): SettingFields {
    const api: SettingFields = {};
    const filtered = settingsArray.filter((s) => s.Category === Category);
    const COMMON_PROPS = [ "current", "update", "get", "set", "toggle", "setSuccess", "delete", "deleteSuccess", "updateFromBackend" ];

    for (const s of filtered) {
        const base = s.Base_Name;

        COMMON_PROPS.forEach(prop => {
            const key = `${prop}${base}`;
            const settingValue = settings[key];

            if (settingValue !== undefined) {
                api[key] = settingValue;
            }
        });

        // A downloadable weight's answers (settingAnswers.ts), which every such setting has.
        // updateFromBackend is a common one.
        if (s.logics_template_id === "weight_download_status") {
            for (const prop of ["updateDownloaded", "downloaded"]) {
                api[`${prop}${base}`] = settings[`${prop}${base}`];
            }
        }
    }
    return { ...api, ...extraFunctions };
}

export const createCategoryHook = <C extends SettingCategory>(Category: C): () => CategoryApi<C> => {
    return () => {
        const { settings } = useSettingsLogics(SETTINGS_ARRAY, Category);
        const extraFunctions = useConfigFunctions(Category);
        const autoApi = buildCategoryApiFromSettings(settings, SETTINGS_ARRAY, Category, extraFunctions);
        return { ...autoApi };
    };
};
