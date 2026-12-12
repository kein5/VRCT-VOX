// The files of a model on the PC are checked only when the user presses "Verify files" on its card
// (#517). A model counts as on the PC when its file has the catalog's size (native/ops `present`),
// so a file of that size whose bytes differ, as a file damaged in place would, shows as downloaded.
// Its check through the core hashes it, says the files do not match, leaves the file as it is and
// offers the download's review, which starts nothing before the consent. The VAD model is the
// catalog's smallest speech file, so the check is quick.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, test } from "./fixtures";

test("a model file damaged without its size changing is found by its card's check, which offers the download again", async ({ app }) => {
    const page = app.page;
    await app.openSettings("Speech recognition (ASR)");
    const card = page.locator('section[aria-labelledby="model-catalog-vad"] [data-model-download]').first();
    await app.unfold(card);
    await expect(card).toHaveAttribute("data-status", "not_downloaded");
    const name = (await card.getAttribute("aria-label")) ?? "";
    // Not on the PC: there is nothing to check.
    await expect(card.getByRole("button", { name: /^Verify files/ })).toHaveCount(0);

    // Where the download would put the file, and its size: the review's breakdown says both.
    await card.getByRole("button", { name: /^Review download \(/ }).click();
    const review = page.getByRole("dialog", { name: "Model download and terms" });
    await review.locator("summary").filter({ hasText: /Breakdown/ }).click();
    const folder = (await review.locator("code").first().textContent()) ?? "";
    const [, file, bytes] = /^(.+?) · ([\d,]+) bytes/.exec((await review.locator("ul li").first().textContent()) ?? "") ?? [];
    await review.getByRole("button", { name: "Back", exact: true }).click();
    expect(name && folder && file && bytes, "the card is named, and the review names the file, its size and its folder").toBeTruthy();
    const damaged = Buffer.alloc(Number(bytes.replaceAll(",", "")), 7);
    const model = path.join(folder, file);
    mkdirSync(folder, { recursive: true });
    writeFileSync(model, damaged);

    await app.restart();
    await app.openSettings("Speech recognition (ASR)");
    const onPc = page.locator(`[data-model-download][aria-label="${name}"]`);
    await app.unfold(onPc);
    await expect(onPc).toHaveAttribute("data-status", "downloaded");
    // The check is named with the model, and what it does is its description.
    const verify = onPc.getByRole("button", { name: `Verify files (${name})`, exact: true });
    await expect(verify).toHaveAccessibleDescription(/compares it with its checksum in the catalog/);
    await verify.click();
    await expect(onPc.getByText("The files did not pass the check.", { exact: true })).toBeVisible({ timeout: 15_000 });
    await expect(onPc.getByRole("alert")).toHaveText(
        "This model's files on your PC do not match the catalog. They may be damaged. Review the download to get them again.");
    // A standalone verification reports damage but leaves the file and its downloaded status intact.
    expect(readFileSync(model).equals(damaged)).toBe(true);
    await expect(onPc).toHaveAttribute("data-status", "downloaded");

    // Getting it again is the download's review, with the consent: Back starts nothing.
    await onPc.getByRole("button", { name: `Review download (${name})`, exact: true }).click();
    await expect(review).toBeVisible();
    await review.getByRole("button", { name: "Back", exact: true }).click();
    await expect(review).toBeHidden();
    await expect(onPc.getByRole("progressbar")).toHaveCount(0);
    expect(readFileSync(model).equals(damaged)).toBe(true);
});
