import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useI18n } from "@useI18n";
import { sessionRegistry } from "@store";
import { useIsBackendReady } from "@logics_common";
import { useAdvancedSettings, useTrayCompanion, useVr } from "@logics_configs";
import { sendCommand } from "../../../logics/common/ipcClient.ts";
import { useTauriListener } from "../../../logics/common/useTauriListener.ts";
import { useResourceUsage } from "../../../logics/resources/useResourceUsage.ts";
import { companionResources, RESOURCE_POLL_MS, resourcePollEvery } from "../../../logics/resources/resourceUsage.ts";
import type { CompanionResources } from "../../../logics/companion/bridge.ts";

// Whether the page says it is in sight: not hidden. WebKitGTK hides the page of a window put away
// in the tray, and of a window minimized under X11, but not of one minimized under native Wayland;
// WebView2 never does, minimized or put away. Outside a browser (the tests) it is.
const pageInSight = () => typeof document === "undefined" || document.visibilityState !== "hidden";

// What the shell says of the main window: in sight while it is shown and not minimized
// (src-tauri/src/main_window_sight.rs). It answers main_window_in_sight when the page starts, and
// sends MAIN_WINDOW_SIGHT each time that changes.
const MAIN_WINDOW_SIGHT = "main-window-sight";

// What the app uses of the PC now (#1924) is read only while something shows it: every 2 s while
// the main window is in sight (the readout at the foot of its rail) or the VR panel is on (its
// window), every 5 s while only the hexagram is (the hexagram shows one figure, and its window is
// out only while the pointer is near). The hexagram counts only on a desktop where it can come out
// (decision set 328): its switch can be on under native Wayland, where it never does (#1503). The
// core reads at most once every 1.5 s, whoever asks, and nothing while nobody does. While the
// hexagram counts, it is sent its figure and level each time they change, and again until the
// shell takes them. What turning each switch on would add
// (#1925) is read with it every 2 s, only while the main window is in sight: its switches show it,
// so it is there when a pointer or the focus reaches one. The core works it out from the settings
// and the sizes it read once, without measuring anything.
//
// The main window is in sight while the shell says its window is shown and not minimized, and its
// page is not hidden (decision set 311): WebView2 keeps the page visible while the window is put
// away in the tray or minimized, so the page alone kept reading every 2 s there. Until the shell
// answers, and where there is no shell (a browser), the window counts as in sight, as before. Under
// native Wayland neither the shell nor the page learns that the window is minimized, so a minimized
// main window there stays in sight and goes on reading every 2 s (decision set 328).
export const ResourceUsageController = () => {
    const { t } = useI18n();
    const { currentIsBackendReady } = useIsBackendReady();
    const { currentIsEnabledOverlayVrPanel } = useVr();
    const { currentTrayCompanionHexagram } = useTrayCompanion();
    // Read both lines again as soon as the saved reserve changes, even between polls.
    const { currentResourceBudgetDeductionGib } = useAdvancedSettings();
    const reserve = currentResourceBudgetDeductionGib.data;
    const { currentResourceUsage } = useResourceUsage();
    const [pageShown, setPageShown] = useState(pageInSight);
    useEffect(() => {
        if (typeof document === "undefined") return undefined;
        const page = document;
        const follow = () => setPageShown(pageInSight());
        page.addEventListener("visibilitychange", follow);
        return () => page.removeEventListener("visibilitychange", follow);
    }, []);
    // Whether the hexagram can come out on this desktop (companion_hexagram_supported, #1503), asked
    // once. Until the shell answers, and where there is no shell to ask (a browser), it can, as before.
    // The answer never changes while the app runs, so one that comes after the window has gone (or
    // twice, as StrictMode sets the effect up again in development) changes nothing.
    const [hexagramCanComeOut, setHexagramCanComeOut] = useState(true);
    useEffect(() => {
        invoke<boolean>("companion_hexagram_supported").then(supported => { if (supported === false) setHexagramCanComeOut(false); }, () => {});
    }, []);
    const [windowShown, setWindowShown] = useState(true);
    // Whether the shell has sent a change: the answer to the page's question may have left before
    // it, so it then says nothing newer.
    const told = useRef(false);
    useTauriListener<boolean>(MAIN_WINDOW_SIGHT, event => {
        told.current = true;
        setWindowShown(event.payload !== false);
    }, {
        // Asked once the listener is in place, so no change is missed between the two.
        onReady: () => {
            invoke<boolean>("main_window_in_sight").then(inSight => { if (!told.current) setWindowShown(inSight !== false); }, () => {});
        },
        // Outside the app there is no shell to listen to: the window stays in sight.
        onError: () => {},
    });
    const shown = windowShown && pageShown;
    const ready = currentIsBackendReady.data === true;
    const hexagram = currentTrayCompanionHexagram?.data === true && hexagramCanComeOut;
    const every = resourcePollEvery({ mainWindow: shown, vrPanel: currentIsEnabledOverlayVrPanel.data === true, hexagram });

    useEffect(() => {
        if (!ready || every === null) return undefined;
        const read = () => { if (!sessionRegistry.backend_stopped) void sendCommand("/get/data/resource_usage"); };
        read();
        const timer = setInterval(read, every);
        return () => clearInterval(timer);
    }, [ready, every, reserve]);

    useEffect(() => {
        if (!ready || !shown) return undefined;
        const read = () => { if (!sessionRegistry.backend_stopped) void sendCommand("/get/data/resource_forecast"); };
        read();
        const timer = setInterval(read, RESOURCE_POLL_MS);
        return () => clearInterval(timer);
    }, [ready, shown, reserve]);

    // The hexagram's figure and level while it counts, and none once it is off: nothing is sent while
    // it has never counted (a browser has no shell to send to, native Wayland no hexagram to show it). The shell keeps the last figure it
    // took, and the hexagram shows that one, so the figure in sight is sent until the shell holds it
    // (hexagramSend): one send at a time, and a figure the shell did not take again every 2 s,
    // however long the readings stay as they are.
    const glance = hexagram ? companionResources(currentResourceUsage.data, t) : null;
    const key = JSON.stringify(glance);
    const outbox = useRef<HexagramOutbox>({ held: JSON.stringify(null), wanted: { key, resources: glance }, sending: false,
        retry: undefined, logged: null, stopped: false });
    // First, so that the figure's effect below finds the page open when React sets both up again
    // (StrictMode does in development).
    useEffect(() => {
        const box = outbox.current;
        box.stopped = false;
        return () => {
            box.stopped = true;
            clearTimeout(box.retry);
            box.retry = undefined;
        };
    }, []);
    // biome-ignore lint/correctness/useExhaustiveDependencies: key says the figure or the level changed; glance is a new object on every render.
    useEffect(() => {
        const box = outbox.current;
        box.wanted = { key, resources: glance };
        // A try waiting for its 2 s gives way to the figure now in sight.
        clearTimeout(box.retry);
        box.retry = undefined;
        hexagramSend(box);
    }, [key]);

    return null;
};

