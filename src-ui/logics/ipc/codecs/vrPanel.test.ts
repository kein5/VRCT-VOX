import assert from "node:assert/strict";
import { test } from "vitest";
import vr_layout from "../../../../tests/contracts/vr_layout.json";
import * as uiConfigs from "../../ui_configs.ts";
import { loadBridgeStore } from "../../test/bridgeHarness.ts";
import { hooks } from "../../test/hookHarness.ts";
import { coreAnswerOf } from "../../test/coreAnswers.ts";
import { MIRRORED_CHECKED, logUpdate, mirroredState, vrPanelPointer, vrPanelRequest } from "./index.ts";

// The main window's first value of each atom whose data the VR panel checks: the panel takes it
// before any answer of the core has come (#1334).
test("the VR panel takes the main window's first value of every atom it checks", async () => {
    const { runtime, stores } = await loadBridgeStore(hooks(), { "@ui_configs": uiConfigs });
    // Made elsewhere: the layout is a setting whose first value is vr_layout.json, and the names of
    // the user's models come from the translation catalog, none at first.
    const elsewhere: Readonly<Record<string, unknown>> = { VrPanelLayout: vr_layout, VrCustomTranslationModelNames: {} };
    for (const name of MIRRORED_CHECKED) {
        const value = Object.hasOwn(elsewhere, name) ? { state: "ok", data: elsewhere[name] } : runtime.store.get(Reflect.get(stores, `Atom_${name}`));
        assert.deepEqual(mirroredState(name, value), { ok: true, value }, name);
    }
});

test("the VR panel takes what the core's answers make of the atoms it checks", () => {
    for (const [name, endpoint] of [["VrPanelLayout", "/get/data/vr_panel_layout"], ["IoFlow", "/get/data/io_flow"],
        ["SelectedPresetTabNumber", "/get/data/selected_tab_no"], ["SelectedYourLanguages", "/get/data/selected_your_languages"],
        ["SelectedTargetLanguages", "/get/data/selected_target_languages"], ["SelectedTranslationEngines", "/get/data/selected_translation_engines"],
        ["SelectableLanguageList", "/get/data/selectable_language_list"]]) {
        assert.equal(mirroredState(name, { state: "ok", data: coreAnswerOf(endpoint) }).ok, true, name);
    }
});

// What the panel's windows could not draw: each is refused where it differs, and the refusal
// never says the value.
test("the VR panel refuses a mirrored value its windows could not draw, and says where only", () => {
    const refused = (name: string, value: unknown) => {
        const decoded = mirroredState(name, value);
        assert.doesNotMatch(JSON.stringify(decoded), /secret/);
        return decoded.ok ? null : decoded.error;
    };
    assert.deepEqual([
        refused("IsBackendReady", null),
        refused("IsBackendReady", { state: "done", data: "secret" }),
        refused("VrPanelLayout", { state: "ok", data: { atlas: [1, 1], tooltip_epoch: 1 } }),
        refused("VrPanelLayout", { state: "ok", data: { ...vr_layout, regions: { ...vr_layout.regions, panel: [0, 0, "secret"] } } }),
        refused("MessageLogs", { state: "ok", data: [{ id: "a", text: "secret" }] }),
        refused("MessageLogs", { state: "ok", data: [{ id: "a", messages: { original: { message: "secret" }, translations: [] } }] }),
        refused("VrVoiceControls", { state: "ok", data: { tts: null, stop: { offered: false, phase: "idle" } } }),
        refused("VrVoiceControls", { state: "ok", data: { tts: { on: "secret", pending: false }, stop: { offered: false, phase: "idle" } } }),
        refused("VrVoiceControls", { state: "ok", data: { tts: { on: true, pending: false }, stop: { offered: false } } }),
        refused("LanguageMutation", { state: "ok", data: { inFlight: "secret", lastVrResult: null } }),
        refused("LanguageMutation", { state: "ok", data: { inFlight: { kind: "saving" }, lastVrResult: null } }),
        refused("LanguageMutation", { state: "ok", data: { inFlight: null, lastVrResult: { requestId: "vr-1" } } }),
        refused("TranslationEngines", { state: "ok", data: [null] }),
        refused("TranslationEngines", { state: "ok", data: [{ id: "DeepL", is_available: true }] }),
        refused("SelectedYourLanguages", { state: "ok", data: { 1: { 1: { language: "secret", country: "", enable: true } } } }),
        refused("VrCustomTranslationModelNames", { state: "ok", data: { "user:a": 1 } }),
    ], [
        "IsBackendReady is not an object",
        "IsBackendReady.state is not the state of a value",
        "VrPanelLayout.data.regions is not an object",
        "VrPanelLayout.data.regions.panel is not 4 numbers",
        "MessageLogs.data[0].messages is not an object",
        "MessageLogs.data[0].messages.original.transliteration is not a list",
        "VrVoiceControls.data.tts is not an object",
        "VrVoiceControls.data.tts.on is not true or false",
        "VrVoiceControls.data.stop.phase is not a string",
        "LanguageMutation.data.inFlight is not an object",
        "LanguageMutation.data.inFlight.requestId is not a string",
        "LanguageMutation.data.lastVrResult.kind is not a string",
        "TranslationEngines.data[0] is not an object",
        "TranslationEngines.data[0].label is not a string",
        "SelectedYourLanguages.data.2 is not an object",
        "VrCustomTranslationModelNames.data.user:a is not a string",
    ]);
    // An atom whose data no window takes apart is taken as any atom state, in each of its states.
    for (const state of ["ok", "pending", "error"]) {
        assert.deepEqual(mirroredState("IsBackendReady", { state, data: true }), { ok: true, value: { state, data: true } });
    }
});

