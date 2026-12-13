import assert from "node:assert/strict";
import { test, vi } from "vitest";
import { readFileSync } from "node:fs";
import { createPendingRequestRecovery, restorePendingValue, settingPendingControl, staticPendingControls, sendWithRecovery } from "./pendingRequestRecovery.ts";
import type { BackendResponse, HeldLine, PendingControlSpec, PendingRestore, ReadAgain } from "./pendingRequestRecovery.ts";
import type { SettingDefinition, SettingLogicsTemplateId } from "./initializationFields.ts";
import { unchecked } from "../test/hookHarness.ts";
import { isThisWindowsRequest, newRequestId } from "./inFlightRequests.ts";

// The templates a setting can name; the type checker keeps this list whole.
const TEMPLATES = { get_only: true, get_list: true, get_set: true, get_set_delete: true, toggle_enable_disable: true,
    weight_download_status: true } satisfies Record<SettingLogicsTemplateId, true>;
const isTemplate = (value: string): value is SettingLogicsTemplateId => Object.keys(TEMPLATES).includes(value);

// On purpose: a restore that reports nothing (undefined), as some of these tests' restores always
// did; the recovery reads that as "nothing changed".
const quietRestore = (restore: () => void) => unchecked<PendingRestore>(restore);

const setup = (spec: PendingControlSpec = settingPendingControl({ base_endpoint_name: "osc_port", logics_template_id: "get_set" })) => {
    const recovery = createPendingRequestRecovery(), reads: string[] = [];
    let value = { state: "pending", data: 9000 };
    recovery.register({ ...spec, restore: () => {
        const next = restorePendingValue(value), changed = next !== value;
        value = next;
        return changed;
    } });
    // The read the recovery sends again, sent under a request_id of its own: read-1, read-2 and so on.
    const send: ReadAgain = endpoint => { reads.push(endpoint); return { requestId: `read-${reads.length}`, sent: Promise.resolve(true) }; };
    // A line sent to the endpoint, as the transport begins it: it holds the control.
    const line = (endpoint: string, requestId?: string): HeldLine => {
        const held = recovery.beginSend(endpoint, requestId);
        assert.ok(held, `${endpoint} holds no control`);
        return held;
    };
    // The core's answer to the nth read sent again, which repeats its request_id.
    const readAnswer = (n: number, status = 200): BackendResponse => ({ endpoint: reads[n - 1], status, result: 9000, request_id: `read-${n}` });
    // The control waits again, as after a newer press.
    const pend = () => { value = { ...value, state: "pending" }; };
    return { recovery, reads, send, line, readAnswer, pend, get value() { return value; } };
};

// Reads that were not sent: the transport said false, threw, or its write was rejected.
const UNSENT: readonly ReadAgain[] = [() => ({ requestId: "unsent", sent: Promise.resolve(false) }), () => { throw Error("sync"); },
    () => ({ requestId: "rejected", sent: Promise.reject(Error("async")) })];

for (const status of [404, 423, 500]) test(`${status} restores only the failed control; only 500 reads confirmed state`, () => {
    const subject = setup();
    let other = { state: "pending", data: true };
    subject.recovery.register({ endpoints: ["/set/disable/logger_feature"], restore: quietRestore(() => { other = restorePendingValue(other); }) });
    assert.equal(subject.recovery.receive({ endpoint: "/set/data/osc_port", status }, subject.send), true);
    assert.deepEqual(subject.value, { state: "ok", data: 9000 });
    assert.equal(other.state, "pending");
    assert.deepEqual(subject.reads, status === 500 ? ["/get/data/osc_port"] : []);
});

test("success and feature-specific errors stay with their existing handlers", () => {
    const subject = setup();
    for (const status of [200, 400, 409, 348]) subject.recovery.receive({ endpoint: "/set/data/osc_port", status }, subject.send);
    assert.equal(subject.value.state, "pending");
    assert.deepEqual(subject.reads, []);
});

test("500 on a read, or failed resync transport, cannot loop or re-lock the control", async () => {
    for (const send of UNSENT) {
        const subject = setup();
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, send);
        subject.recovery.receive({ endpoint: "/get/data/osc_port", status: 500 }, subject.send);
        assert.deepEqual(subject.value, { state: "ok", data: 9000 });
        assert.deepEqual(subject.reads, []);
    }
    await Promise.resolve();
});

test("no read endpoint is invented for runtime switches", () => {
    for (const name of ["TranslationStatus", "TranscriptionSendStatus", "TranscriptionReceiveStatus", "OcrCaptureStatus", "MicThresholdCheckStatus", "SpeakerThresholdCheckStatus"] as const) {
        for (const endpoint of staticPendingControls[name].endpoints) {
            const subject = setup(staticPendingControls[name]);
            subject.recovery.receive({ endpoint, status: 500 }, subject.send);
            assert.equal(subject.value.state, "ok");
            assert.deepEqual(subject.reads, []);
        }
    }
});