// What the main window sends the shell for the hexagram: the figure the shell holds, as its key
// (none until this page sends one), the figure in sight, whether a send is on its way, the try that
// waits for its 2 s, the figure whose failure was logged last, and whether the window is gone.
interface HexagramOutbox {
    held: string;
    wanted: { key: string; resources: CompanionResources | null };
    sending: boolean;
    retry: ReturnType<typeof setTimeout> | undefined;
    logged: string | null;
    stopped: boolean;
}

// Sends the figure in sight unless the shell holds it or a send is on its way. A send that ends
// looks again: the figure in sight may have changed meanwhile, back to the one the shell held
// before as well, so the shell always ends with the figure in sight. A figure the shell refused is
// tried again after 2 s, or at once when another came in sight meanwhile, and logged once, not on
// every try.
const hexagramSend = (box: HexagramOutbox) => {
    if (box.stopped || box.sending || box.wanted.key === box.held) return;
    const { key, resources } = box.wanted;
    box.sending = true;
    invoke("companion_publish_resources", { resources }).then(() => {
        box.sending = false;
        box.held = key;
        box.logged = null;
        hexagramSend(box);
    }, error => {
        box.sending = false;
        if (box.logged !== key) console.error("What the app uses could not be sent to the hexagram", error);
        box.logged = key;
        if (box.stopped) return;
        if (box.wanted.key !== key) hexagramSend(box);
        else box.retry = setTimeout(() => { box.retry = undefined; hexagramSend(box); }, RESOURCE_POLL_MS);
    });
};
