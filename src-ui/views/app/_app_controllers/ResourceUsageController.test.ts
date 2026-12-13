import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, stubGlobals } from "../../../logics/test/hookHarness.ts";
import { flush } from "../../../logics/test/bridgeHarness.ts";
import * as resourceUsage from "../../../logics/resources/resourceUsage.ts";
import { RESOURCE_POLL_HEXAGRAM_MS, RESOURCE_POLL_MS, type ResourceUsage } from "../../../logics/resources/resourceUsage.ts";

// #1924: what the app uses of the PC is read only while something shows it: every 2 s while the
// main window is in sight or the VR panel is on, every 5 s while only the hexagram is; never before
// the core is ready, nor of a core that has stopped. While the hexagram is on it is sent its figure
// and level each time they change, and none once it is off. #1925: what turning each switch on
// would add is read every 2 s, only while the main window is in sight. The main window is in sight
// while the shell says its window is shown and not minimized and its page is not hidden (decision
// set 311): WebView2 never hides the page. The hexagram counts only where it can come out (decision
// set 328): its switch can be on under native Wayland, where it never does.

const ROUTE = "/get/data/resource_usage";
const FORECAST = "/get/data/resource_forecast";
const t = (key: string, values?: Record<string, unknown>) => (values ? `${key}:${JSON.stringify(values)}` : key);
const reading: ResourceUsage = { state: "ready", age_ms: 100, level: "within", cpu: null, vram: null,
    ram: { app: { speech: 0, conversion: 0, other: 1024 ** 3 }, size: 16 * 1024 ** 3, used: 8 * 1024 ** 3, line: 12 * 1024 ** 3 } };