test("a change of the log is a change only when its numbers are counts", () => {
    const change = { seq: 2, base: 1, drop: 0, keep: 1, state: "ok", rows: [] };
    assert.deepEqual(logUpdate.decode(change), { ok: true, value: change });
    assert.equal(logUpdate.decode({ ...change, base: null }).ok, true);
    assert.deepEqual([{ ...change, seq: "2" }, { ...change, base: undefined }, { ...change, drop: -1 }, { ...change, keep: 0.5 }, null]
        .map(value => { const decoded = logUpdate.decode(value); return decoded.ok ? null : decoded.error; }),
    ["log.seq is not a count", "log.base is not a count", "log.drop is not a count", "log.keep is not a count", "log is not an object"]);
});

test("the laser's position is two numbers or null", () => {
    assert.deepEqual(vrPanelPointer.decode({ x: 1.5, y: 2 }), { ok: true, value: { x: 1.5, y: 2 } });
    assert.deepEqual(vrPanelPointer.decode(null), { ok: true, value: null });
    assert.deepEqual([{ x: 1 }, { x: "1", y: 2 }, "x", undefined].map(value => vrPanelPointer.decode(value).ok), [false, false, false, false]);
    assert.deepEqual(vrPanelPointer.decode({ x: 1 }), { ok: false, error: "pointer.y is not a number" });
});

// The main window sends a request on for the panel only in its shape; a language write's request
// is the panel's own, which the main window answers to the panel.
test("a request the VR panel asks the main window to send has its shape, and a language write is the panel's", () => {
    const languageRequest = { requestId: "vr-1", source: "vr", endpoint: "/set/data/selected_tab_no", expectedSnapshot: {} };
    for (const request of [{ path: "/set/data/selected_tab_no", value: "2", languageRequest }, { path: "/run/vr_panel_recall_log" }]) {
        assert.deepEqual(vrPanelRequest.decode(request), { ok: true, value: request });
    }
    const error = (value: unknown) => { const decoded = vrPanelRequest.decode(value); return decoded.ok ? null : decoded.error; };
    assert.deepEqual([
        error(null),
        error({ path: "/set/data/selected_tab_no", languageRequest: "vr" }),
        error({ path: "/set/data/selected_tab_no", languageRequest: { ...languageRequest, source: "pc" } }),
        error({ path: "/set/data/selected_tab_no", languageRequest: { ...languageRequest, requestId: 1 } }),
    ], [
        "request is not an object",
        "request.languageRequest is not an object",
        "request.languageRequest.source is not the VR panel",
        "request.languageRequest.requestId is not a string",
    ]);
});
