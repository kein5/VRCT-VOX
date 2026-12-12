import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { componentName, draw, hooks, kitStandIns, loadModule, find, findIn, nodesIn } from "../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../logics/test/hookHarness.ts";
import { localeAt, readLocale } from "../../../logics/test/locales.ts";
import * as shapes from "../../../logics/voice/virtualMic.ts";

interface GuideSetup {
    notice?: boolean;
    language?: string;
    // The cables and the TTS output; null before they are read.
    current?: object | null;
    opened?: boolean;
    check?: object;
    // Inside the app (Tauri), where a link opens in the browser through the opener.
    tauri?: boolean;
    openUrl?: (url: string) => Promise<unknown>;
}

const id = (name: string) => JSON.stringify(["Windows WASAPI", name]);
const CABLE = { playback: id("CABLE Input (VB-Audio Virtual Cable)"), recording: id("CABLE Output (VB-Audio Virtual Cable)"),
    playback_label: "CABLE Input (VB-Audio Virtual Cable)", recording_label: "CABLE Output (VB-Audio Virtual Cable)" };
const IDLE = { phase: "idle", playback: null, level: 0, result: null, error: null };
const status = (extra: object = {}) => ({ supported: true, cables: [], error: null, tts_output: null, tts_output_is_cable: false, ...extra });

async function setup(context: TestContext, { notice = true, current = status(), opened = true, check = IDLE, tauri = false,
    language, openUrl = async () => assert.fail("no link opens in this test") }: GuideSetup = {}) {
    const runtime = hooks(), calls: unknown[] = [];
    const state = { notice, status: current, check, opened,
        refreshStatus: () => calls.push("refresh"), startCheck: (playback: unknown) => calls.push(["check", playback]),
        resetCheck: () => calls.push("reset"),
        closeGuide: () => { calls.push("close"); state.opened = false; } };
    const strings = language ? readLocale(language) : null;
    const { VirtualMicGuideController, VB_CABLE_URL } = await loadModule<typeof import("./VirtualMicGuideController.tsx")>(new URL("./VirtualMicGuideController.tsx", import.meta.url), runtime, {
        ...(strings ? { "@useI18n": { useI18n: () => ({ t: (key: string) => localeAt(strings, key) }) } } : {}),
        "@tauri-apps/api/core": { isTauri: () => tauri },
        "@tauri-apps/plugin-opener": { openUrl },
        "@store": {
            useStore_IsOpenedConfigPage: () => ({ updateIsOpenedConfigPage: (value: unknown) => calls.push(["opened", value]) }),
            useStore_SelectedConfigTabId: () => ({ updateSelectedConfigTabId: (value: unknown) => calls.push(["tab", value]) }),
        },
        "../../../logics/common/useConsentDialog": { useConsentDialog: (open: unknown) => ({ dialog: { current: null, open }, close: () => calls.push("closed") }) },
        "../../../logics/voice/useVirtualMic": { useVirtualMic: () => state },
        "../../../logics/voice/virtualMic.ts": shapes,
    });
    context.onTestFinished(() => runtime.unmount());
    // The first render decides; the second shows what that decision opened.
    const render = () => { runtime.render(VirtualMicGuideController); return runtime.render(VirtualMicGuideController); };
    // An element type, or a kit part by its stand-in: the guide is the kit's Dialog, its buttons the kit's Button.
    const all = (tree: unknown, type: unknown) => nodesIn(tree).filter(node => node.type === type);
    return { render, all, calls, state, url: VB_CABLE_URL, remount: runtime.remount };
}

const text = (node: TreeNode) => [node.props.children].flat().filter((item: unknown) => typeof item === "string").join("");

// #943: the guide opens only when the user opens it (the first-run setup's row, the TTS settings),
// never by itself, also on Windows without a cable and before it was ever finished.
test("it never opens by itself, and opens when asked, with a cable or without", async context => {
    for (const current of [status(), status({ cables: [CABLE] }), status({ supported: false }), status({ error: "audio_devices_unavailable" })]) {
        assert.equal((await setup(context, { opened: false, current })).render(), null, JSON.stringify(current));
    }
    assert.notEqual((await setup(context, { notice: true })).render(), null);
    assert.notEqual((await setup(context, { notice: false, current: status({ cables: [CABLE] }) })).render(), null);
});

