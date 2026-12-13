// The VR panel's route window (#1077) at its real size (the popup region of
// tests/contracts/vr_layout.json), in its tallest state: every route says a state under its name,
// and ?locked=1 adds the line the settings page shows. For its layout (vrRoutesWindow.spec.ts).
import { getDefaultStore } from "jotai";
import type { Atom, WritableAtom } from "jotai";
import { createRoot } from "react-dom/client";
import i18n from "../../../locales/config";
import { Atom_IsOpenedConfigPage, Atom_VrRoutes, dynamicStoreAtoms } from "../../../src-ui/logics/store";
import { INITIAL_VR_ROUTES, ROUTE_IDS } from "../../../src-ui/logics/routes/routeSwitches";
import "../../../src-ui/views/app/_index_css/root.css";
import { VrRoutesWindow } from "../../../src-ui/views/vr/VrRoutesWindow";
import layout from "../../../tests/contracts/vr_layout.json";

const query = new URLSearchParams(location.search);
void i18n.changeLanguage(query.get("lang") || "ja");
const atoms = getDefaultStore();
type Writable = WritableAtom<any, [any], void>;
for (const atom of Object.values(dynamicStoreAtoms)) {
    atoms.set(atom as Writable, { ...(atoms.get(atom as Atom<object>) as object), state: "ok" });
}
// Every route says a state under its name: the tallest rows.
const routes = Object.fromEntries(ROUTE_IDS.map(id => [id, INITIAL_VR_ROUTES.routes[id].block === "unavailable"
    ? INITIAL_VR_ROUTES.routes[id] : { on: false, translate: false, pending: false, block: "needs_setup" }]));
atoms.set(Atom_VrRoutes as unknown as Writable, { state: "ok", data: { ...INITIAL_VR_ROUTES, routes, running: true, volumes: { tts: 200, rvc: 100 } } });
atoms.set(Atom_IsOpenedConfigPage as unknown as Writable, { state: "ok", data: query.get("locked") === "1" });
const [, , width, height] = layout.regions.popup;

const root = document.getElementById("root");
if (root) {
    createRoot(root).render(
        <div style={{ width, height, background: "var(--dark_1000_color)", display: "flex" }}>
            <VrRoutesWindow onOpen={() => {}} onClose={() => {}} />
        </div>,
    );
}
