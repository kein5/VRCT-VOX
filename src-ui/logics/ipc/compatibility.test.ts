import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import { SETTINGS_PAGE_GROUPS, SETTINGS_PAGES } from "../catalog/settingsPages.ts";
import { VR_PANEL_RELAY_PATHS } from "../common/vrPanelWire.ts";
import { USAGE_PRESETS } from "../configs/usagePresets.ts";
import { ctranslate2_weight_type_status as weights } from "../ui_configs.ts";

// These reviewed fixtures also run against CPUI without the browser or its sources.
test("the browser agrees with the shared settings, VR, translation and error contracts", () => {
    const source = (name: string) => readFileSync(new URL(`../errors/${name}.ts`, import.meta.url), "utf8");
    const notices = [...source("errorText").matchAll(/^\s*([A-Z0-9_]+): "([^"]+\.[^"]+)",\s*$/gm)]
        .map(([, code, key]) => `${code} ${key}`).sort();
    const handled = [...new Set([...source("backendErrorRoutes").matchAll(/case "([A-Z0-9_]+)"/g)].map(match => match[1]))].sort();
    const contract = {
        groups: SETTINGS_PAGE_GROUPS,
        pages: SETTINGS_PAGES.map(page => [page.id, page.group, page.always, "tucked" in page && page.tucked, "feature" in page ? page.feature : null]),
        presets: Object.fromEntries(USAGE_PRESETS.map(({ id, tabs }) => [id, tabs])),
        relay: [...VR_PANEL_RELAY_PATHS].sort(),
        weights: weights.map(({ id, name, license, is_default }) => ({ id, name, license, is_default })),
        handled,
    };
    assert.deepEqual(JSON.parse(readFileSync(new URL("../../../tests/contracts/ui.json", import.meta.url), "utf8")), contract);
    assert.equal(readFileSync(new URL("../../../tests/contracts/notices.txt", import.meta.url), "utf8"), notices.join("\n") + "\n");
});
