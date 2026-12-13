import assert from "node:assert/strict";
import { test } from "vitest";
import { readFileSync } from "node:fs";
import { readLocale, localeAt, textAt } from "../../../../../../logics/test/locales.ts";
import { hooks, loadModule, nodesIn, kitStandIns } from "../../../../../../logics/test/hookHarness.ts";
import * as routeState from "../../../../../../logics/voice/routeState.ts";

// ADR-014, 2.8: the Linux virtual microphone took its ASTAROT name. The core made the user's
// managed route again under it, so VRChat has to be pointed at the new microphone once. The
// route controls say so until the notice is closed, and every sentence names the new microphone.
const source = readFileSync(new URL("./VoiceRouteSettings.tsx", import.meta.url), "utf8");
// The UI's routes and their receivers (logics/ipc/route_manifest.json, #1326).
const routes: unknown = JSON.parse(readFileSync(new URL("../../../../../../../tests/contracts/route_manifest.json", import.meta.url), "utf8")).routes;

test("the route controls show the new name of the microphone until the notice is closed", () => {
    assert.match(source, /const renamed = !!route\.managed && route\.notice === "managed_route_renamed";/);
    assert.match(source, /\{renamed && <div role="status">\s*<p>\{t\("voice_ui\.managed_route_renamed"\)\}<\/p>/);
    assert.match(source, /onClick=\{\(\) => send\("\/set\/disable\/managed_route_rename_notice"\)\}>\{t\("common\.close_button_label"\)\}/);
    // The core answers with the route, which no longer has the notice.
    assert.equal(routes && typeof routes === "object" ? Reflect.get(routes, "/set/disable/managed_route_rename_notice") : undefined, "useVoice.updateRoute");
});

test("the strings name the new microphone, and the old one only where it is gone, in both languages", () => {
    for (const language of ["en", "ja"]) {
        const text = readLocale(language);
        for (const key of ["voice.managed_lead", "voice.input_selection_hint"]) {
            assert.match(textAt(text, key), /ASTAROT Managed Virtual Microphone/, `${language} ${key}`);
            assert.doesNotMatch(textAt(text, key), /VRCT/, `${language} ${key}`);
        }
        const renamed = textAt(text, "voice_ui.managed_route_renamed");
        assert.match(renamed, /ASTAROT Managed Virtual Microphone/, language);
        assert.match(renamed, /VRCT Managed Virtual Microphone/, language);
        assert.equal(typeof localeAt(text, "common.close_button_label"), "string", language);
        const legacy = textAt(text, "voice_setup_errors.managed_setup_manual_config_legacy");
        assert.match(legacy, /90-vrct-managed\.conf/, language);
        assert.match(legacy, /90-astarot-managed\.conf/, language);
    }
});

// Close, mute and unmute are the kit's plain Buttons, inside a form whose own rules leave them
// alone (formSelectors.ts). Unmute waits until the route is ready and muted.
test("the route's close, mute and unmute are the kit's plain buttons and send the route's commands", async () => {
    const draw = async (route: Record<string, unknown>) => {
        const runtime = hooks(), sent: string[] = [];
        const { VoiceRouteControls } = await loadModule<typeof import("./VoiceRouteSettings.tsx")>(new URL("./VoiceRouteSettings.tsx", import.meta.url), runtime, {
            "@useI18n": { useI18n: () => ({ t: (key: string, values?: object) => values ? `${key}:${JSON.stringify(values)}` : key, i18n: { language: "en" } }) },
            "../../../../../../logics/voice/useVoice": { useVoice: () => ({ route, error: null, send: (endpoint: string) => sent.push(endpoint) }) },
            "../../../../../../logics/voice/routeState": { ...routeState, usesOutputDevice: () => false },
            "../../../../../../logics/voice/useSettingsDraft": { useSettingsDraft: () => null },
            "../_components/section_label_component/SectionLabelComponent": { SectionLabelComponent: "heading" },
            "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
            "../_components/lead/Lead": { Lead: "lead" },
            "../_components/form_row/FormRow": { FormRow: "row" },
            "../_components/page_pointer/PagePointer": { PageLinkButton: "link" },
            "../../../../../../logics/errors/errorText.ts": { voiceErrorText: () => "" },
        });
        const tree = runtime.render(VoiceRouteControls);
        const buttons = nodesIn(tree).filter(node => node.type === kitStandIns.Button);
        const row = nodesIn(tree).find(node => node.type === "row");
        const notice = nodesIn(tree).find(node => node.type === "p" && node.props.children === "voice_ui.managed_route_renamed");
        return { buttons, sent, row, notice };
    };
    const muted = await draw({ managed: true, notice: "managed_route_renamed", phase: "muted", ready: true, pending: false, requested_muted: true });
    assert.deepEqual(muted.buttons.map(button => [button.props.tone, button.props.children, button.props.disabled]),
        [[undefined, "common.close_button_label", undefined], [undefined, "voice.mute", undefined], [undefined, "voice.resume", false]]);
    // The notice says why it is there, and the mute row says what it silences on this route.
    assert.ok(muted.notice);
    assert.deepEqual([muted.row?.props.label, muted.row?.props.description],
        ["voice_ui.mute_row", 'voice_ui.mute_row_description:{"scope":"voice.mute_scope_managed"}']);
    for (const button of muted.buttons) button.props.onClick();
    assert.deepEqual(muted.sent, ["/set/disable/managed_route_rename_notice", "/run/mute_voice", "/run/resume_voice"]);
    const unmuted = await draw({ phase: "open", ready: true, pending: false, requested_muted: false });
    assert.equal(unmuted.notice, undefined);
    assert.equal(unmuted.row?.props.description, 'voice_ui.mute_row_description:{"scope":"voice.mute_scope_external"}');
    assert.equal((await draw({ covers_direct: true })).row?.props.description, 'voice_ui.mute_row_description:{"scope":"voice.mute_scope_device"}');
    assert.deepEqual(unmuted.buttons.map(button => [button.props.children, button.props.disabled]), [["voice.mute", undefined], ["voice.resume", true]]);
    for (const route of [{ phase: "unavailable", ready: false, requested_muted: true }, { phase: "confirming", ready: true, pending: true, requested_muted: true }]) {
        assert.equal((await draw(route)).buttons[1].props.disabled, true);
    }
});

// The readout under the mute row reads the route's phase (#1670): a failure, the wait for a
// confirmation and, once the route has settled, what the gate itself reports.
test("the route's readout reads the phase, and the gate's own state once the route has settled", async () => {
    const readout = async (route: Record<string, unknown>) => {
        const runtime = hooks();
        const { VoiceRouteControls } = await loadModule<typeof import("./VoiceRouteSettings.tsx")>(new URL("./VoiceRouteSettings.tsx", import.meta.url), runtime, {
            "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n: { language: "en", exists: () => false } }) },
            "../../../../../../logics/voice/useVoice": { useVoice: () => ({ route, error: null, send: () => undefined }) },
            "../../../../../../logics/voice/routeState": { ...routeState, usesOutputDevice: () => false },
            "../../../../../../logics/voice/useSettingsDraft": { useSettingsDraft: () => null },
            "../_components/section_label_component/SectionLabelComponent": { SectionLabelComponent: "heading" },
            "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
            "../_components/lead/Lead": { Lead: "lead" },
            "../_components/form_row/FormRow": { FormRow: "row" },
            "../_components/page_pointer/PagePointer": { PageLinkButton: "link" },
            "../../../../../../logics/errors/errorText.ts": { voiceErrorText: () => "" },
        });
        const nodes = nodesIn(runtime.render(VoiceRouteControls));
        const box = nodes.find(node => node.type === "readout");
        const line = nodesIn(box).find(node => node.type === "p");
        return [box?.props.tone, line?.props.children];
    };
    assert.deepEqual(await readout({ phase: "muted", observed_muted: true }), ["warning", "voice.gate_muted"]);
    assert.deepEqual(await readout({ phase: "open", observed_muted: false, covers_direct: true }), ["active", "voice.gate_open_device"]);
    assert.deepEqual(await readout({ phase: "confirming", observed_muted: true }), ["neutral", "voice.gate_pending"]);
    assert.deepEqual(await readout({ phase: "confirming", preparing: true }), ["neutral", "voice.preparing_microphone"]);
    for (const phase of ["faulted", "unavailable"]) assert.deepEqual(await readout({ phase, observed_muted: true }), ["failed", "voice.gate_error"], phase);
    for (const route of [{ phase: "closed", observed_muted: true }, { phase: "muted" }, {}]) {
        assert.deepEqual(await readout(route), ["neutral", "voice.gate_unknown"], JSON.stringify(route));
    }
});

// The route is the kit's Select (D-14, decided on 2026-11-25), named by its label as before: the
// managed route is offered only while the voice does not go to an output device, and the choice
// waits while the route is changing.
test("the route is chosen with the kit's Select, which offers the managed route only without an output device", async () => {
    const draw = async (outputDevice: boolean, directState: Record<string, unknown>) => {
        const runtime = hooks(), drafts: unknown[] = [];
        const form = { draft: { routing: "external" }, saving: false, groupProps: {}, commit: () => { drafts.push("commit"); }, setDraft: (next: unknown) => { drafts.push(next); } };
        const { VoiceRouteSettings } = await loadModule<typeof import("./VoiceRouteSettings.tsx")>(new URL("./VoiceRouteSettings.tsx", import.meta.url), runtime, {
            "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n: { language: "en" } }) },
            "../../../../../../logics/voice/useVoice": { useVoice: () => ({ settings: form.draft, directState, directPending: false, error: null,
                updateError: () => {}, send: () => {} }) },
            "../../../../../../logics/voice/routeState": { ...routeState, usesOutputDevice: () => outputDevice },
            "../../../../../../logics/voice/useSettingsDraft": { useSettingsDraft: () => form },
            "../_components/section_label_component/SectionLabelComponent": { SectionLabelComponent: "heading" },
            "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
            "../_components/lead/Lead": { Lead: "lead" },
            "../_components/form_row/FormRow": { FormRow: "row" },
            "../_components/page_pointer/PagePointer": { PageLinkButton: "link" },
            "../../../../../../logics/errors/errorText.ts": { voiceErrorText: () => "" },
        });
        const tree = runtime.render(VoiceRouteSettings, {});
        const select = nodesIn(tree).find(node => node.type === kitStandIns.Select);
        assert.ok(select);
        const options = nodesIn(select).filter(node => node.type === kitStandIns.SelectOption).map(node => node.props.value);
        const words = nodesIn(select).filter(node => node.type === kitStandIns.SelectOption).map(node => node.props.children);
        const native = nodesIn(tree).filter(node => node.type === "select" || node.type === "option");
        const label = nodesIn(tree).find(node => node.type === "label");
        const element = nodesIn(tree).find(node => node.type === "form");
        return { select, options, words, native, label, form: element, drafts, unmount: () => runtime.unmount() };
    };
    const ready = await draw(false, { observation_id: "o-1" });
    assert.deepEqual([ready.select.props["aria-label"], ready.select.props.value, ready.select.props.disabled], ["voice.routing", "external", false]);
    assert.deepEqual([ready.options, ready.words, ready.native], [["external", "managed"], ["voice.routing_external", "voice.routing_managed"], []]);
    assert.equal([ready.label?.props.children].flat()[0], "voice.routing");
    // Enter in the form saves it, as the form's own submit, without leaving the page.
    let prevented = false;
    ready.form?.props.onSubmit({ preventDefault: () => { prevented = true; } });
    assert.deepEqual([prevented, ready.drafts], [true, ["commit"]]);
    ready.drafts.length = 0;
    ready.select.props.onChange({ target: { value: "managed" } });
    assert.deepEqual(ready.drafts, [{ routing: "managed" }]);
    ready.unmount();
    const device = await draw(true, { observation_id: "o-1" });
    assert.deepEqual(device.options, ["external"]);
    device.unmount();
    const changing = await draw(false, { observation_id: "o-1", pending: true });
    assert.equal(changing.select.props.disabled, true);
    changing.unmount();
});

// The route's parts, drawn with what the voice hook gives them.
const loadRoute = async (voice: Record<string, unknown>, voiceErrorText: (...args: unknown[]) => string = () => "") => {
    const runtime = hooks();
    const module = await loadModule<typeof import("./VoiceRouteSettings.tsx")>(new URL("./VoiceRouteSettings.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: object) => values ? `${key}:${JSON.stringify(values)}` : key,
            i18n: { language: "en", exists: (key: string) => key.startsWith("voice_setup_errors.") } }) },
        "../../../../../../logics/voice/useVoice": { useVoice: () => ({ route: {}, error: null, send: () => {}, ...voice }) },
        "../../../../../../logics/voice/routeState": { ...routeState, usesOutputDevice: () => false },
        "../../../../../../logics/voice/useSettingsDraft": { useSettingsDraft: () => null },
        "../_components/section_label_component/SectionLabelComponent": { SectionLabelComponent: "heading" },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/lead/Lead": { Lead: "lead" },
        "../_components/form_row/FormRow": { FormRow: "row" },
        "../_components/page_pointer/PagePointer": { PageLinkButton: "link" },
        "../../../../../../logics/errors/errorText.ts": { voiceErrorText },
    });
    return { runtime, module };
};

