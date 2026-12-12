import { expect, test } from "./fixtures";
import type { Page } from "@playwright/test";

// #1096: setting controls of every kind (switches, standalone icon buttons, inputs,
// compact selects, color inputs, sliders, radios, hotkeys, and FormRow/form action
// buttons) align their right edge on one vertical column at the row's right end across every
// settings page, and selects stay compact rather than stretching across the whole column. The
// settings rows' select fields are the kit's Select, a native <select>, as the forms' are (D-14).
test.use({
    viewport: { width: 1280, height: 800 },
    settings: {
        OVERLAY_VR_PANEL: true,
        // The hexagram's edge and monitor rows show while it is on (#355).
        TRAY_COMPANION_HEXAGRAM: true,
    },
});

interface RowControlMeasurement {
    label: string;
    kind: string;
    inFold: boolean;
    width: number;
    right: number;
    expectedRight: number;
}

const measureRowControls = (page: Page): Promise<RowControlMeasurement[]> =>
    page.evaluate(() => {
        const scroller = [...document.querySelectorAll("div")].find(element => {
            const style = getComputedStyle(element);
            return (style.overflowY === "auto" || style.overflowY === "scroll") && element.getBoundingClientRect().width > 400;
        });
        if (!scroller) return [];

        // The row's content edge: where its control ends, inside the padding and frame a row that
        // is a group of its own has (#1233).
        const rowRightOf = (row: Element) => {
            const style = getComputedStyle(row);
            return Math.round(row.getBoundingClientRect().right - parseFloat(style.paddingRight) - parseFloat(style.borderRightWidth));
        };

        const results: RowControlMeasurement[] = [];
        const isVisible = (element: Element) =>
            element.checkVisibility() && !element.closest("details:not([open]), dialog, [role=tooltip], [inert], nav");

        const rightmostOf = (elements: HTMLElement[]) =>
            elements.reduce<HTMLElement | null>(
                (best, current) => (!best || current.getBoundingClientRect().right > best.getBoundingClientRect().right ? current : best),
                null,
            );

        // Setting rows built with Templates, SharedItems, or FormRow all carry data-hint-row.
        for (const row of scroller.querySelectorAll<HTMLElement>("[data-hint-row]")) {
            if (!isVisible(row)) continue;
            // Label-only or control-only helper rows (e.g. WordFilter / MessageFormat) span full width.
            if (row.children.length < 2) continue;
            const controlCell = row.children[1];
            if (!(controlCell instanceof HTMLElement) || !isVisible(controlCell)) continue;
            // The VR overlay's 2D position/rotation diagram is centred by design (DESIGN.md).
            if (controlCell.querySelector('[role="slider"][aria-orientation="vertical"]')) continue;

            const label = (row.getAttribute("data-setting-label")
                ?? row.children[0]?.textContent
                ?? "").trim().replace(/\s+/g, " ").slice(0, 48);

            // Pick the rightmost primary visual edge in the field column.
            // The settings' on/off control is the kit's switch (K-02); one with its name beside it is not alone in its cell.
            const switchVisual = controlCell.querySelector<HTMLElement>('[data-slot="switch"]');
            const entryBox = controlCell.querySelector<HTMLElement>('[data-slot="input"]')?.parentElement;
            const select = controlCell.querySelector<HTMLElement>("select");
            const sliderTrack = controlCell.querySelector<HTMLElement>('[role="slider"]')?.parentElement
                ?? controlCell.querySelector<HTMLElement>('input[type="range"]');
            const radios = [...controlCell.querySelectorAll<HTMLElement>('input[type="radio"]')].filter(isVisible);
            const formInput = controlCell.querySelector<HTMLElement>('input:not([type="checkbox"]):not([type="radio"]):not([type="range"])');
            const buttons = [...controlCell.querySelectorAll<HTMLElement>("button")].filter(isVisible);
            const rightmostButton = rightmostOf(buttons);

            let target: HTMLElement | null = null;
            let kind = "";
            if (switchVisual && isVisible(switchVisual) && (switchVisual.closest("label")?.textContent ?? "").trim() === "") {
                target = switchVisual;
                kind = "switch";
            } else if (entryBox && isVisible(entryBox) && rightmostButton) {
                // ColorEntryWithSaveButton (input + swatch) or HotkeysEntry (input + delete button).
                target = rightmostButton;
                kind = entryBox.getBoundingClientRect().width < 220 ? "color" : "hotkey";
            } else if (entryBox && isVisible(entryBox)) {
                target = entryBox;
                kind = "entry";
            } else if (select && isVisible(select)) {
                target = select;
                kind = "select";
            } else if (sliderTrack && isVisible(sliderTrack)) {
                target = sliderTrack;
                kind = "slider";
            } else if (radios.length > 0) {
                const radioBoxes = radios.map(input => input.closest<HTMLElement>("label")).filter((el): el is HTMLElement => Boolean(el && isVisible(el)));
                // DownloadModels puts a download button to the right of each radio label.
                target = rightmostOf([...radioBoxes, ...buttons]) ?? controlCell;
                kind = "radio";
            } else if (formInput && isVisible(formInput)) {
                target = formInput;
                kind = "input";
            } else if (rightmostButton) {
                // ConnectionCheckButton renders an EnvReadout box (status + padded button) whose
                // outer frame sits flush at the row's right end.
                target = controlCell.querySelector('[role="status"]') ? controlCell : rightmostButton;
                kind = (rightmostButton.textContent ?? "").trim() === "" ? "icon-button" : "button";
            }
            if (!target) continue;

            const rect = target.getBoundingClientRect();
            results.push({
                label,
                kind,
                inFold: Boolean(row.closest("details")),
                width: Math.round(rect.width),
                right: Math.round(rect.right),
                expectedRight: rowRightOf(row),
            });
        }

        // Plain <label> rows in voice forms (e.g. pitch, index rate) share the same two-column grid.
        for (const labelElement of scroller.querySelectorAll<HTMLLabelElement>("fieldset > label")) {
            if (!isVisible(labelElement)) continue;
            const input = labelElement.querySelector<HTMLElement>('input:not([type="checkbox"]):not([type="radio"]):not([type="range"]), select');
            if (!input || !isVisible(input)) continue;
            const label = (labelElement.textContent ?? "").trim().replace(/\s+/g, " ").slice(0, 48);
            const rect = input.getBoundingClientRect();
            results.push({
                label,
                kind: input.tagName.toLowerCase(),
                inFold: Boolean(labelElement.closest("details")),
                width: Math.round(rect.width),
                right: Math.round(rect.right),
                expectedRight: rowRightOf(labelElement),
            });
        }

        return results;
    });