async function controller(context: TestContext) {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "setTimeout", "clearTimeout"] });
    const runtime = hooks(), sent: string[] = [], invoked: [string, unknown][] = [];
    const state: { reserve: number; ready: boolean; stopped: boolean; hidden: boolean; vr: boolean; hexagram: boolean | undefined;
        usage: ResourceUsage | null; refuse: boolean; slow: boolean; window: boolean | "later"; shell: boolean;
        canComeOut: boolean | "later" } = { reserve: 4, ready: true, stopped: false, hidden: false, vr: false, hexagram: false, usage: null,
        refuse: false, slow: false, window: true, shell: true, canComeOut: true };
    // The sends the shell has not answered yet, while it is slow, oldest first.
    const unanswered: { take: () => void; refuse: () => void }[] = [];
    // The shell's answers to whether the main window is in sight, while it answers later.
    const sightAnswers: ((inSight: boolean) => void)[] = [];
    // The shell's answers to whether the hexagram can come out, while it answers later.
    const canComeOutAnswers: ((supported: boolean) => void)[] = [];
    // The page's visibility, which the controller follows (document.visibilityState).
    const listeners = new Map<string, () => void>();
    const document = {
        get visibilityState() { return state.hidden ? "hidden" : "visible"; },
        addEventListener: (name: string, listener: () => void) => { listeners.set(name, listener); },
        removeEventListener: (name: string) => { listeners.delete(name); },
    };
    // The shell's events to the main window, of which the controller listens to whether it is in sight.
    const events = new Map<string, (event: { payload: unknown }) => void>();
    const listen = async (name: string, handler: (event: { payload: unknown }) => void) => {
        if (!state.shell) throw new Error("no shell");
        events.set(name, handler);
        return () => { events.delete(name); };
    };
    stubGlobals(context, { document });
    context.onTestFinished(() => runtime.unmount());
    const { ResourceUsageController } = await loadModule<typeof import("./ResourceUsageController.tsx")>(new URL("./ResourceUsageController.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t }) },
        "@store": { sessionRegistry: { get backend_stopped() { return state.stopped; } } },
        "@tauri-apps/api/core": { invoke: async (command: string, args: unknown) => {
            invoked.push([command, args]);
            if (command === "main_window_in_sight") {
                if (!state.shell) throw new Error("no shell");
                if (state.window === "later") return new Promise<boolean>(answer => { sightAnswers.push(answer); });
                return state.window;
            }
            if (command === "companion_hexagram_supported") {
                if (!state.shell) throw new Error("no shell");
                if (state.canComeOut === "later") return new Promise<boolean>(answer => { canComeOutAnswers.push(answer); });
                return state.canComeOut;
            }
            if (state.slow) return new Promise<void>((take, refuse) => { unanswered.push({ take, refuse: () => refuse(new Error("no shell")) }); });
            if (state.refuse) throw new Error("no shell");
        } },
        "@tauri-apps/api/event": { listen },
        "@logics_common": { useIsBackendReady: () => ({ currentIsBackendReady: { state: "ok", data: state.ready } }) },
        "@logics_configs": {
            useAdvancedSettings: () => ({ currentResourceBudgetDeductionGib: { state: "ok", data: state.reserve } }),
            useVr: () => ({ currentIsEnabledOverlayVrPanel: { state: "ok", data: state.vr } }),
            useTrayCompanion: () => ({ currentTrayCompanionHexagram: state.hexagram === undefined ? undefined : { state: "ok", data: state.hexagram } }),
        },
        "../../../logics/common/ipcClient.ts": { sendCommand: async (endpoint: string) => { sent.push(endpoint); return true; } },
        "../../../logics/resources/useResourceUsage.ts": { useResourceUsage: () => ({ currentResourceUsage: { state: "ok", data: state.usage } }) },
        "../../../logics/resources/resourceUsage.ts": resourceUsage,
    });
    // How many times it asks for `route` while it is drawn as it is now and the time passes.
    const asked = (route: string, ms: number) => {
        sent.length = 0;
        assert.equal(runtime.render(ResourceUsageController), null);
        vi.advanceTimersByTime(ms);
        assert.ok(sent.every(endpoint => endpoint === ROUTE || endpoint === FORECAST), sent.join());
        return sent.filter(endpoint => endpoint === route).length;
    };
    const after = (ms: number) => asked(ROUTE, ms);
    const render = async () => { runtime.render(ResourceUsageController); await flush(); };
    const turn = (visible: boolean) => { state.hidden = !visible; listeners.get("visibilitychange")?.(); };
    // The shell says whether the main window is in sight: put away in the tray or minimized, or back.
    const sight = (inSight: boolean) => {
        const handler = events.get("main-window-sight");
        assert.ok(handler, "the controller listens to the shell");
        handler({ payload: inSight });
    };
    return { state, after, asked, render, turn, sight, sightAnswers, canComeOutAnswers, invoked, sent, unanswered,
        unmount: () => runtime.unmount() };
}

test("changing the memory reserve refreshes both lines without waiting for the next poll", async context => {
    const s = await controller(context);
    await s.render();
    s.sent.length = 0;
    s.state.reserve = 2;
    await s.render();
    assert.deepEqual(s.sent, [ROUTE, FORECAST]);
    s.turn(false);
    s.state.reserve = 8;
    s.sent.length = 0;
    await s.render();
    assert.deepEqual(s.sent, []);
});

test("in sight, the main window reads what the app uses every two seconds, and nothing once it is out of sight", async context => {
    const s = await controller(context);
    // At once when it is drawn, then at its pace; drawn again, it keeps its timer.
    assert.equal(s.after(0), 1);
    await flush();
    assert.equal(s.after(RESOURCE_POLL_MS * 3), 3);
    assert.equal(s.after(RESOURCE_POLL_MS - 1), 0);
    // The shell says the window is put away in the tray or minimized, while the page still says it is
    // visible, as WebView2 does.
    s.sight(false);
    assert.equal(s.after(RESOURCE_POLL_MS * 5), 0, "put away in the tray or minimized");
    assert.equal(s.asked(FORECAST, RESOURCE_POLL_MS * 5), 0);
    s.sight(true);
    assert.equal(s.after(0), 1);
    // The page hidden counts too, as WebKitGTK hides it, whatever the shell said.
    s.turn(false);
    assert.equal(s.after(RESOURCE_POLL_MS * 5), 0, "the page hidden");
    s.turn(true);
    assert.equal(s.after(0), 1);
});