test("run connection checks use their actual get names", () => {
    for (const [base, name] of [["IsLMStudioConnected", "lmstudio"], ["IsOllamaConnected", "ollama"]] as const) {
        const subject = setup(staticPendingControls[base]);
        subject.recovery.receive({ endpoint: `/run/${name}_connection`, status: 500 }, subject.send);
        assert.deepEqual(subject.reads, [`/get/data/connected_${name}`]);
    }
    const hotkeys = setup(staticPendingControls.Hotkeys);
    hotkeys.recovery.receive({ endpoint: "/set/data/hotkeys", status: 500 }, hotkeys.send);
    assert.deepEqual(hotkeys.reads, ["/get/data/hotkeys"]);
});

test("delete and both toggle directions restore without synthesizing a success", () => {
    for (const [template, name, prefix] of [["get_set_delete", "deepl_auth_key", "/delete/data/"],
        ["toggle_enable_disable", "logger_feature", "/set/enable/"], ["toggle_enable_disable", "logger_feature", "/set/disable/"]] as const) {
        const subject = setup(settingPendingControl({ base_endpoint_name: name, logics_template_id: template }));
        subject.recovery.receive({ endpoint: prefix + name, status: 500 }, subject.send);
        assert.equal(subject.value.data, 9000);
        assert.equal(subject.value.state, "ok");
        assert.deepEqual(subject.reads, [`/get/data/${name}`]);
    }
});

test("transport false, sync throw and rejection restore, never resend", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    for (const failure of [() => false, () => { throw Error("sync"); }, () => Promise.reject(Error("async"))]) {
        const subject = setup();
        let calls = 0, failures = 0;
        const write = subject.line("/set/data/osc_port");
        assert.equal(await sendWithRecovery(() => { calls++; return failure(); }, () => {
            failures++;
            subject.recovery.failSend(write, undefined, false);
        }), false);
        assert.deepEqual(subject.value, { state: "ok", data: 9000 });
        assert.equal(calls, 1);
        assert.equal(failures, 1);
    }
});

test("successful send stays pending; elapsed time cannot release it", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const subject = setup();
    assert.equal(await sendWithRecovery(() => true, () => assert.fail("unexpected failure")), true);
    vi.advanceTimersByTime(600000);
    assert.equal(subject.value.state, "pending");
    assert.deepEqual(subject.reads, []);
});

test("process exit restores all pending atoms, preserving confirmed values and errors", () => {
    const subject = setup();
    let second = { state: "pending", data: { device: "confirmed" } };
    const failed = { state: "error", data: false };
    subject.recovery.register({ restore: quietRestore(() => { second = restorePendingValue(second); }) });
    subject.recovery.stop();
    assert.deepEqual(subject.value, { state: "ok", data: 9000 });
    assert.deepEqual(second, { state: "ok", data: { device: "confirmed" } });
    assert.equal(restorePendingValue(failed), failed);
    subject.recovery.stop();
    assert.deepEqual(subject.reads, []);
});

test("language, voice and download generations are not registered as generic settings", () => {
    // A weight list is released by its own read only: no weight is downloaded through it (#1052).
    const weights = settingPendingControl({ base_endpoint_name: "ctranslate2_weight", logics_template_id: "weight_download_status" });
    assert.deepEqual(weights, { endpoints: ["/get/data/selectable_ctranslate2_weight_type_dict"], read: "/get/data/selectable_ctranslate2_weight_type_dict" });
    const subject = setup();
    for (const endpoint of ["/set/data/selected_target_languages", "/run/enable_tts", "/run/stop_direct_voice", "/run/start_model_download"])
        subject.recovery.receive({ endpoint, status: 500 }, subject.send);
    assert.deepEqual(subject.reads, []);
    assert.equal(subject.value.state, "pending");
});

test("all configured recovery reads exist in the backend mapping and have UI routes", () => {
    // The specification's endpoints: the Python backend's and the core's own.
    const mappedEndpoints = backendEndpoints();
    const settings = readFileSync(new URL("../configs/config_page_setter/ui_config_setter.ts", import.meta.url), "utf8").split("for (const setting_data")[0];
    // The UI's routes, the domains' among them (ipc/route_manifest.json, #1326).
    const routes: unknown = JSON.parse(readFileSync(new URL("../../../tests/contracts/route_manifest.json", import.meta.url), "utf8")).routes;
    assert.ok(routes && typeof routes === "object");
    // The features read their own state again after a failure (errors/featureRefusal.ts); their tests check those reads.
    for (const read of Object.values(staticPendingControls).map(control => "read" in control ? control.read : undefined)) if (read) {
        assert.ok(mappedEndpoints.has(read), read);
        assert.ok(Object.hasOwn(routes, read), read);
    }
    // Extract only the declarative settings fields; no React / Vite alias imports.
    for (const match of settings.matchAll(/logics_template_id: "([^"]+)"[^}]*?base_endpoint_name: "([^"]+)"/g)) {
        // The template and the endpoint as the source writes them.
        const [, template, endpoint] = match;
        assert.ok(isTemplate(template), template);
        const { read } = settingPendingControl({ logics_template_id: template, base_endpoint_name: endpoint });
        if (read) assert.ok(mappedEndpoints.has(read), read);
        else assert.equal(mappedEndpoints.has(`/get/data/${match[2]}`), false, `Do not omit existing getter: ${match[2]}`);
    }
});

test("a late recovery GET cannot overwrite or release a newer write", () => {
    const subject = setup();
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.line("/set/data/osc_port");
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false);
    assert.equal(subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 200, result: 9001 }, subject.send), true);
});