test("without a cable it says why, points to the cable's own page and keeps looking", async context => {
    const s = await setup(context);
    const tree = s.render();
    const paragraphs = s.all(tree, "p").map(text);
    // The request and its purpose come first.
    assert.deepEqual(paragraphs.slice(0, 2), ["virtual_mic.purpose", "virtual_mic.not_needed"]);
    assert.ok(paragraphs.includes("virtual_mic.install.third_party"));
    assert.ok(paragraphs.includes("virtual_mic.install.searching"));
    assert.equal(s.all(tree, "a")[0].props.href, s.url);
    assert.equal(s.url, "https://vb-audio.com/Cable/");
    // It looked again as soon as it opened (the timer repeats it).
    assert.ok(s.calls.includes("refresh"));
    const buttons = s.all(tree, kitStandIns.Button);
    // One way out, and the cable's page first; nothing about opening by itself.
    assert.deepEqual(buttons.map(button => button.props.children), ["virtual_mic.close", "virtual_mic.install.open_page"]);
    assert.equal(buttons[1].props.autoFocus, true);
    // Close, then the cable's page as the primary Button, in the kit's footer (D-24); the dialog is
    // named by its title alone, as before (D-43).
    const dialog = find(tree, node => node.type === kitStandIns.Dialog);
    assert.ok(dialog);
    assert.deepEqual([dialog.props.open, "aria-describedby" in dialog.props, dialog.props["aria-describedby"]], [true, true, undefined]);
    assert.equal(find(dialog, node => node.type === kitStandIns.DialogTitle)?.props.children, "virtual_mic.title");
    assert.deepEqual(s.all(find(dialog, node => node.type === kitStandIns.DialogFooter), kitStandIns.Button).map(button => button.props.tone),
        [undefined, "primary"]);
    // No test tone and no setting without a cable.
    assert.equal(nodesIn(tree).filter(node => node.type === kitStandIns.Select).length, 0);
});

test("Close and Escape close it and change no setting; it opens again only when asked", async context => {
    const s = await setup(context);
    s.all(s.render(), kitStandIns.Button)[0].props.onClick();
    assert.deepEqual(s.calls.filter(call => call !== "refresh"), ["closed", "close"]);
    assert.equal(s.render(), null);
    const escaped = await setup(context);
    const dialog = find(escaped.render(), node => node.type === kitStandIns.Dialog);
    assert.ok(dialog);
    // Escape: the kit's Dialog asks its owner to close it (Dialog.test.ts).
    dialog.props.onOpenChange(false);
    assert.deepEqual(escaped.calls.filter(call => call !== "refresh"), ["closed", "close"]);
    // Asked again, it opens again.
    escaped.state.opened = true;
    assert.notEqual(escaped.render(), null);
});

test("with a cable it shows both ends, checks with the tone and ends at VRChat's microphone", async context => {
    const s = await setup(context, { notice: false, opened: true, current: status({ cables: [CABLE] }) });
    const tree = s.render();
    const facts = s.all(tree, "dd").map(text);
    assert.deepEqual(facts, [CABLE.playback_label, CABLE.recording_label]);
    const headings = s.all(tree, "h4").map(text);
    assert.deepEqual(headings, ["virtual_mic.found.heading", "virtual_mic.test.heading", "virtual_mic.vrchat.heading"]);
    // In the forms' section (the words) and the shared host, which takes no room of its own.
    assert.deepEqual(String(tree?.props.className).split(" ").sort(), ["container", "host"]);
    // TTS does not play into the cable: the line says so.
    assert.ok(s.all(tree, "p").map(text).includes("virtual_mic.found.output_unset"));
    // TTS does not play into the cable yet: say so and offer the TTS settings, without changing them.
    const buttons = s.all(tree, kitStandIns.Button);
    assert.deepEqual(buttons.map(button => button.props.children),
        ["virtual_mic.found.open_tts", "virtual_mic.test.start", "virtual_mic.done"]);
    // The tone's button is the primary one and takes the first focus; Done is plain, in the footer.
    assert.deepEqual(buttons.map(button => [button.props.tone, button.props.autoFocus]), [[undefined, undefined], ["primary", true], [undefined, undefined]]);
    assert.equal(s.calls.filter(call => Array.isArray(call)).length, 0);
    // The tone plays only when asked, into the cable shown.
    buttons[1].props.onClick();
    assert.deepEqual(s.calls.at(-1), ["check", CABLE.playback]);
    const meter = find(tree, node => node.props?.role === "meter");
    assert.ok(meter);
    assert.equal(meter.props["aria-valuenow"], 0);
    buttons[0].props.onClick();
    assert.deepEqual(s.calls.slice(-2), [["tab", "tts"], ["opened", true]]);
});