test("the shell's answer when the page starts counts until the shell says otherwise", async context => {
    const s = await controller(context);
    // Started in the tray: once the shell answers, nothing more is read.
    s.state.window = false;
    s.after(0);
    await flush();
    assert.equal(s.after(RESOURCE_POLL_MS * 5), 0);
    assert.equal(s.asked(FORECAST, RESOURCE_POLL_MS * 5), 0);
    s.sight(true);
    assert.equal(s.after(RESOURCE_POLL_MS * 2), 3);
});

test("a change the shell sent while its answer was on its way is not undone by the answer", async context => {
    const s = await controller(context);
    s.state.window = "later";
    s.after(0);
    await flush();
    // The window is put away and comes back while the answer, worked out before, is on its way.
    s.sight(false);
    s.sight(true);
    s.sightAnswers.shift()?.(false);
    await flush();
    assert.equal(s.after(RESOURCE_POLL_MS * 2), 2, "the change the shell sent last holds");
});

test("without a shell to ask, the main window counts as in sight, as in a browser", async context => {
    const s = await controller(context);
    s.state.shell = false;
    assert.equal(s.after(0), 1);
    await flush();
    assert.equal(s.after(RESOURCE_POLL_MS * 3), 3);
    assert.equal(s.asked(FORECAST, RESOURCE_POLL_MS * 2), 2);
});

test("out of sight, the VR panel keeps the two seconds and the hexagram alone five", async context => {
    const s = await controller(context);
    s.state.hidden = true;
    s.state.vr = true;
    assert.equal(s.after(RESOURCE_POLL_MS * 2), 3);
    s.state.vr = false;
    s.state.hexagram = true;
    assert.equal(s.after(RESOURCE_POLL_HEXAGRAM_MS * 2), 3);
    // The hexagram's setting not read yet: nothing shows it.
    s.state.hexagram = undefined;
    assert.equal(s.after(RESOURCE_POLL_HEXAGRAM_MS * 2), 0);
    s.state.hexagram = true;
    assert.equal(s.after(0), 1);
    s.unmount();
    s.sent.length = 0;
    vi.advanceTimersByTime(RESOURCE_POLL_HEXAGRAM_MS * 2);
    assert.deepEqual(s.sent, [], "put away, it reads nothing");
});

test("where the hexagram cannot come out, its switch on reads nothing out of sight and sends it nothing", async context => {
    const s = await controller(context);
    const sentToHexagram = () => s.invoked.filter(([command]) => command === "companion_publish_resources");
    // Native Wayland: the shell answers when the page starts, then the switch is on, yet the
    // hexagram never comes out.
    s.state.canComeOut = false;
    await s.render();
    s.state.hexagram = true;
    s.state.usage = reading;
    await s.render();
    s.turn(false);
    assert.equal(s.after(RESOURCE_POLL_HEXAGRAM_MS * 4), 0, "the main window out of sight");
    assert.deepEqual(sentToHexagram(), []);
    // What does show it goes on as before.
    s.state.vr = true;
    assert.equal(s.after(RESOURCE_POLL_MS * 2), 3, "the VR panel on");
    s.state.vr = false;
    assert.equal(s.after(RESOURCE_POLL_HEXAGRAM_MS * 2), 0, "the VR panel off again");
    s.turn(true);
    assert.equal(s.after(RESOURCE_POLL_MS * 2), 3, "the main window in sight");
    await s.render();
    assert.deepEqual(sentToHexagram(), []);
    // Asked once, however often the controller is drawn.
    assert.equal(s.invoked.filter(([command]) => command === "companion_hexagram_supported").length, 1);
});

test("the hexagram counts until the shell says it cannot come out", async context => {
    const s = await controller(context);
    const sentToHexagram = () => s.invoked.filter(([command]) => command === "companion_publish_resources").map(([, args]) => args);
    s.state.canComeOut = "later";
    s.state.hexagram = true;
    s.state.hidden = true;
    s.state.usage = reading;
    await s.render();
    assert.equal(s.after(RESOURCE_POLL_HEXAGRAM_MS * 2), 2, "before the shell answers, as before");
    const figure = { value: "resource_usage.short.ram 1.0 GB", level: "within" };
    assert.deepEqual(sentToHexagram(), [{ resources: figure }]);
    // The shell says it cannot: nothing more is read, and the shell is told to drop the figure.
    s.canComeOutAnswers.shift()?.(false);
    await s.render();
    await s.render();
    assert.equal(s.after(RESOURCE_POLL_HEXAGRAM_MS * 2), 0);
    assert.deepEqual(sentToHexagram(), [{ resources: figure }, { resources: null }]);
});

