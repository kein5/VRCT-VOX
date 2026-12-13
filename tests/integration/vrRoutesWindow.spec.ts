// The VR panel's route window (#1077) fits the VR page's popup region (tests/contracts/vr_layout.json)
// without scrolling, also in its tallest state: every route says a state under its name, the
// settings page's line is shown, and the output volumes (#1837) are under what the user receives.
// The page draws it from sample state (app/vrRoutes.tsx); nothing comes from the core.
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const LAYOUT = JSON.parse(readFileSync(path.join(ROOT, "tests/contracts/vr_layout.json"), "utf8"));
const [, , WIDTH, HEIGHT] = LAYOUT.regions.popup as number[];
const VOLUME = { ja: "音量", en: "Volume" };

for (const lang of ["ja", "en"] as const) {
    for (const locked of [false, true]) {
        test(`the VR route window fits its place with the volumes (${lang}${locked ? ", settings open" : ""})`, async ({ page }) => {
            const errors: string[] = [];
            page.on("pageerror", error => errors.push(String(error)));
            await page.setViewportSize({ width: WIDTH, height: HEIGHT });
            await page.goto(`/vr-routes.html?lang=${lang}${locked ? "&locked=1" : ""}`);
            const volumes = page.getByRole("region", { name: VOLUME[lang] });
            await expect(volumes.getByRole("button")).toHaveCount(6);
            const sizes = await page.evaluate(() => {
                const panel = document.querySelector("#root > div");
                if (!panel) return null;
                const bounds = panel.getBoundingClientRect();
                const outside = [...panel.querySelectorAll("button")].filter(button => {
                    const box = button.getBoundingClientRect();
                    return box.bottom > bounds.bottom + 0.5 || box.right > bounds.right + 0.5 || box.top < bounds.top - 0.5 || box.left < bounds.left - 0.5;
                }).map(button => button.getAttribute("aria-label") ?? button.textContent);
                // Any part of the window that would scroll, or whose text is cut.
                const overflowing = [...panel.querySelectorAll("*")].filter(element => {
                    const style = getComputedStyle(element);
                    return (element.scrollHeight > element.clientHeight + 1 && style.overflowY !== "visible")
                        || (element.scrollWidth > element.clientWidth + 1 && style.overflowX !== "visible" && style.textOverflow !== "ellipsis");
                }).map(element => element.className || element.tagName);
                // The volume buttons, each at least the laser's 56px.
                const steps = [...panel.querySelectorAll("[data-volume] button")].map(button => button.getBoundingClientRect().height);
                return { outside, overflowing, steps };
            });
            if (!sizes) throw new Error("The window is missing");
            expect(sizes.outside, "every control is inside the popup region").toEqual([]);
            expect(sizes.overflowing, "nothing scrolls or is cut").toEqual([]);
            expect(Math.min(...sizes.steps)).toBeGreaterThanOrEqual(56);
            expect(errors).toEqual([]);
        });
    }
}