// #1262: an output saved under MME by an earlier version is cut at 31 characters. The guide
// checked the first cable, "CABLE In 16ch", and said that was the output; the tone went there.
test("an output saved under a name MME cut short is its cable: shown, said to be the output, and checked", async context => {
    const sixteen = { playback: id("CABLE In 16ch (VB-Audio Virtual Cable)"), recording: id("CABLE Out 16ch (VB-Audio Virtual Cable)"),
        playback_label: "CABLE In 16ch (VB-Audio Virtual Cable)", recording_label: "CABLE Out 16ch (VB-Audio Virtual Cable)" };
    const s = await setup(context, { notice: false, opened: true, current: status({ cables: [sixteen, CABLE],
        tts_output: JSON.stringify(["MME", "CABLE Input (VB-Audio Virtual C"]), tts_output_is_cable: true }) });
    let tree = s.render();
    assert.deepEqual(s.all(tree, "dd").map(text), [CABLE.playback_label, CABLE.recording_label]);
    assert.ok(s.all(tree, "p").map(text).includes("virtual_mic.found.output_set"));
    s.all(tree, kitStandIns.Button).find(button => button.props.children === "virtual_mic.test.start")?.props.onClick();
    assert.deepEqual(s.calls.at(-1), ["check", CABLE.playback], "the tone goes where the voice goes");
    // Another cable chosen in the list is not the output: the guide says so and offers the TTS settings.
    const select = nodesIn(tree).find(node => node.type === kitStandIns.Select);
    assert.ok(select);
    select.props.onChange({ target: { value: sixteen.playback } });
    tree = s.render();
    assert.deepEqual(s.all(tree, "dd").map(text), [sixteen.playback_label, sixteen.recording_label]);
    assert.ok(s.all(tree, "p").map(text).includes("virtual_mic.found.output_unset"));
    assert.ok(s.all(tree, kitStandIns.Button).some(button => button.props.children === "virtual_mic.found.open_tts"));
});

test("while a check runs the meter follows it and the dialog cannot be put away", async context => {
    const s = await setup(context, { notice: false, opened: true, current: status({ cables: [CABLE], tts_output: CABLE.playback, tts_output_is_cable: true }),
        check: { ...IDLE, phase: "running", playback: CABLE.playback, level: 0.62 } });
    const tree = s.render();
    const meter = find(tree, node => node.props?.role === "meter");
    assert.ok(meter);
    assert.equal(meter.props["aria-valuenow"], 62);
    const buttons = s.all(tree, kitStandIns.Button);
    // TTS already plays into the cable: no settings button, and the line says it does.
    assert.deepEqual(buttons.map(button => button.props.disabled), [true, true]);
    assert.ok(s.all(tree, "p").map(text).includes("virtual_mic.found.output_set"));
    assert.equal(text(buttons[0]), "virtual_mic.test.running", "the tone's button says the check runs");
    const dialog = find(tree, node => node.type === kitStandIns.Dialog);
    assert.ok(dialog);
    dialog.props.onOpenChange(false);
    assert.ok(!s.calls.includes("close"));
    // TTS does not play into the cable: its settings wait too, as their button closes the guide and a
    // check started after it would take the running check's late answer.
    const unset = await setup(context, { notice: false, opened: true, current: status({ cables: [CABLE] }),
        check: { ...IDLE, phase: "running", playback: CABLE.playback, level: 0.62 } });
    const settings = unset.all(unset.render(), kitStandIns.Button).find(button => button.props.children === "virtual_mic.found.open_tts");
    assert.equal(settings?.props.disabled, true);
});

for (const language of ["en", "ja"]) test(`${language}: the line about the output device says the state; the way to the settings is the button under it`, () => {
    const line = localeAt(readLocale(language), "virtual_mic.found.output_unset");
    assert.ok(typeof line === "string");
    // The device it should be, once, and no path through the settings (#614).
    assert.equal(line.split("{{playback}}").length - 1, 1);
    assert.doesNotMatch(line, language === "ja" ? /設定の「/ : /settings/i);
});