test("two failing writes serialize recovery reads, then accept the current read", () => {
    const subject = setup();
    for (let i = 0; i < 2; i++) {
        subject.line("/set/data/osc_port");
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    }
    assert.equal(subject.reads.length, 1);
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false);
    assert.equal(subject.reads.length, 2);
    assert.equal(subject.recovery.receive(subject.readAnswer(2), subject.send), true);
    assert.ok(subject.reads.every(endpoint => endpoint.startsWith("/get/")));
});

test("late failed sends do not release a newer generic request", () => {
    const subject = setup();
    const first = subject.line("/set/data/osc_port");
    const second = subject.line("/set/data/osc_port");
    assert.equal(subject.recovery.failSend(first, 8000, false), false);
    assert.equal(subject.value.state, "pending");
    assert.equal(subject.recovery.failSend(second, 8001, false), true);
    assert.equal(subject.value.data, 9000);
});

test("terminal failures republish confirmed atoms for a VR-only pending control", () => {
    const recovery = createPendingRequestRecovery(), publications: unknown[] = [];
    recovery.register({ ...staticPendingControls.TranslationStatus,
        // On purpose: the restore answers with the publish flag it is given, which may be undefined.
        restore: unchecked<PendingRestore>((_request: unknown, _all: unknown, publish: unknown) => { publications.push(publish); return publish; }) });
    recovery.receive({ endpoint: "/set/enable/translation", status: 404 }, () => assert.fail("no read exists"));
    const write = recovery.beginSend("/set/enable/translation");
    assert.ok(write);
    assert.equal(recovery.failSend(write, undefined, false), true);
    assert.deepEqual(publications, [true, true]);
});

test("exit cancels queued recovery reads, including late send rejections", async () => {
    const subject = setup();
    // Called before the read was sent, it stops with a TypeError, as calling undefined did.
    let reject: (reason: unknown) => void = () => { throw new TypeError("reject is not a function"); };
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 },
        () => ({ requestId: "queued", sent: new Promise((_, fail) => { reject = fail; }) }));
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.recovery.stop();
    reject(Error("sidecar exited"));
    await Promise.resolve();
    assert.deepEqual(subject.reads, []);
});

function backendEndpoints() {
    // The core's endpoints as the specification takes them (native/core/tests/spec_catalog.rs).
    const core = JSON.parse(readFileSync(new URL("../../../tools/spec_core_catalog.json", import.meta.url), "utf8"));
    return new Set(core.endpoints.map((entry: { endpoint: string }) => entry.endpoint));
}

test("each kind of setting is released by its own writes and read back with its getter", () => {
    const control = (template: SettingDefinition["logics_template_id"]) => settingPendingControl({ base_endpoint_name: "osc_port", logics_template_id: template });
    assert.deepEqual(control("get_only"), { endpoints: ["/get/data/osc_port"], read: "/get/data/osc_port" });
    assert.deepEqual(control("get_list"), { endpoints: ["/get/data/osc_port"], read: "/get/data/osc_port" });
    assert.deepEqual(control("get_set"), { endpoints: ["/get/data/osc_port", "/set/data/osc_port"], read: "/get/data/osc_port" });
    assert.deepEqual(control("get_set_delete").endpoints, ["/get/data/osc_port", "/set/data/osc_port", "/delete/data/osc_port"]);
    assert.deepEqual(control("toggle_enable_disable").endpoints, ["/get/data/osc_port", "/set/enable/osc_port", "/set/disable/osc_port"]);
    assert.deepEqual(control("weight_download_status"), { endpoints: ["/get/data/selectable_osc_port_type_dict"],
        read: "/get/data/selectable_osc_port_type_dict" });
});

test("the fixed controls name endpoints the backend has", () => {
    const mapped = backendEndpoints();
    for (const [name, control] of Object.entries(staticPendingControls)) {
        assert.ok(control.endpoints.length > 0, name);
        for (const endpoint of control.endpoints) assert.ok(mapped.has(endpoint), `${name}: ${endpoint}`);
        if ("read" in control && control.read) assert.ok(control.endpoints.includes(control.read), `${name} is released by its own read`);
    }
    // A switch is released by both directions.
    for (const name of ["TranslationStatus", "TranscriptionSendStatus", "TranscriptionReceiveStatus", "OcrCaptureStatus",
        "MicThresholdCheckStatus", "SpeakerThresholdCheckStatus"] as const) {
        const [enable, disable] = staticPendingControls[name].endpoints;
        assert.equal(disable, enable.replace("/set/enable/", "/set/disable/"), name);
    }
});

test("the recovery read itself does not count as a newer request", () => {
    const subject = setup();
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    // The transport sends the read through beginSend like any other request.
    subject.line("/get/data/osc_port", "read-1");
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), true);
});

test("a failed read is released without republishing; a failed write republishes", () => {
    const recovery = createPendingRequestRecovery(), calls: unknown[][] = [];
    recovery.register({ ...settingPendingControl({ base_endpoint_name: "osc_port", logics_template_id: "get_set" }),
        restore: (...args: unknown[]) => { calls.push(args); return true; } });
    for (const [endpoint, value] of [["/get/data/osc_port", undefined], ["/set/data/osc_port", 8000]] as const) {
        const line = recovery.beginSend(endpoint);
        assert.ok(line);
        recovery.failSend(line, value, false);
    }
    assert.deepEqual(calls, [[undefined, false, false], [8000, false, true]]);
});

