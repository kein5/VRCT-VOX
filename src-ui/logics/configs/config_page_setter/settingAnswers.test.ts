import assert from "node:assert/strict";
import { test } from "vitest";
import { settingAnswers, settingRoutes } from "./settingAnswers.ts";
import type { RoutedSetting } from "./settingAnswers.ts";
import type { SettingLogicsEntry } from "./useSettingsLogics.ts";
import * as answers from "./settingAnswers.ts";
import * as recovery from "../../common/pendingRequestRecovery.ts";
import { loadBridgeStore } from "../../test/bridgeHarness.ts";
import { loadModule } from "../../test/hookHarness.ts";

// The endpoints each template takes answers on, and the function of the setting that takes each
// (#1326): the settings register them for their category (ui_config_setter.ts).
const setting = (logics_template_id: string, more: Partial<RoutedSetting> = {}): RoutedSetting =>
    ({ Base_Name: "Thing", base_endpoint_name: "thing", logics_template_id, ui_template_id: "select", ...more });

test("each template takes its answers on its own endpoints", () => {
    const routes = (s: RoutedSetting) => settingRoutes(s).map(([endpoint, name]) => `${endpoint} ${name}`);
    assert.deepEqual(routes(setting("get_list")), ["/get/data/thing updateFromBackendThing"]);
    assert.deepEqual(routes(setting("get_only", { add_endpoint_run_array: ["from_backend"] })),
        ["/run/thing updateFromBackendThing", "/get/data/thing updateFromBackendThing"]);
    assert.deepEqual(routes(setting("get_only", { add_endpoint_run_array: ["to_backend"] })), ["/get/data/thing updateFromBackendThing"]);
    assert.deepEqual(routes(setting("get_set")), ["/get/data/thing updateFromBackendThing", "/set/data/thing setSuccessThing"]);
    assert.deepEqual(routes(setting("get_set_delete")),
        ["/get/data/thing updateFromBackendThing", "/delete/data/thing deleteSuccessThing", "/set/data/thing setSuccessThing"]);
    // A switch saves with /set/enable/ and /set/disable/, whether its template or only its drawing is one.
    const toggled = ["/get/data/thing updateFromBackendThing", "/set/data/thing setSuccessThing",
        "/set/enable/thing setSuccessThing", "/set/disable/thing setSuccessThing"];
    assert.deepEqual(routes(setting("toggle_enable_disable")), toggled);
    assert.deepEqual(routes(setting("get_set", { ui_template_id: "toggle" })), toggled);
    // A weight list takes only what the core sends: which weights are on the PC (#1052).
    assert.deepEqual(routes(setting("weight_download_status")),
        ["/get/data/selectable_thing_type_dict updateDownloadedThing", "/run/downloaded_thing downloadedThing"]);
});

test("each template has the functions its routes name, under those names", () => {
    const entry = (logics_template_id: SettingLogicsEntry["logics_template_id"]): SettingLogicsEntry =>
        ({ Category: "Device", Base_Name: "Thing", base_endpoint_name: "thing", logics_template_id });
    const names = (template: SettingLogicsEntry["logics_template_id"]) => Object.entries(settingAnswers(entry(template), () => {}))
        .map(([key, answer]) => { assert.equal(answer.name, key); return key; });
    assert.deepEqual(names("get_list"), ["updateFromBackendThing"]);
    assert.deepEqual(names("get_only"), ["updateFromBackendThing"]);
    for (const template of ["get_set", "toggle_enable_disable"] as const) assert.deepEqual(names(template), ["updateFromBackendThing", "setSuccessThing"]);
    assert.deepEqual(names("get_set_delete"), ["updateFromBackendThing", "setSuccessThing", "deleteSuccessThing"]);
    assert.deepEqual(names("weight_download_status"), ["updateFromBackendThing", "updateDownloadedThing", "downloadedThing"]);
});

// The settings are made from their templates: a route whose function the template does not give
// stops the settings there, naming the setting and the function, rather than leaving an answer
// that nothing takes.
test("the settings are not made when a route names a function the setting's template does not give", async () => {
    // The settings list on a store of its own, with the templates' answers given.
    const load = async (templates: typeof answers) => {
        const subject = await loadBridgeStore();
        const settingsLogics = await loadModule<typeof import("./useSettingsLogics.ts")>(new URL("./useSettingsLogics.ts", import.meta.url), subject.runtime, {
            "@store": subject.stores, "@logics_common": {},
        });
        const format = { message: { prefix: "", suffix: "" }, separator: "\n" };
        return loadModule<typeof import("./ui_config_setter.ts")>(new URL("./ui_config_setter.ts", import.meta.url), subject.runtime, {
            jotai: subject.jotai, "@store": subject.stores, "../../common/pendingRequestRecovery.ts": recovery,
            "../../../../tests/contracts/vr_layout.json": {},
            "@ui_configs": { ui_configs: { send_message_format_parts: format, received_message_format_parts: format }, ctranslate2_weight_type_status: [] },
            "./useSettingsLogics": settingsLogics,
            "./settingAnswers.ts": templates,
        });
    };
    assert.ok((await load(answers)).SETTINGS_ARRAY.length, "made from the templates as they are");
    // The template's functions, less the one the UI language's save would answer to.
    const forgetful = { ...answers, settingAnswers: (...args: Parameters<typeof settingAnswers>) => {
        const given = { ...settingAnswers(...args) };
        if (args[0].Base_Name === "UiLanguage") delete given.setSuccessUiLanguage;
        return given;
    } };
    await assert.rejects(load(forgetful), { name: "TypeError", message: "UiLanguage has no setSuccessUiLanguage" });
});