test("static guide and entry texts exist in English and Japanese", () => {
    const keys = new Set<string>();
    const source = readFileSync(new URL("./VirtualMicGuideController.tsx", import.meta.url), "utf8")
        + readFileSync(new URL("../config_page/setting_section/setting_box/tts/VirtualMicEntry.tsx", import.meta.url), "utf8");
    for (const [, key] of source.matchAll(/"(virtual_mic\.[a-z0-9_.]+)"/g)) keys.add(key);
    assert.ok(keys.has("virtual_mic.done"));
    for (const language of ["en", "ja"]) {
        const strings = readLocale(language);
        for (const key of keys) assert.equal(typeof localeAt(strings, key), "string", `${language}: ${key}`);
    }
});

for (const language of ["en", "ja"]) test(`${language}: failed cable checks show localized alerts`, async context => {
    const strings = readLocale(language);
    const guide = await setup(context, { language, notice: false, current: status({ cables: [CABLE] }) });
    const outcome = findIn(guide.render(), node => componentName(node) === "CheckOutcome", "check outcome");
    for (const code of ["virtual_mic_voice_muted", "virtual_mic_recording_unavailable", "virtual_mic_playback_unavailable",
        "virtual_mic_missing", "virtual_mic_check_busy", "audio_devices_unavailable", "unknown_42"]) {
        const alert = draw(outcome, { ...outcome.props, check: { ...IDLE, phase: "failed", error: code } });
        const expected = localeAt(strings, `virtual_mic.test.error.${code === "unknown_42" ? "other" : code}`);
        assert.ok(typeof expected === "string" && expected.trim(), code);
        assert.deepEqual([alert.props.role, text(alert)], ["alert", expected], code);
    }
});

// D-14 (decided on 2026-11-25): with more than one cable, the choice of the cable is the kit's
// Select, with the kit's options. A choice starts the check over; while a check runs it waits.
test("with several cables the cable is chosen with the kit's Select, which waits while the tone plays", async context => {
    const OTHER = { playback: id("Voicemeeter Input"), recording: id("Voicemeeter Out B1"), playback_label: "Voicemeeter Input", recording_label: "Voicemeeter Out B1" };
    const s = await setup(context, { notice: false, opened: true, current: status({ cables: [CABLE, OTHER] }) });
    const choice = (tree: unknown) => {
        const found = nodesIn(tree).find(node => node.type === kitStandIns.Select);
        assert.ok(found);
        return found;
    };
    let tree = s.render();
    assert.deepEqual([choice(tree).props.value, choice(tree).props.disabled], [CABLE.playback, false]);
    assert.deepEqual(nodesIn(choice(tree)).filter(node => node.type === kitStandIns.SelectOption).map(option => [option.props.value, option.props.children]),
        [[CABLE.playback, CABLE.playback_label], [OTHER.playback, OTHER.playback_label]]);
    assert.deepEqual(nodesIn(tree).filter(node => node.type === "select" || node.type === "option"), []);
    const label = nodesIn(tree).find(node => node.type === "label" && nodesIn(node).some(inner => inner.type === kitStandIns.Select));
    assert.equal(text(s.all(label, "span")[0]), "virtual_mic.found.choose");
    choice(tree).props.onChange({ target: { value: OTHER.playback } });
    tree = s.render();
    assert.equal(choice(tree).props.value, OTHER.playback);
    assert.deepEqual(s.all(tree, "dd").map(text), [OTHER.playback_label, OTHER.recording_label]);
    assert.ok(s.calls.includes("reset"), "a new choice starts the check over");
    s.state.check = { ...IDLE, phase: "running", playback: OTHER.playback, level: 0.4 };
    assert.equal(choice(s.render()).props.disabled, true);
});

// The status is read when the guide opens; until it comes, the guide looks for a cable as without one.
test("before the devices are read it looks for a cable, and says when the list cannot be read", async context => {
    const before = await setup(context, { current: null });
    let tree = before.render();
    assert.deepEqual(before.all(tree, "h4").map(text), ["virtual_mic.install.heading"]);
    assert.equal(text(findIn(tree, node => node.props?.role === "status")), "virtual_mic.install.searching");
    assert.ok(before.calls.includes("refresh"));
    const failed = await setup(context, { current: status({ error: "audio_devices_unavailable" }) });
    tree = failed.render();
    assert.equal(text(findIn(tree, node => node.props?.role === "status")), "virtual_mic.install.list_error");
});