test("a recovery read that could not be sent leaves the next failure free to read again", async () => {
    for (const unsent of UNSENT) {
        const subject = setup();
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, unsent);
        await Promise.resolve();
        await Promise.resolve();
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
        assert.deepEqual(subject.reads, ["/get/data/osc_port"]);
    }
});

test("a recovery read that was sent waits for its answer", async () => {
    const subject = setup();
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    await Promise.resolve();
    await Promise.resolve();
    subject.line("/set/data/osc_port");
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false, "a newer write keeps its own state");
});

// #1327: a line to an endpoint whose control is held pending is a request in flight
// (inFlightRequests.ts), whatever its caller reads.
test("a control is held by its reads and writes, and by no other endpoint", () => {
    const subject = setup(), runtime = setup(staticPendingControls.TranslationStatus);
    for (const endpoint of ["/get/data/osc_port", "/set/data/osc_port"]) assert.equal(subject.recovery.holds(endpoint), true, endpoint);
    for (const endpoint of ["/delete/data/osc_port", "/get/data/osc_ip", "/run/open_filepath_logs"]) assert.equal(subject.recovery.holds(endpoint), false, endpoint);
    assert.equal(runtime.recovery.holds("/set/enable/translation"), true);
    // A registration with only a stop holds nothing.
    const stopOnly = createPendingRequestRecovery();
    stopOnly.register({ stop: () => {} });
    assert.equal(stopOnly.holds("/set/data/osc_port"), false);
});

// The write's wait ran out (inFlightRequests.ts): the core is asked for the value, whose answer
// releases the control; nothing is put back on a guess.
test("a write that got no answer in time has its control read again, and nothing is put back", async () => {
    const subject = setup();
    assert.equal(subject.recovery.unanswered(subject.line("/set/data/osc_port"), subject.send), true);
    assert.deepEqual(subject.reads, ["/get/data/osc_port"]);
    assert.equal(subject.value.state, "pending");
    await Promise.resolve();
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), true, "the read's answer is the control's");
});

test("a read, a control without a read, an older write and an unknown endpoint are not read again", () => {
    const subject = setup(), runtime = setup(staticPendingControls.TranslationStatus);
    const older = subject.line("/set/data/osc_port");
    const newer = subject.line("/set/data/osc_port");
    assert.equal(subject.recovery.unanswered(older, subject.send), false, "a newer write waits");
    assert.equal(subject.recovery.unanswered(subject.line("/get/data/osc_port"), subject.send), false, "a read");
    assert.equal(subject.recovery.beginSend("/run/open_filepath_logs", "command"), undefined, "no control");
    assert.equal(subject.recovery.unanswered({ endpoint: "/run/open_filepath_logs", version: 0, requestId: "command" }, subject.send), false, "no control");
    assert.equal(runtime.recovery.unanswered(runtime.line("/set/enable/translation"), runtime.send), false, "a main switch has no read");
    assert.deepEqual([...subject.reads, ...runtime.reads], []);
    assert.equal(subject.recovery.unanswered(newer, subject.send), true);
    assert.deepEqual(subject.reads, ["/get/data/osc_port"]);
});

// #1327: the read sent again is known by its request_id alone. Before, the first answer of the same
// read took its place: an earlier read of the setting answered first and used it up, and the read's
// own answer, coming after a newer write, then released that write with the older value.
test("the answer of a read sent again is the one that repeats its request_id, not another read's", () => {
    const subject = setup();
    subject.line("/set/data/osc_port", "write-1");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500, request_id: "write-1" }, subject.send);
    assert.deepEqual(subject.reads, ["/get/data/osc_port"]);
    // Another read of the setting, and an answer that names no request: each is taken as any read's.
    assert.equal(subject.recovery.receive({ endpoint: "/get/data/osc_port", status: 200, result: 9000, request_id: "page-read" }, subject.send), true);
    assert.equal(subject.recovery.receive({ endpoint: "/get/data/osc_port", status: 200, result: 9000 }, subject.send), true);
    subject.line("/set/data/osc_port", "write-2");
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false, "the newer write keeps its wait and value");
    // The read's answer came: a later failure reads again at once.
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500, request_id: "write-2" }, subject.send);
    assert.deepEqual(subject.reads, ["/get/data/osc_port", "/get/data/osc_port"]);
});

// #1327: a refusal of a line this window sent puts the control back only while that line is the
// control's newest. Before, any refusal of the endpoint did, and released a newer write still under
// way; a 500 also read the control again, whose answer could show the value from before that write.
for (const status of [403, 404, 423, 500]) test(`a ${status} to an older write leaves the newer write waiting for its own answer`, () => {
    const subject = setup();
    subject.line("/set/data/osc_port", "older");
    subject.line("/set/data/osc_port", "newer");
    assert.equal(subject.recovery.receive({ endpoint: "/set/data/osc_port", status, request_id: "older" }, subject.send), true);
    assert.equal(subject.value.state, "pending");
    assert.deepEqual(subject.reads, []);
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status, request_id: "newer" }, subject.send);
    assert.equal(subject.value.state, "ok");
    assert.deepEqual(subject.reads, status === 500 ? ["/get/data/osc_port"] : []);
});