test("without a shell to ask, the hexagram's switch counts as before", async context => {
    const s = await controller(context);
    s.state.shell = false;
    s.state.hexagram = true;
    s.state.hidden = true;
    await s.render();
    assert.equal(s.after(RESOURCE_POLL_HEXAGRAM_MS * 2), 2);
});

test("what each switch would add is read every two seconds while the main window is in sight, and only then", async context => {
    const s = await controller(context);
    assert.equal(s.asked(FORECAST, 0), 1);
    assert.equal(s.asked(FORECAST, RESOURCE_POLL_MS * 3), 3);
    // Out of sight the VR panel and the hexagram go on reading what the app uses, not this.
    s.turn(false);
    s.state.vr = true;
    s.state.hexagram = true;
    assert.equal(s.asked(FORECAST, RESOURCE_POLL_MS * 5), 0);
    s.turn(true);
    assert.equal(s.asked(FORECAST, 0), 1);
    s.state.ready = false;
    assert.equal(s.asked(FORECAST, RESOURCE_POLL_MS * 2), 0);
    s.state.ready = true;
    s.state.stopped = true;
    assert.equal(s.asked(FORECAST, RESOURCE_POLL_MS * 2), 0);
});

test("nothing is asked before the core is ready, nor of a core that has stopped", async context => {
    const s = await controller(context);
    s.state.ready = false;
    assert.equal(s.after(RESOURCE_POLL_MS * 2), 0);
    s.state.ready = true;
    assert.equal(s.after(0), 1);
    s.state.stopped = true;
    assert.equal(s.after(RESOURCE_POLL_MS * 2), 0);
    s.state.stopped = false;
    assert.equal(s.after(RESOURCE_POLL_MS), 1);
});

test("the hexagram is sent its figure while it is on, each change once, and none once it is off", async context => {
    const s = await controller(context);
    const sentToHexagram = () => s.invoked.filter(([command]) => command === "companion_publish_resources").map(([, args]) => args);
    // Never on: nothing is sent, as a browser has no shell to send to.
    s.state.usage = reading;
    await s.render();
    assert.deepEqual(sentToHexagram(), []);
    s.state.hexagram = true;
    await s.render();
    await s.render();
    const figure = { value: "resource_usage.short.ram 1.0 GB", level: "within" };
    assert.deepEqual(sentToHexagram(), [{ resources: figure }]);
    s.state.usage = { ...reading, level: "over_line" };
    await s.render();
    assert.equal(sentToHexagram().length, 2);
    s.state.hexagram = false;
    await s.render();
    await s.render();
    assert.deepEqual(sentToHexagram().slice(2), [{ resources: null }]);
});