// Outside the app the link is an ordinary link to a new tab; in the app the opener opens it in the
// browser, and when it cannot, the guide shows the address to open by hand.
test("in the app the cable's page opens in the browser, and its address is shown when it cannot", async context => {
    const event = () => { const prevented: boolean[] = []; return { prevented, preventDefault: () => { prevented.push(true); } }; };
    const browser = await setup(context);
    const plain = event();
    await browser.all(browser.render(), "a")[0].props.onClick(plain);
    assert.deepEqual(plain.prevented, [], "the browser follows the link itself");

    const opened: string[] = [];
    let refuse = false;
    const s = await setup(context, { tauri: true, openUrl: async url => {
        opened.push(url);
        if (refuse) throw new Error("no browser");
    } });
    const link = event();
    await s.all(s.render(), "a")[0].props.onClick(link);
    assert.deepEqual([link.prevented, opened], [[true], [s.url]]);
    const alert = (tree: unknown) => find(tree, node => node.props?.role === "alert");
    assert.equal(alert(s.render()), null);
    // The footer's button opens the same page; the opener fails, and the address is shown.
    refuse = true;
    await s.all(s.render(), kitStandIns.Button).find(button => button.props.children === "virtual_mic.install.open_page")?.props.onClick(event());
    let tree = s.render();
    const shown = alert(tree);
    assert.ok(shown);
    assert.equal(text(shown).trim(), "model_downloads.link_error");
    assert.equal(findIn(shown, node => node.type === "code").props.children, s.url);
    // Opened at a later try, the address goes.
    refuse = false;
    await s.all(tree, "a")[0].props.onClick(event());
    tree = s.render();
    assert.equal(alert(tree), null);
    assert.deepEqual(opened, [s.url, s.url, s.url]);
});

// What the check found, under the meter: the outcomes useVirtualMic gives a check.
test("the check's outcome says what was found, with the cable's names", async context => {
    const s = await setup(context, { notice: false, current: status({ cables: [CABLE] }) });
    const outcome = findIn(s.render(), node => componentName(node) === "CheckOutcome", "check outcome");
    const labels = { playback: CABLE.playback_label, recording: CABLE.recording_label };
    assert.deepEqual(outcome.props.labels, labels);
    const at = (check: object) => draw(outcome, { check: { ...IDLE, ...check }, labels });
    const result = (values: object) => ({ heard: false, stopped: false, peak_dbfs: null, recording: CABLE.recording, ...values });
    assert.equal(at({}), null, "nothing before a check");
    assert.equal(at({ phase: "running", playback: CABLE.playback, level: 0.3 }), null);
    for (const code of ["virtual_mic_voice_muted", "virtual_mic_recording_unavailable", "virtual_mic_playback_unavailable",
        "virtual_mic_missing", "virtual_mic_check_busy", "audio_devices_unavailable"]) {
        const said = at({ phase: "failed", error: code });
        assert.deepEqual([said.props.role, said.props.children], ["alert", `virtual_mic.test.error.${code}`]);
    }
    // A reply the app could not read, or a failure without a known code: the general words.
    for (const code of ["invalid", "failed", "virtual_mic_unknown"]) {
        assert.equal(at({ phase: "failed", error: code }).props.children, "virtual_mic.test.error.other", code);
    }
    const stopped = at({ phase: "done", result: result({ stopped: true }) });
    assert.deepEqual([stopped.props.role, stopped.props.children], ["status", "virtual_mic.test.stopped"]);
    const heard = at({ phase: "done", result: result({ heard: true, peak_dbfs: -12 }) });
    assert.deepEqual([heard.props.role, heard.props.className, heard.props.children], ["status", "heard", "virtual_mic.test.heard"]);
    const silent = at({ phase: "done", result: result({ peak_dbfs: -90 }) });
    assert.equal(silent.props.role, "alert");
    assert.deepEqual(nodesIn(silent).filter(node => node.type === "p" || node.type === "li").map(text),
        ["virtual_mic.test.not_heard", "virtual_mic.test.hint_volume", "virtual_mic.test.hint_restart"]);
});
