import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// The IPC reference (docs/spec/reference/ipc-endpoints.md), which tools/spec_catalog.py writes from
// the core's routes and the UI's, and CI keeps current: the requests, the notices the core sends,
// and the routes only the UI defines. The sections are read from the English version, which comes
// first; the Japanese version after it repeats the same tables.
const reference = readFileSync(new URL("../../../docs/spec/reference/ipc-endpoints.md", import.meta.url), "utf8");
const section = (title: string) => {
    const start = reference.indexOf(`## ${title}`);
    assert.ok(start >= 0, title);
    // Up to the next section, or the Japanese version's title after the last one.
    const next = /\n#{1,2} /g;
    next.lastIndex = start + 1;
    const end = next.exec(reference)?.index;
    return reference.slice(start, end);
};
const endpoints = (text: string, pattern: RegExp) => new Set([...text.matchAll(pattern)].map(match => match[1]));
export const requests = endpoints(section("Requests"), /^\| `(\/[^`]+)`/gm);
export const notices = endpoints(section("Notifications"), /^\| `[^`]+` \| `(\/[^`]+)`/gm);
export const uiOnly = endpoints(section("Routes only in the UI"), /^- `(\/[^`]+)`/gm);

// The UI's receiver of each request and notice, as the reference names it: the hook and its
// function ("useVoice.updateStatus"), RECEIVE_ONLY for a route that takes the answer and does
// nothing with it, or NONE for no route. tools/spec_catalog.py writes it from the UI's route manifest
// (tests/contracts/route_manifest.json), which routeManifest.test.ts checks against the running routes.
export const RECEIVE_ONLY = "(receive only)", NONE = "—";
export const receivers = new Map<string, string>([
    ...section("Requests").matchAll(/^\| `(\/[^`]+)` \| [^|]* \| [^|]* \| ([^|]*?) \|/gm),
    ...section("Notifications").matchAll(/^\| `[^`]+` \| `(\/[^`]+)` \| ([^|]*?) \|/gm),
].map(([, endpoint, receiver]): [string, string] => [endpoint, receiver]));