test("a read refused after a newer write was sent leaves that write waiting", () => {
    const subject = setup();
    subject.line("/get/data/osc_port", "read");
    subject.line("/set/data/osc_port", "write");
    // The routes still handle the refusal (its notice); only the control waits on.
    assert.equal(subject.recovery.receive({ endpoint: "/get/data/osc_port", status: 423, request_id: "read" }, subject.send), true);
    assert.equal(subject.value.state, "pending");
});

// A write whose wait ran out is still known by its request_id: its late refusal does not release a
// write sent after the control was read again.
test("a late refusal of a write whose wait ran out leaves a newer write waiting", async () => {
    const subject = setup();
    assert.equal(subject.recovery.unanswered(subject.line("/set/data/osc_port", "lost"), subject.send), true);
    await Promise.resolve();
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), true);
    subject.line("/set/data/osc_port", "newer");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500, request_id: "lost" }, subject.send);
    assert.equal(subject.value.state, "pending");
    assert.deepEqual(subject.reads, ["/get/data/osc_port"]);
});

// The other window's refusal, and one that names no request, are matched by their endpoint, as
// before: the main window puts its control back and reads the setting again for both windows.
test("a refusal of a line this window did not send is matched by its endpoint", () => {
    for (const request_id of ["other-window", undefined]) {
        const subject = setup();
        subject.line("/set/data/osc_port", "own");
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500, request_id }, subject.send);
        assert.equal(subject.value.state, "ok", String(request_id));
        assert.deepEqual(subject.reads, ["/get/data/osc_port"]);
    }
});

// A line is known until its answer comes, it could not be sent or the session stops; after that, a
// line that names it under another window's request_id is matched by its endpoint. A request_id that
// answers another endpoint is not its.
test("a line is known until its answer, a send that never left or the session's stop", () => {
    const ends: [string, (subject: ReturnType<typeof setup>, line: HeldLine) => void][] = [
        ["answer", subject => { subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 200, result: 9001, request_id: "first" }, subject.send); }],
        ["send that never left", (subject, line) => { subject.recovery.failSend(line, 9001, false); }],
        ["stop", subject => { subject.recovery.stop(); }],
    ];
    for (const [end, ending] of ends) {
        const subject = setup();
        ending(subject, subject.line("/set/data/osc_port", "first"));
        subject.pend();
        subject.line("/set/data/osc_port", "second");
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 404, request_id: "first" }, subject.send);
        assert.equal(subject.value.state, "ok", end);
    }
    const subject = setup();
    subject.line("/set/data/osc_port", "first");
    subject.line("/set/data/osc_port", "second");
    // Another endpoint's answer under the same request_id answers something else, and forgets nothing,
    // also the control's own read.
    subject.recovery.receive({ endpoint: "/get/data/osc_ip_address", status: 200, request_id: "first" }, subject.send);
    subject.recovery.receive({ endpoint: "/get/data/osc_port", status: 200, result: 9000, request_id: "first" }, subject.send);
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 404, request_id: "first" }, subject.send);
    assert.equal(subject.value.state, "pending");
});

// A read sent again that got no answer in its wait no longer holds the reads of the setting: a newer
// failure waiting on it reads now. Its late answer is still known as the read's, and a write sent
// after the read keeps its wait and value.
test("a read sent again that got no answer in time lets a newer failure read now", () => {
    const subject = setup();
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    const lost = subject.line("/get/data/osc_port", "read-1");
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    assert.equal(subject.reads.length, 1, "the newer failure waits on the read under way");
    assert.equal(subject.recovery.unanswered(lost, subject.send), true);
    assert.equal(subject.reads.length, 2);
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false, "a late answer, older than the newer write");
    // The late answer leaves the newer read under way: a failure after it waits on that read.
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    assert.equal(subject.reads.length, 2);
    assert.equal(subject.recovery.receive(subject.readAnswer(2), subject.send), false, "a newer failure asks again");
    assert.equal(subject.reads.length, 3);
    assert.equal(subject.recovery.receive(subject.readAnswer(3), subject.send), true);
    // Another read of the setting that got no answer is not the read sent again: the newer failure
    // still waits on that one.
    const other = setup();
    other.line("/set/data/osc_port");
    other.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, other.send);
    const page = other.line("/get/data/osc_port", "page-read");
    other.line("/set/data/osc_port");
    other.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, other.send);
    assert.equal(other.recovery.unanswered(page, other.send), false);
    assert.equal(other.reads.length, 1);
    // Without a failure waiting on it, nothing is read; the next failure reads at once.
    const alone = setup();
    alone.line("/set/data/osc_port");
    alone.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, alone.send);
    assert.equal(alone.recovery.unanswered(alone.line("/get/data/osc_port", "read-1"), alone.send), false);
    alone.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, alone.send);
    assert.equal(alone.reads.length, 2);
});