test("a figure the shell refuses is logged once and sent again every two seconds until it takes it, and the readout goes on", async context => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    context.onTestFinished(() => logged.mockRestore());
    const s = await controller(context);
    const sentToHexagram = () => s.invoked.filter(([command]) => command === "companion_publish_resources").map(([, args]) => args);
    // Each step waits without drawing the controller again: the readings may stay as they are, as
    // when the core stops answering.
    const wait = async (ms: number) => { vi.advanceTimersByTime(ms); await flush(); };
    s.state.usage = reading;
    s.state.refuse = true;
    s.state.hexagram = true;
    await s.render();
    const figure = { resources: { value: "resource_usage.short.ram 1.0 GB", level: "within" } };
    assert.deepEqual(sentToHexagram(), [figure]);
    assert.deepEqual(logged.mock.calls.map(([message]) => message), ["What the app uses could not be sent to the hexagram"]);
    await wait(RESOURCE_POLL_MS - 1);
    assert.equal(sentToHexagram().length, 1);
    await wait(1);
    assert.deepEqual(sentToHexagram(), [figure, figure]);
    assert.equal(logged.mock.calls.length, 1, "once for the figure, not on every try");
    // Taken: it is not sent again, drawn again or not.
    s.state.refuse = false;
    await wait(RESOURCE_POLL_MS);
    assert.equal(sentToHexagram().length, 3);
    await wait(RESOURCE_POLL_MS * 3);
    await s.render();
    assert.equal(sentToHexagram().length, 3);
    // The none of a hexagram turned off is sent again too: the shell would keep the old figure and
    // its colour for the hexagram's next start.
    s.state.refuse = true;
    s.state.hexagram = false;
    await s.render();
    await wait(RESOURCE_POLL_MS);
    s.state.refuse = false;
    await wait(RESOURCE_POLL_MS);
    await wait(RESOURCE_POLL_MS * 3);
    assert.deepEqual(sentToHexagram().slice(3), [{ resources: null }, { resources: null }, { resources: null }]);
    // A figure that changes stops the tries of the one before: only the new one is sent.
    s.state.refuse = true;
    s.state.hexagram = true;
    await s.render();
    s.state.usage = { ...reading, level: "over_line" };
    await s.render();
    s.state.refuse = false;
    await wait(RESOURCE_POLL_MS * 3);
    const over = { resources: { ...figure.resources, level: "over_line" } };
    assert.deepEqual(sentToHexagram().slice(6), [figure, over, over]);
    // The readout goes on.
    assert.equal(s.after(RESOURCE_POLL_MS), 1);
});

test("a figure that comes in sight while one is on its way is sent once that one ends, back to the one the shell held as well", async context => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    context.onTestFinished(() => logged.mockRestore());
    const s = await controller(context);
    const sentToHexagram = () => s.invoked.filter(([command]) => command === "companion_publish_resources").map(([, args]) => args);
    const answer = async (how: "take" | "refuse") => { s.unanswered.shift()?.[how](); await flush(); };
    const within = { resources: { value: "resource_usage.short.ram 1.0 GB", level: "within" } };
    const over = { resources: { ...within.resources, level: "over_line" } };
    const full = { resources: { ...within.resources, level: "nearly_full" } };
    s.state.usage = reading;
    s.state.hexagram = true;
    await s.render();
    assert.deepEqual(sentToHexagram(), [within]);
    // The shell holds "within". "Over the line" is on its way when the level goes back to "within":
    // nothing more goes yet, one send at a time.
    s.state.slow = true;
    s.state.usage = { ...reading, level: "over_line" };
    await s.render();
    s.state.usage = reading;
    await s.render();
    assert.deepEqual(sentToHexagram(), [within, over]);
    // Once the shell takes "over the line", "within" goes again, as that is what the window shows.
    await answer("take");
    assert.deepEqual(sentToHexagram(), [within, over, within]);
    await answer("take");
    await s.render();
    vi.advanceTimersByTime(RESOURCE_POLL_MS * 3);
    await flush();
    assert.equal(sentToHexagram().length, 3, "held, it is not sent again");
    // A send the shell refuses gives way at once to a figure that came in sight meanwhile, without
    // waiting the 2 s.
    s.state.usage = { ...reading, level: "over_line" };
    await s.render();
    s.state.usage = { ...reading, level: "nearly_full" };
    await s.render();
    assert.deepEqual(sentToHexagram().slice(3), [over]);
    await answer("refuse");
    assert.deepEqual(sentToHexagram().slice(3), [over, full]);
    await answer("take");
    vi.advanceTimersByTime(RESOURCE_POLL_MS * 3);
    await flush();
    assert.deepEqual(sentToHexagram().slice(3), [over, full]);
    assert.equal(logged.mock.calls.length, 1);
    // Closed while a send is on its way: nothing more is sent, taken or refused.
    s.state.usage = reading;
    await s.render();
    s.state.usage = { ...reading, level: "over_line" };
    await s.render();
    s.unmount();
    await answer("refuse");
    vi.advanceTimersByTime(RESOURCE_POLL_MS * 3);
    await flush();
    assert.deepEqual(sentToHexagram().slice(5), [within]);
});