test("settings controls of every kind share one right edge and keep selects compact across every settings page", async ({ app }) => {
    const assertPageRightAligned = (pageName: string, items: RowControlMeasurement[], minCount: number) => {
        expect(items.length, `${pageName}: measured rows`).toBeGreaterThanOrEqual(minCount);
        const topLevel = items.filter(item => !item.inFold);
        const pageRight = (topLevel[0] ?? items[0]).expectedRight;
        for (const item of items) {
            expect.soft(Math.abs(item.right - item.expectedRight), `${pageName} "${item.label}" (${item.kind}): right=${item.right}, expected ${item.expectedRight}`).toBeLessThanOrEqual(2);
            if (!item.inFold) {
                expect.soft(Math.abs(item.right - pageRight), `${pageName} "${item.label}" (${item.kind}): right=${item.right}, page right=${pageRight}`).toBeLessThanOrEqual(2);
            }
            if (item.kind === "select") {
                expect.soft(item.width, `${pageName} "${item.label}" (${item.kind}): width=${item.width} should stay compact (<= 325px)`).toBeLessThanOrEqual(325);
            }
        }
        return pageRight;
    };

    // Sweep every settings page in the sidebar (including rows inside folds) so no control kind is missed.
    await app.openSettings("Advanced");
    const rows: Record<string, string> = {
        Translation: "Engine used for translation",
        "Speech recognition": "Transcription engine used for speech recognition",
        VRChat: "Send message to VRChat",
        "Captions and VR": "Show captions (single line)",
        "Talk AI": "Where the answer plays",
        "Text to speech": "Output device",
        "Voice changer": "Direct voice conversion",
        "Chat reading": "Source language",
        Device: "Microphone device",
        Appearance: "UI language",
        Hotkeys: "Stop speech",
        Advanced: "Auto save message logs",
        Experimental: "Saved phrases",
    };
    const measure = async (name: string) => {
        const expected = rows[name];
        expect(expected, `Missing representative row for ${name}`).toBeTruthy();
        let items: RowControlMeasurement[] = [];
        await expect.poll(async () => {
            items = await measureRowControls(app.page);
            return items.map(item => item.label);
        }, { message: name }).toContain(expected);
        return items;
    };
    const tabs = app.page.locator("nav button");
    const tabCount = await tabs.count();
    expect((await tabs.allInnerTexts()).map(name => name.trim()).sort()).toEqual([...Object.keys(rows), "Updater", "About ASTAROT"].sort());

    const seenKinds = new Set<string>();
    for (let i = 0; i < tabCount; i++) {
        const name = (await tabs.nth(i).innerText()).trim();
        await tabs.nth(i).click();
        if (name === "About ASTAROT" || name === "Updater") {
            const text = name === "Updater" ? /This build does not use in-app updates/ : /^In-app VOICEVOX uses VOICEVOX CORE/;
            await expect(app.page.getByText(text).first()).toBeVisible();
            continue;
        }
        await app.page.evaluate(() => {
            for (const fold of document.querySelectorAll<HTMLDetailsElement>("details:not([data-asks-on-open])")) {
                fold.open = true;
            }
        });
        const items = await measure(name);
        for (const item of items) seenKinds.add(item.kind);
        assertPageRightAligned(name, items, 1);
    }

    for (const requiredKind of ["switch", "icon-button", "entry", "color", "select", "radio", "slider", "hotkey", "button"]) {
        expect(seenKinds.has(requiredKind), `Measured at least one right-aligned ${requiredKind} across settings pages`).toBe(true);
    }

    // Advanced: check all expected kinds are present together on one page.
    await app.page.getByRole("button", { name: "Advanced", exact: true }).click();
    const advancedItems = await measure("Advanced");
    assertPageRightAligned("Advanced", advancedItems, 20);
    for (const requiredKind of ["switch", "icon-button", "entry", "color", "select"]) {
        expect(advancedItems.some(item => item.kind === requiredKind), `Advanced includes right-aligned ${requiredKind}`).toBe(true);
    }

    // Voice changer (RVC): FormRow buttons (audio route, RVC switch), numeric inputs,
    // compact input select + refresh button, Start/Stop buttons, and the disabled-start reason share one right edge.
    await app.page.getByRole("button", { name: "Voice changer (RVC)", exact: true }).click();
    // The paths of one's own files are folded after the downloads (#1266 ★5): opened, so their
    // fields are measured too.
    await app.page.locator('details[data-own-model="rvc"]').evaluate(node => { (node as HTMLDetailsElement).open = true; });
    const rvcRight = assertPageRightAligned("RVC", await measureRowControls(app.page), 6);
    const stopButtonRight = await app.page.getByRole("button", { name: "Stop input forwarding" }).evaluate(el => Math.round(el.getBoundingClientRect().right));
    expect(Math.abs(stopButtonRight - rvcRight), `RVC Stop button right=${stopButtonRight}, expected ${rvcRight}`).toBeLessThanOrEqual(2);
    const refreshButtonRight = await app.page.getByRole("button", { name: "Refresh inputs" }).evaluate(el => Math.round(el.getBoundingClientRect().right));
    expect(Math.abs(refreshButtonRight - rvcRight), `RVC Refresh inputs button right=${refreshButtonRight}, expected ${rvcRight}`).toBeLessThanOrEqual(2);
    // The monitor is changed on the TTS page: the conversion's row is the first of the page's
    // 「詳細設定」, before input forwarding's own, and both end at the fold's right edge (#1230).
    await app.page.evaluate(() => {
        for (const fold of document.querySelectorAll<HTMLDetailsElement>("details[data-advanced]")) fold.open = true;
    });
    const monitorRights = await app.page.locator('details[data-advanced] [data-page-pointer="tts"]')
        .evaluateAll(buttons => buttons.map(button => Math.round(button.getBoundingClientRect().right)));
    expect(monitorRights.length, "the conversion's and the forwarding's monitor rows").toBe(2);
    expect(Math.abs(monitorRights[0] - monitorRights[1]), `RVC Monitor link buttons right=${monitorRights.join(", ")}`).toBeLessThanOrEqual(2);
    expect(monitorRights[0], "inside the fold, not past the page's right edge").toBeLessThanOrEqual(rvcRight);

    // Device: Auto select switches and compact selects align flush at the row's right end.
    await app.page.getByRole("button", { name: "Device", exact: true }).click();
    await measure("Device");
    const deviceRows = await app.page.locator('[data-setting-id="mic_host_device"], [data-setting-id="speaker_device"]').evaluateAll(rows =>
        rows.map(row => {
            const label = row.querySelector<HTMLElement>('[data-slot="switch"]')?.closest<HTMLElement>("label");
            const dropdown = row.querySelector<HTMLElement>("select");
            const rect = row.getBoundingClientRect();
            const dropdownRect = dropdown?.getBoundingClientRect();
            return {
                autoSelectRight: label ? Math.round(label.getBoundingClientRect().right) : -1,
                dropdownRight: dropdownRect ? Math.round(dropdownRect.right) : -1,
                dropdownWidth: dropdownRect ? Math.round(dropdownRect.width) : -1,
                expectedRight: Math.round(rect.right),
            };
        }),
    );
    expect(deviceRows.length).toBe(2);
    for (const { autoSelectRight, dropdownRight, dropdownWidth, expectedRight } of deviceRows) {
        expect(Math.abs(autoSelectRight - expectedRight), `Device auto-select right=${autoSelectRight}, expected ${expectedRight}`).toBeLessThanOrEqual(2);
        expect(Math.abs(dropdownRight - expectedRight), `Device dropdown right=${dropdownRight}, expected ${expectedRight}`).toBeLessThanOrEqual(2);
        expect(dropdownWidth, `Device dropdown width=${dropdownWidth} should stay compact (<= 325px)`).toBeLessThanOrEqual(325);
    }
});