// CodeRabbit on #1842: a read sent again whose wait ran out is still known by its request_id. Its late
// answer is the control's when no write was sent after the read, and is passed over when one was.
test("the late answer of a read sent again is passed over once a newer write was sent", () => {
    for (const newer of [false, true]) {
        const subject = setup();
        subject.line("/set/data/osc_port");
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
        assert.equal(subject.recovery.unanswered(subject.line("/get/data/osc_port", "read-1"), subject.send), false);
        if (newer) subject.line("/set/data/osc_port");
        assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), !newer, `a newer write: ${newer}`);
    }
});

// CodeRabbit on #1842: a read asked for while another is under way waits for that one, and is not sent
// once a newer write was sent meanwhile: a read sent after that write could still give the value from
// before it. The newer write's own end settles the control.
test("a read held back for the one under way is not sent once a newer write was sent", () => {
    const subject = setup();
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.pend();
    subject.line("/set/data/osc_port");
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false);
    assert.deepEqual(subject.reads, ["/get/data/osc_port"], "no read after the newer write");
    assert.equal(subject.value.state, "pending");
    // The newer write's failure reads at once: nothing is under way.
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    assert.deepEqual(subject.reads, ["/get/data/osc_port", "/get/data/osc_port"]);
});

// CodeRabbit on #1842: a write whose send failed after it started may still have reached the core,
// so its line stays known; its late refusal does not release a write sent after it. A line that never
// left this window is forgotten at once.
test("a line whose write failed after it started stays known; one that never left is forgotten", () => {
    for (const written of [true, false]) {
        const subject = setup();
        assert.equal(subject.recovery.failSend(subject.line("/set/data/osc_port", "failed"), 9001, written), true);
        subject.pend();
        subject.line("/set/data/osc_port", "newer");
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500, request_id: "failed" }, subject.send);
        // A line forgotten is the other window's to this one: its refusal is matched by its endpoint.
        assert.equal(subject.value.state, written ? "pending" : "ok", `written: ${written}`);
        assert.deepEqual(subject.reads, written ? [] : ["/get/data/osc_port"]);
    }
});

// CodeRabbit on #1842: the transport may deliver a line twice (see "Transport"). This window names its
// requests under a mark of its own, so an answer it took already that comes again is passed over: it is
// not taken for the other window's, and the routes do not take it twice.
test("an answer this window took already that comes again is passed over", () => {
    const subject = setup(), first = newRequestId(), second = newRequestId();
    assert.ok(isThisWindowsRequest(first) && !isThisWindowsRequest("other-window"));
    subject.line("/set/data/osc_port", first);
    const refusal = { endpoint: "/set/data/osc_port", status: 500, request_id: first };
    assert.equal(subject.recovery.receive(refusal, subject.send), true);
    assert.deepEqual(subject.reads, ["/get/data/osc_port"]);
    subject.pend();
    subject.line("/set/data/osc_port", second);
    assert.equal(subject.recovery.receive(refusal, subject.send), false);
    assert.equal(subject.value.state, "pending");
    assert.deepEqual(subject.reads, ["/get/data/osc_port"]);
    const answer = { endpoint: "/set/data/osc_port", status: 200, result: 9001, request_id: second };
    assert.equal(subject.recovery.receive(answer, subject.send), true);
    assert.equal(subject.recovery.receive(answer, subject.send), false, "a 200 is not taken twice either");
    // An endpoint that holds no control is the routes' alone, whatever its request_id.
    assert.equal(subject.recovery.receive({ endpoint: "/run/open_filepath_logs", status: 200, request_id: newRequestId() }, subject.send), true);
});

// A read sent again whose write failed after it started may still have reached the core: its late
// answer is still the read's. A send that fails after the read's wait ran out leaves the newer read
// under way alone.
test("a read sent again that failed to send stays known, and leaves a newer read under way", async () => {
    let fail: (sent: boolean) => void = () => {};
    const failing: ReadAgain = endpoint => {
        const asked = subject.send(endpoint);
        return asked && { ...asked, sent: new Promise<boolean>(done => { fail = done; }) };
    };
    const subject = setup();
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, failing);
    const first = subject.line("/get/data/osc_port", "read-1");
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    assert.equal(subject.recovery.unanswered(first, subject.send), true);
    assert.equal(subject.reads.length, 2);
    fail(false);
    await Promise.resolve();
    await Promise.resolve();
    // The newer read is still under way: a failure after it waits on it.
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    assert.equal(subject.reads.length, 2);
    // The first read's late answer is still its own: older than the newer writes, it is passed over.
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false);
});

test("a read sent again whose send failed lets its late answer be checked as the read's", async () => {
    const subject = setup();
    const unconfirmed: ReadAgain = endpoint => { const asked = subject.send(endpoint); return asked && { ...asked, sent: Promise.resolve(false) }; };
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, unconfirmed);
    await Promise.resolve();
    await Promise.resolve();
    subject.line("/set/data/osc_port");
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false, "older than the newer write");
});

// The session's stop leaves no read under way: after it, a failure reads at once.
test("the session's stop leaves no read under way", () => {
    const subject = setup();
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.recovery.stop();
    subject.pend();
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    assert.deepEqual(subject.reads, ["/get/data/osc_port", "/get/data/osc_port"]);
});