// The voice pages say the route in use and lead to where it is chosen (#478, #537, #554).
test("the route summary says the route in use, or that it is loading, and opens the Device page's route", async () => {
    const summary = async (settings: unknown) => {
        const { runtime, module } = await loadRoute({ settings });
        return runtime.render(module.VoiceRouteSummary);
    };
    const managed = await summary({ routing: "managed" });
    assert.equal(managed.type, "row");
    assert.deepEqual([managed.props.label, managed.props.description, managed.props.group, managed.props.keepDescription],
        ["voice.routing", 'voice_ui.route_current:{"route":"voice.routing_managed"}', true, true]);
    assert.deepEqual([managed.props.children.type, managed.props.children.props.tab, managed.props.children.props.target, managed.props.children.props.action],
        ["link", "device", "voice_route", "voice_ui.edit_route"]);
    assert.equal((await summary(null)).props.description, 'voice_ui.route_current:{"route":"voice.loading"}');
});

// What the gate does, said in words and only coloured by its tone. A device route has no OS gate
// to read back, so it says what was asked, not "confirmed".
test("the route's readout says what its gate is doing, in a tone of the same", async () => {
    const cases: [Record<string, unknown>, string, string][] = [
        [{ preparing: true, phase: "open", observed_muted: false }, "neutral", "voice.preparing_microphone"],
        [{ error: "managed_setup_failed", phase: "faulted", observed_muted: false }, "failed", "voice.gate_error"],
        [{ phase: "confirming", observed_muted: false }, "neutral", "voice.gate_pending"],
        [{ phase: "closed", observed_muted: false }, "neutral", "voice.gate_unknown"],
        [{ phase: "open", observed_muted: null }, "neutral", "voice.gate_unknown"],
        [{ phase: "muted", observed_muted: true }, "warning", "voice.gate_muted"],
        [{ phase: "open", observed_muted: false }, "active", "voice.gate_open"],
        [{ phase: "muted", observed_muted: true, covers_direct: true }, "warning", "voice.gate_muted_device"],
        [{ phase: "open", observed_muted: false, covers_direct: true }, "active", "voice.gate_open_device"],
    ];
    for (const [route, tone, words] of cases) {
        const { runtime, module } = await loadRoute({ route });
        const readout = nodesIn(runtime.render(module.VoiceRouteControls)).find(node => node.type === "readout");
        assert.ok(readout);
        assert.deepEqual([readout.props.tone, readout.props.children.props.children], [tone, words], JSON.stringify(route));
    }
});