// CodeRabbit on #1842: a read sent again whose send failed runs the read waiting on it once. Its late
// answer does not run it again, and the read it ran is the one whose answer counts.
test("a read sent again whose send failed runs the read waiting on it only once", async () => {
    let fail: (sent: boolean) => void = () => {};
    const subject = setup();
    const failing: ReadAgain = endpoint => {
        const asked = subject.send(endpoint);
        return asked && { ...asked, sent: new Promise<boolean>(done => { fail = done; }) };
    };
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, failing);
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    fail(false);
    await Promise.resolve();
    await Promise.resolve();
    assert.equal(subject.reads.length, 2);
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false, "the failed read's late answer");
    assert.equal(subject.reads.length, 2, "and no read again for it");
    assert.equal(subject.recovery.receive(subject.readAnswer(2), subject.send), true, "the read it ran counts");
});

// CodeRabbit on #1842: a read held back for a newer write is owed until that write tells the value.
// When the write ends without telling it (its send fails, or it is refused without a read), the read
// is sent then; its answer, or its 500 and the read that follows, tells the value instead.
test("a read held back for a newer write is sent when that write ends without telling the value", () => {
    const ends: [string, (subject: ReturnType<typeof setup>, newer: HeldLine) => void, number][] = [
        ["failed send", (subject, newer) => { subject.recovery.failSend(newer, 9002, false); }, 2],
        ["refusal without a read", subject => { subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 423, request_id: "newer" }, subject.send); }, 2],
        // A 400 is the routes' error to handle, not a value the core confirmed.
        ["400", subject => { subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 400, result: { data: 9000 }, request_id: "newer" }, subject.send); }, 2],
        ["answer", subject => {
            subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 200, result: 9002, request_id: "newer" }, subject.send);
            subject.line("/set/data/osc_port", "next");
            subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 404, request_id: "next" }, subject.send);
        }, 1],
    ];
    for (const [end, ending, reads] of ends) {
        const subject = setup();
        subject.line("/set/data/osc_port");
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
        subject.line("/set/data/osc_port");
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
        subject.pend();
        const newer = subject.line("/set/data/osc_port", "newer");
        assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false);
        assert.equal(subject.reads.length, 1, end);
        ending(subject, newer);
        assert.equal(subject.reads.length, reads, end);
    }
});

// CodeRabbit on #1842: the newer write may end before the read under way does. Its end is kept, so
// the held-back read is sent once that read ends unless the write's answer told the value.
test("a held-back read is sent when the newer write ended first without telling the value", () => {
    const ends: [string, (subject: ReturnType<typeof setup>, newer: HeldLine) => void, number][] = [
        ["failed send", (subject, newer) => { subject.recovery.failSend(newer, 9002, false); }, 2],
        ["refusal without a read", subject => { subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 423, request_id: "newer" }, subject.send); }, 2],
        ["400", subject => { subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 400, result: { data: 9000 }, request_id: "newer" }, subject.send); }, 2],
        ["answer", subject => { subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 200, result: 9002, request_id: "newer" }, subject.send); }, 1],
    ];
    for (const [end, ending, reads] of ends) {
        const subject = setup();
        subject.line("/set/data/osc_port");
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
        subject.line("/set/data/osc_port");
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
        ending(subject, subject.line("/set/data/osc_port", "newer"));
        assert.equal(subject.reads.length, 1, `${end}: the read under way is still the only one`);
        assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false);
        assert.equal(subject.reads.length, reads, end);
    }
});

// CodeRabbit on #1842: a read's answer tells nothing of the newer write, so a read held back for that
// write stays owed when an ordinary read of the setting answers meanwhile.
test("an ordinary read's answer leaves a held-back read owed", () => {
    const subject = setup();
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.line("/set/data/osc_port", "newer");
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false);
    subject.line("/get/data/osc_port", "page-read");
    assert.equal(subject.recovery.receive({ endpoint: "/get/data/osc_port", status: 200, result: 9000, request_id: "page-read" }, subject.send), true);
    // A read that could not be sent ends no write either.
    subject.recovery.failSend(subject.line("/get/data/osc_port", "unsent-read"), undefined, false);
    assert.equal(subject.reads.length, 1, "the owed read waits for the write");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 423, request_id: "newer" }, subject.send);
    assert.equal(subject.reads.length, 2, "the owed read is sent");
});

// CodeRabbit on #1842: only the newest write's own end sends a read held back for it. A refusal of
// another line of the setting, the other window's or one without a request_id, puts the control back
// as before but leaves the read owed.
test("a refusal of another line leaves a held-back read owed for the newest write", () => {
    const subject = setup();
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.line("/set/data/osc_port", "newer");
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false);
    for (const request_id of [undefined, "other-window"])
        subject.recovery.receive({ endpoint: "/get/data/osc_port", status: 423, request_id }, subject.send);
    assert.equal(subject.reads.length, 1, "the read stays owed");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 423, request_id: "newer" }, subject.send);
    assert.equal(subject.reads.length, 2);
});