// The route's own codes (managed_setup_*) are looked up first, then the voice requests' (#460).
test("a problem of a voice request or of the route is said as an alert in the route's words", async () => {
    const asked: unknown[][] = [];
    const say = (...args: unknown[]) => {
        const [code, page, , exists, first] = args;
        asked.push([code, page, typeof exists === "function" ? exists("voice_setup_errors.managed_setup_failed") : null, first]);
        return `said ${String(code)}`;
    };
    const alert = async (voice: Record<string, unknown>) => {
        const { runtime, module } = await loadRoute(voice, say);
        return nodesIn(runtime.render(module.VoiceRouteControls)).find(node => node.props?.role === "alert")?.props.children ?? null;
    };
    assert.equal(await alert({ route: { error: "managed_setup_failed" } }), "said managed_setup_failed");
    assert.deepEqual(asked, [["managed_setup_failed", "voice.routing", true, ["voice_setup_errors"]]]);
    // A voice request's own failure comes first.
    assert.equal(await alert({ error: "voice_busy", route: { error: "managed_setup_failed" } }), "said voice_busy");
    assert.equal(await alert({ route: { ready: true } }), null);
});

test("saved voice settings that name no route choose none in the list", async () => {
    const runtime = hooks();
    const form = { draft: { mode: "original" }, saving: false, groupProps: {}, commit: () => {}, setDraft: () => {} };
    const { VoiceRouteSettings } = await loadModule<typeof import("./VoiceRouteSettings.tsx")>(new URL("./VoiceRouteSettings.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n: { language: "en" } }) },
        "../../../../../../logics/voice/useVoice": { useVoice: () => ({ settings: form.draft, directState: { observation_id: "o-1" }, directPending: false,
            route: {}, error: null, updateError: () => {}, send: () => {} }) },
        "../../../../../../logics/voice/routeState": { ...routeState, usesOutputDevice: () => false },
        "../../../../../../logics/voice/useSettingsDraft": { useSettingsDraft: () => form },
        "../_components/section_label_component/SectionLabelComponent": { SectionLabelComponent: "heading" },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components/lead/Lead": { Lead: "lead" },
        "../_components/form_row/FormRow": { FormRow: "row" },
        "../_components/page_pointer/PagePointer": { PageLinkButton: "link" },
        "../../../../../../logics/errors/errorText.ts": { voiceErrorText: () => "" },
    });
    const tree = runtime.render(VoiceRouteSettings, {});
    const select = nodesIn(tree).find(node => node.type === kitStandIns.Select);
    assert.ok(select);
    assert.equal(select.props.value, undefined);
    assert.equal(nodesIn(tree).find(node => node.type === "lead"), undefined, "nor says what the managed route needs");
    runtime.unmount();
});