// CodeRabbit on #1842: a read this window sent before a newer write answers with what the control held
// before that write. Its answer is passed over: it neither settles the write's wait nor replaces its
// value. A read sent after the write is taken.
test("a read of this window's that a newer write overtook is passed over", () => {
    const subject = setup();
    subject.line("/get/data/osc_port", "early");
    subject.line("/set/data/osc_port", "write");
    assert.equal(subject.recovery.receive({ endpoint: "/get/data/osc_port", status: 200, result: 9000, request_id: "early" }, subject.send), false);
    subject.line("/get/data/osc_port", "later");
    assert.equal(subject.recovery.receive({ endpoint: "/get/data/osc_port", status: 200, result: 9001, request_id: "later" }, subject.send), true);
    // An older write's success still goes to the routes, as before: it is what the core did, and what
    // it changed is read again from there. The newer write's answer then gives the last value.
    subject.line("/set/data/osc_port", "older");
    subject.line("/set/data/osc_port", "newer");
    assert.equal(subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 200, result: 9001, request_id: "older" }, subject.send), true);
});

// A 500 to the newest write reads the control again once: that read takes the place of a read held
// back for the write.
test("a 500 to the newest write reads the control once, also with a read owed", () => {
    const subject = setup();
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    subject.line("/set/data/osc_port", "newer");
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false);
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500, request_id: "newer" }, subject.send);
    assert.equal(subject.reads.length, 2);
    assert.equal(subject.recovery.receive(subject.readAnswer(2), subject.send), true, "no read waits on it");
    assert.equal(subject.reads.length, 2);
});

// CodeRabbit on #1842: an older write's 500 does not put back a newer write (decision 1 of #1842), but
// the older write may have changed the core in part. A read is owed for it: sent when the newer write
// ends without telling the value, whichever ends first, and not when the newer write succeeds.
test("an older write's 500 owes a read that the newer write's own end settles", () => {
    const refuse = (subject: ReturnType<typeof setup>, status: number, request_id: string) =>
        subject.recovery.receive({ endpoint: "/set/data/osc_port", status, result: 9001, request_id }, subject.send);
    const orders: [string, (subject: ReturnType<typeof setup>) => void, number][] = [
        ["the newer write refused after", subject => { refuse(subject, 500, "older"); refuse(subject, 423, "newer"); }, 1],
        ["the newer write's 400 after", subject => { refuse(subject, 500, "older"); refuse(subject, 400, "newer"); }, 1],
        ["the newer write answered after", subject => { refuse(subject, 500, "older"); refuse(subject, 200, "newer"); }, 0],
        ["the newer write refused first", subject => { refuse(subject, 423, "newer"); refuse(subject, 500, "older"); }, 1],
        ["the newer write answered first", subject => { refuse(subject, 200, "newer"); refuse(subject, 500, "older"); }, 0],
        ["the newer write's 500 after, read once", subject => { refuse(subject, 500, "older"); refuse(subject, 500, "newer"); }, 1],
    ];
    for (const [order, ending, reads] of orders) {
        const subject = setup();
        subject.line("/set/data/osc_port", "older");
        subject.line("/set/data/osc_port", "newer");
        ending(subject);
        assert.equal(subject.reads.length, reads, order);
    }
    // While the newer write waits, the older 500 reads nothing yet.
    const waiting = setup();
    waiting.line("/set/data/osc_port", "older");
    waiting.line("/set/data/osc_port", "newer");
    refuse(waiting, 500, "older");
    assert.equal(waiting.value.state, "pending");
    assert.deepEqual(waiting.reads, []);
    // An older read's 500 changed nothing in the core: no read is owed for it.
    const read = setup();
    read.line("/get/data/osc_port", "older-read");
    read.line("/set/data/osc_port", "newer");
    read.recovery.receive({ endpoint: "/get/data/osc_port", status: 500, request_id: "older-read" }, read.send);
    refuse(read, 423, "newer");
    assert.deepEqual(read.reads, []);
});

// CodeRabbit on #1842: a write's late 500, after its control was read again for its lost answer, asks
// for a newer read. Once that read is sent, the older read's late answer does not overwrite it.
test("the late answer of a read sent again does not overwrite a read sent after it", async () => {
    const subject = setup();
    const lost = subject.line("/set/data/osc_port", "lost");
    assert.equal(subject.recovery.unanswered(lost, subject.send), true);
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500, request_id: "lost" }, subject.send);
    assert.equal(subject.recovery.unanswered(subject.line("/get/data/osc_port", "read-1"), subject.send), true);
    assert.equal(subject.reads.length, 2);
    assert.equal(subject.recovery.receive(subject.readAnswer(1), subject.send), false, "older than the read after it");
    assert.equal(subject.recovery.receive(subject.readAnswer(2), subject.send), true);
});

// The settings window sends no read again (the main window does, #1325): it holds none, and the main
// window's read comes to it as any line.
test("a window that sends no read again holds none", () => {
    const subject = setup(), none: ReadAgain = () => null;
    subject.line("/set/data/osc_port");
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, none);
    assert.equal(subject.value.state, "ok");
    subject.line("/set/data/osc_port");
    assert.equal(subject.recovery.receive({ endpoint: "/get/data/osc_port", status: 200, result: 9000, request_id: "main-window" }, none), true);
    subject.recovery.receive({ endpoint: "/set/data/osc_port", status: 500 }, subject.send);
    assert.deepEqual(subject.reads, ["/get/data/osc_port"], "nothing is left to wait on");
});
