// Scans the Rust source of the CPUI crates (native/ui and the crates it draws with) for the same
// two things source.mjs finds in the Tauri UI:
//  - text shown to the user that is written straight into the code instead of coming from
//    the locales through astarot-i18n (`tr!(keys::...)`);
//  - translation keys named as strings ("a.b.c", as Key::find takes them) that the reference
//    locale does not define. Keys named as constants (keys::a::b::C) are checked by the compiler.
//
// What counts as text shown to the user:
//  - any string literal with Japanese in it (kana or kanji), wherever it stands. The CPUI screens
//    were first written in Japanese, so this catches the text that is there (kind "rust-text");
//  - any other string literal handed to a call that shows its argument, such as ui.button("Save")
//    or setting_row(ui, theme, "Label", Some("Description"), ...), also through format!(), Some()
//    and the branches of an if or a match (kind "rust-call:<name>"). UI_CALLS lists the calls.
// Comments, byte strings, `#[test]` functions and what a cfg keeps to test builds (`#[cfg(test)]`,
// `#[cfg(all(test, unix))]`; not `#[cfg(any(test, windows))]`) are not read. A literal
// that only names something (an id, a path) or is made of the allowed terms is not text.
//
// The scanner reads tokens, not a syntax tree: enough to tell strings from comments and to know
// which call a literal is an argument of.
import { PLURAL_SUFFIX } from "./locales.mjs";
import { EXEMPT_COMMENT, EXEMPT_END, EXEMPT_MARK, EXEMPT_START, resolveKey } from "./source.mjs";

// Calls whose text arguments reach the screen or a screen reader: cpui's widgets and builders,
// and Segal's components (kein5/segal, src/components.rs).
export const UI_CALLS = new Set([
    "text",
    "label",
    "heading",
    "title",
    "set_title",
    "bold",
    "italic",
    "link",
    "button",
    "checkbox",
    "radio",
    "switch",
    "toggle",
    "badge",
    "tag",
    "tooltip",
    "placeholder",
    "description",
    "aria_label",
    "aria_value",
    "alt",
    "toast",
    "alert",
    "alert_dialog",
    "confirm",
    "cancel",
    "error",
    "empty",
    "field",
    "item",
    "action",
    "menu",
    "menu_item",
    "menu_label",
    "submenu",
    "collapsible",
    "sidebar_label",
    "section_header",
    "setting_group",
    "setting_row",
    "setting_row_with_focus",
    "status_readout",
]);
// Where the text stands among the arguments of those calls, as [how many arguments, which one]
// pairs: `ui.button(text)` is [1, 0], `ui.switch(&mut on, text)` is [2, 1]. Whatever stands there
// is shown, also a lower-case word that reads like an id ("start"). In any other place, and in a
// call that is not listed (`error` and `label`, which other code names its own functions), such a
// word is taken for a name: the value of an item, the key of a dialog, the field of a Debug output.
// A literal with more than letters in it ("settings_id", "sign-in", a path, a URL) is a name in
// every place.
const ONLY = [[1, 0]];
const LAST_OF_TWO = [[2, 1]];
const TEXT_ARGUMENTS = new Map(
    Object.entries({
        text: [...ONLY, [4, 2]],
        heading: ONLY,
        title: ONLY,
        set_title: ONLY,
        bold: ONLY,
        italic: ONLY,
        button: ONLY,
        badge: ONLY,
        placeholder: ONLY,
        description: ONLY,
        aria_label: ONLY,
        aria_value: ONLY,
        alt: ONLY,
        alert: ONLY,
        confirm: ONLY,
        cancel: ONLY,
        empty: ONLY,
        field: ONLY,
        menu: ONLY,
        menu_item: ONLY,
        menu_label: ONLY,
        submenu: ONLY,
        collapsible: ONLY,
        sidebar_label: ONLY,
        checkbox: LAST_OF_TWO,
        switch: LAST_OF_TWO,
        toggle: LAST_OF_TWO,
        alert_dialog: LAST_OF_TWO,
        radio: [[3, 2]],
        tooltip: [...ONLY, ...LAST_OF_TWO],
        item: [...ONLY, ...LAST_OF_TWO],
        toast: [...ONLY, [3, 2]],
        link: [[2, 0]],
        tag: [[2, 0]],
        action: [[2, 0]],
        section_header: [
            [4, 2],
            [4, 3],
        ],
        setting_group: [[4, 2]],
        setting_row: [
            [5, 2],
            [5, 3],
        ],
        setting_row_with_focus: [
            [5, 2],
            [5, 3],
        ],
        status_readout: [[4, 3]],
    }),
);
// Calls that pass their argument on to the call around them.
const WRAPPERS = new Set(["format!", "format_args!", "concat!", "Some", "from"]);

const JAPANESE = /[\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Han}]/u;
// A literal that only names something (an id, a key, a path, a URL) is not text.
const IDENTIFIER_LIKE = /^[a-z0-9_.\-:/#?=&%]+$/;
const WORD = /^[a-z]+$/;
const KEY_LIKE = /^[a-z][a-z0-9_]*(\.[A-Za-z0-9_]+)+$/;
// "config.json" is a file name, not the key json in the config namespace.
const FILE_NAME =
    /\.(rs|toml|lock|ftl|ttf|ttc|otf|pth|index|gguf|onnx|bin|pt|ckpt|safetensors|json|ya?ml|txt|wav|mp3|ogg|flac|png|jpe?g|svg|ico|exe|dll|so|zip|tar|gz|log|md|html|css|js|ts)$/i;

const collapse = (text) => text.replace(/\s+/g, " ").trim();
// The text of a format string without its {placeholders}; {{ and }} are literal braces.
const withoutPlaceholders = (text) => text.replace(/\{\{|\}\}/g, " ").replace(/\{[^{}]*\}/g, " ");

const isIdentStart = (ch) => /[A-Za-z_]/.test(ch) || ch > "\x7f";
const isIdentPart = (ch) => /[A-Za-z0-9_]/.test(ch) || ch > "\x7f";

const ESCAPES = { n: "\n", r: "\r", t: "\t", "\\": "\\", 0: "\0", '"': '"', "'": "'" };
// \u{3042}: up to six hex digits, which may have _ between them.
const UNICODE_ESCAPE = /\\u\{((?:[0-9A-Fa-f]_*){1,6})\}/y;

// Splits Rust source into the tokens the scan needs: identifiers, punctuation and string
// literals with their value, plus the comments (for the i18n-exempt marks). `errors` holds what
// could not be read as Rust, each with its line and column.
export const tokenize = (code) => {
    const tokens = [];
    const comments = [];
    const errors = [];
    let i = 0;
    let line = 1;
    let lineStart = 0;
    const position = () => ({ line, column: i - lineStart + 1 });
    const advance = (count = 1) => {
        for (let n = 0; n < count && i < code.length; n++) {
            if (code[i] === "\n") {
                line++;
                lineStart = i + 1;
            }
            i++;
        }
    };
    // A "..." literal with its escapes, from the opening quote.
    const cooked = () => {
        advance();
        let value = "";
        while (i < code.length && code[i] !== '"') {
            if (code[i] !== "\\") {
                value += code[i];
                advance();
                continue;
            }
            const next = code[i + 1];
            if (next === "\n" || next === "\r") {
                // A backslash at the end of a line joins the lines without the indentation.
                advance(2);
                while (i < code.length && /\s/.test(code[i])) advance();
            } else if (next === "x") {
                value += String.fromCharCode(Number.parseInt(code.slice(i + 2, i + 4), 16));
                advance(4);
            } else if (next === "u") {
                UNICODE_ESCAPE.lastIndex = i;
                const found = UNICODE_ESCAPE.exec(code);
                const point = found ? Number.parseInt(found[1].replace(/_/g, ""), 16) : Number.NaN;
                if (point <= 0x10ffff) {
                    value += String.fromCodePoint(point);
                    advance(found[0].length);
                } else {
                    // A file being edited may have no "}" at all, and the "}" of something else
                    // does not close the escape. It is reported, and the scan goes on after "\u".
                    errors.push({
                        ...position(),
                        message: '\\u{ is not a Unicode escape: it needs 1 to 6 hex digits and a "}"',
                    });
                    advance(2);
                }
            } else {
                value += ESCAPES[next] ?? next;
                advance(2);
            }
        }
        advance();
        return value;
    };
    // A r"..." or r#"..."# literal, from the first # or the quote.
    const raw = () => {
        let hashes = 0;
        while (code[i] === "#") {
            hashes++;
            advance();
        }
        advance();
        const close = `"${"#".repeat(hashes)}`;
        const end = code.indexOf(close, i);
        const stop = end < 0 ? code.length : end;
        const value = code.slice(i, stop);
        advance(stop - i + close.length);
        return value;
    };

    while (i < code.length) {
        const ch = code[i];
        if (/\s/.test(ch)) {
            advance();
        } else if (ch === "/" && code[i + 1] === "/") {
            const start = position();
            const end = code.indexOf("\n", i);
            const stop = end < 0 ? code.length : end;
            const ownLine = /^\s*$/.test(code.slice(lineStart, i));
            comments.push({ ...start, endLine: line, ownLine, text: code.slice(i + 2, stop) });
            advance(stop - i);
        } else if (ch === "/" && code[i + 1] === "*") {
            const start = position();
            const ownLine = /^\s*$/.test(code.slice(lineStart, i));
            const from = i;
            let depth = 0;
            do {
                if (code[i] === "/" && code[i + 1] === "*") {
                    depth++;
                    advance(2);
                } else if (code[i] === "*" && code[i + 1] === "/") {
                    depth--;
                    advance(2);
                } else {
                    advance();
                }
            } while (depth > 0 && i < code.length);
            comments.push({ ...start, endLine: line, ownLine, text: code.slice(from + 2, i - 2) });
        } else if (ch === '"') {
            const start = position();
            tokens.push({ type: "string", value: cooked(), ...start });
        } else if (ch === "'") {
            // A character literal ('a', '\n', '\u{3042}') or a lifetime ('a, 'static).
            if (code[i + 1] === "\\") {
                // Past the escaped character, which may be a quote ('\'').
                advance(3);
                while (i < code.length && code[i] !== "'") advance();
                advance();
            } else {
                const size = code.codePointAt(i + 1) > 0xffff ? 2 : 1;
                if (code[i + 1 + size] === "'") advance(size + 2);
                else advance();
            }
        } else if (isIdentStart(ch)) {
            const start = position();
            let end = i;
            while (end < code.length && isIdentPart(code[end])) end++;
            const name = code.slice(i, end);
            const after = code[end];
            const rawString = /^(r|br|cr)$/.test(name) && (after === '"' || /^#+"/.test(code.slice(end, end + 256)));
            if (rawString) {
                advance(end - i);
                const value = raw();
                // Byte and C strings are data, not text.
                if (name === "r") tokens.push({ type: "string", value, ...start });
            } else if (/^[bc]$/.test(name) && after === '"') {
                advance(end - i);
                cooked();
            } else if (name === "b" && after === "'") {
                // A byte literal: b'a', b'\n', b'\''.
                advance(end - i + 1);
                advance(code[i] === "\\" ? 2 : 1);
                while (i < code.length && code[i] !== "'") advance();
                advance();
            } else {
                advance(end - i);
                tokens.push({ type: "ident", value: name, ...start });
            }
        } else {
            tokens.push({ type: "punct", value: ch, ...position() });
            advance();
        }
    }
    return { tokens, comments, errors };
};

const OPEN = { "(": ")", "[": "]", "{": "}" };
const CLOSE = new Set([")", "]", "}"]);
const isPunct = (token, value) => token?.type === "punct" && token.value === value;
const isIdent = (token, value) => token?.type === "ident" && token.value === value;

// Whether the cfg predicate that starts at tokens[at] holds in test builds only, and the index
// after it: `test`, an all(...) with such a part, or an any(...) whose every part is one.
// any(test, windows) also holds outside tests, and so does not(...).
const readPredicate = (tokens, at) => {
    const name = tokens[at]?.type === "ident" ? tokens[at].value : null;
    if (!isPunct(tokens[at + 1], "(")) {
        // A name, or a name with a value (feature = "x").
        return { end: at + (isPunct(tokens[at + 1], "=") ? 3 : 1), testOnly: name === "test" };
    }
    const parts = [];
    let i = at + 2;
    while (i < tokens.length && !isPunct(tokens[i], ")")) {
        if (isPunct(tokens[i], ",")) {
            i++;
            continue;
        }
        const part = readPredicate(tokens, i);
        parts.push(part.testOnly);
        i = part.end;
    }
    const testOnly =
        name === "all" ? parts.some(Boolean) : name === "any" ? parts.length > 0 && parts.every(Boolean) : false;
    return { end: i + 1, testOnly };
};

// The index after the attribute that starts at tokens[at] ("#" then "[" or "![") and whether it
// marks test-only code: #[test], or a #[cfg(...)] that holds in test builds only.
const readAttribute = (tokens, at) => {
    let i = at + 1;
    const inner = isPunct(tokens[i], "!");
    if (inner) i++;
    if (!isPunct(tokens[i], "[")) return null;
    const first = i + 1;
    let depth = 0;
    for (; i < tokens.length; i++) {
        const token = tokens[i];
        if (isPunct(token, "[")) depth++;
        else if (isPunct(token, "]") && --depth === 0) break;
    }
    const testOnly =
        (isIdent(tokens[first], "test") && i === first + 1) ||
        (isIdent(tokens[first], "cfg") && isPunct(tokens[first + 1], "(") && readPredicate(tokens, first + 2).testOnly);
    return { end: i + 1, inner, testOnly };
};

// What an item or a statement starts with. Anything else an attribute stands on is a part of a
// list: a match arm, a field or a variant.
const ITEM_START = new Set([
    "pub",
    "fn",
    "mod",
    "impl",
    "use",
    "const",
    "static",
    "struct",
    "enum",
    "union",
    "type",
    "trait",
    "unsafe",
    "async",
    "extern",
    "macro_rules",
    "let",
]);

// What stands between `const` and `fn` in a function's head.
const FN_QUALIFIERS = new Set(["fn", "unsafe", "async", "extern"]);

// Whether the item or statement at tokens[at] is a const, a static or a let: one with a value,
// which ends at its ";" whatever blocks the value has. `const fn` is a function.
const hasValue = (tokens, at) => {
    let i = at;
    if (isIdent(tokens[i], "pub")) {
        i++;
        // pub(crate), pub(in path)
        if (isPunct(tokens[i], "(")) {
            while (i < tokens.length && !isPunct(tokens[i], ")")) i++;
            i++;
        }
    }
    if (isIdent(tokens[i], "let") || isIdent(tokens[i], "static")) return true;
    return isIdent(tokens[i], "const") && !(tokens[i + 1]?.type === "ident" && FN_QUALIFIERS.has(tokens[i + 1].value));
};

// Whether a "=>" comes after tokens[at] before the part of a list it stands in ends: the "}" at
// tokens[at] then closes a struct pattern of a match arm (Kind::Named { .. } => ...), and the
// arm's value is still to come.
const isBeforeArrow = (tokens, at) => {
    let depth = 0;
    for (let i = at + 1; i < tokens.length; i++) {
        const token = tokens[i];
        if (token.type !== "punct") continue;
        if (OPEN[token.value]) depth++;
        else if (CLOSE.has(token.value)) {
            if (--depth < 0) return false;
        } else if (depth === 0) {
            if (token.value === "," || token.value === ";") return false;
            if (token.value === "=" && isPunct(tokens[i + 1], ">")) return true;
        }
    }
    return false;
};

// The index after what the attributes at tokens[at] stand on. An item or a statement runs up to
// its ";" or through its "{...}"; a const, a static or a let always up to its ";". A match arm, a
// field or a variant also ends at its "," (an item's generics have commas outside every bracket,
// so an item does not). The "{...}" of an arm's pattern does not end the arm: its value does.
const skipItem = (tokens, at) => {
    let i = at;
    while (isPunct(tokens[i], "#")) {
        const attribute = readAttribute(tokens, i);
        if (!attribute) break;
        i = attribute.end;
    }
    const listed = !(tokens[i]?.type === "ident" && ITEM_START.has(tokens[i].value));
    const valued = hasValue(tokens, i);
    let depth = 0;
    // Whether the "=>" of a match arm has come: what follows is the arm's value.
    let arrow = false;
    for (; i < tokens.length; i++) {
        const token = tokens[i];
        if (token.type !== "punct") continue;
        if (OPEN[token.value]) depth++;
        else if (CLOSE.has(token.value)) {
            depth--;
            if (depth < 0) return i;
            // An arm's value goes on after a block: if a { ... } else { ... }, match x { ... }.len().
            const goesOn = listed && (isIdent(tokens[i + 1], "else") || isPunct(tokens[i + 1], "."));
            if (depth !== 0 || token.value !== "}" || goesOn || valued) continue;
            if (listed && !arrow && isBeforeArrow(tokens, i)) continue;
            return i + 1;
        } else if (depth === 0 && (token.value === ";" || (listed && token.value === ","))) return i + 1;
        else if (depth === 0 && token.value === "=" && isPunct(tokens[i + 1], ">")) arrow = true;
    }
    return i;
};

// The index of the bracket that closes the block tokens[at] is in, or the end of the file.
const endOfBlock = (tokens, at) => {
    let depth = 0;
    for (let i = at; i < tokens.length; i++) {
        const token = tokens[i];
        if (token.type !== "punct") continue;
        if (OPEN[token.value]) depth++;
        else if (CLOSE.has(token.value) && --depth < 0) return i;
    }
    return tokens.length;
};

// Whether what starts at tokens[at] is the last thing of the block it stands in, the block's
// value: the block closes before a ";" comes.
const isTail = (tokens, at) => {
    let depth = 0;
    for (let i = at; i < tokens.length; i++) {
        const token = tokens[i];
        if (token.type !== "punct") continue;
        if (OPEN[token.value]) depth++;
        else if (CLOSE.has(token.value)) {
            if (--depth < 0) return true;
        } else if (depth === 0 && token.value === ";") return false;
    }
    return true;
};

// Whether tokens[at] is an "=" that assigns: not a part of ==, !=, <=, >=, ..= or =>.
const isAssignment = (tokens, at) =>
    isPunct(tokens[at], "=") &&
    !["=", "!", "<", ">", "."].some((value) => isPunct(tokens[at - 1], value)) &&
    !isPunct(tokens[at + 1], "=") &&
    !isPunct(tokens[at + 1], ">");

// Whether the string at tokens[at] is one side of == or !=.
const isComparison = (tokens, at) => {
    const [before, previous, next, after] = [tokens[at - 2], tokens[at - 1], tokens[at + 1], tokens[at + 2]];
    const comparison = (first, second) => isPunct(second, "=") && (isPunct(first, "=") || isPunct(first, "!"));
    return comparison(before, previous) || comparison(next, after);
};

// Whether the string at tokens[at] is compared or matched against (a == "x", "x" | "y" => ...)
// rather than being the value of the expression it stands in.
const isCompared = (tokens, at) => {
    const [previous, next, after] = [tokens[at - 1], tokens[at + 1], tokens[at + 2]];
    return (
        isComparison(tokens, at) ||
        isPunct(previous, "|") ||
        isPunct(next, "|") ||
        (isPunct(next, "=") && isPunct(after, ">"))
    );
};

// How many arguments the call whose "(" is tokens[open] has, and which of them tokens[at] is in.
// The commas between the parameters of a closure (|a, b|) are not counted.
const argumentPlace = (tokens, open, at) => {
    let depth = 0;
    let commas = 0;
    let position = 0;
    // Whether nothing has come since the last comma: a "|" there opens a closure's parameters.
    let empty = true;
    for (let i = open + 1; i < tokens.length; i++) {
        if (i === at) position = commas;
        const token = tokens[i];
        if (token.type === "punct") {
            if (OPEN[token.value]) depth++;
            else if (CLOSE.has(token.value)) {
                if (--depth < 0) break;
            } else if (depth === 0 && token.value === ",") {
                commas++;
                empty = true;
                continue;
            } else if (depth === 0 && token.value === "|" && (empty || isIdent(tokens[i - 1], "move"))) {
                i++;
                while (i < tokens.length && !isPunct(tokens[i], "|")) i++;
            }
        }
        empty = false;
    }
    return { count: empty ? commas : commas + 1, position };
};

// What may stand before the "[" of an array. After any other name, a ")" or a "]" the bracket
// is an index (map["key"]), and what stands in it names an entry.
const BEFORE_ARRAY = new Set(["in", "return", "break", "mut", "else", "match", "if", "while", "move", "yield"]);
const isIndex = (tokens, at) => {
    const before = tokens[at - 1];
    if (before?.type === "ident") return !BEFORE_ARRAY.has(before.value);
    return isPunct(before, ")") || isPunct(before, "]");
};

// astarot-i18n has a plural under its base only (main.files, not main.files_one), so the name of
// one form finds nothing there, though i18next finds it. A key that only ends like a form
// (jump_other, with no {{count}} in its group) is a text of its own.
const pluralFormProblem = (key, index) => {
    const suffix = key.match(PLURAL_SUFFIX);
    const base = suffix ? key.slice(0, -suffix[0].length) : null;
    if (base === null || !index.leaves.has(key) || !index.plurals.has(base)) return null;
    return `"${key}" is one form of the plural "${base}"; Key::find takes "${base}"`;
};

// Scans one file. Returns { keys: [...], hardcoded: [...], errors: [...] } in the shape
// source.mjs's scanSource returns.
export const scanRustSource = (file, code, { index, needsTranslation }) => {
    const keys = [];
    const hardcoded = [];
    const { tokens, comments, errors: unread } = tokenize(code);
    const errors = unread.map((error) => ({ file, ...error }));

    // Lines an i18n-exempt comment covers, as in source.mjs: its own line, the next line when
    // the comment stands alone, or every line from i18n-exempt-start to i18n-exempt-end.
    const exemptLines = new Set();
    let blockStart = null;
    for (const comment of comments) {
        const where = { file, line: comment.line, column: comment.column };
        if (EXEMPT_END.test(comment.text)) {
            if (blockStart === null)
                errors.push({ ...where, message: `${EXEMPT_MARK}-end without ${EXEMPT_MARK}-start` });
            else for (let line = blockStart; line <= comment.endLine; line++) exemptLines.add(line);
            blockStart = null;
            continue;
        }
        const block = comment.text.match(EXEMPT_START);
        const match = block ?? comment.text.match(EXEMPT_COMMENT);
        if (!match) continue;
        if (!match[1]) {
            errors.push({
                ...where,
                message: `${EXEMPT_MARK} needs a reason: // ${block ? `${EXEMPT_MARK}-start` : EXEMPT_MARK}: <why this text is not translated>`,
            });
            continue;
        }
        if (block) {
            if (blockStart !== null) errors.push({ ...where, message: `${EXEMPT_MARK}-start inside another one` });
            blockStart = comment.line;
            continue;
        }
        exemptLines.add(comment.endLine);
        if (comment.ownLine) exemptLines.add(comment.endLine + 1);
    }
    if (blockStart !== null)
        errors.push({ file, line: blockStart, column: 1, message: `${EXEMPT_MARK}-start without ${EXEMPT_MARK}-end` });

    // The call each open bracket belongs to: its name for "(", and whether a literal inside is
    // still an argument of the call around it.
    const stack = [];
    const displayedBy = () => {
        for (let depth = stack.length - 1; depth >= 0; depth--) {
            const frame = stack[depth];
            if (frame.passes) continue;
            return frame.name && UI_CALLS.has(frame.name) ? frame : null;
        }
        return null;
    };
    // Whether tokens[at] stands where the call of `frame` takes its text.
    const isTextArgument = (frame, at) => {
        const places = TEXT_ARGUMENTS.get(frame.name);
        if (!places) return false;
        const place = argumentPlace(tokens, frame.open, at);
        return places.some(([count, position]) => count === place.count && position === place.position);
    };
    // The `if`, `while` and `match` whose block has not opened yet, each with the depth it stands
    // at. What comes before the block is a condition; after `let` and up to its "=", a pattern.
    const heads = [];
    const headHere = () => (heads.at(-1)?.depth === stack.length ? heads.at(-1) : null);
    // Whether a literal or a bracket at tokens[at] is the value of what it stands in, and not a
    // condition, the pattern or the guard of a match arm, or a statement on a block's way to
    // its value. A call in any of those places still shows its own arguments.
    const isValue = (at) => {
        if (headHere()) return false;
        const frame = stack.at(-1);
        if (frame?.close !== "}") return true;
        return frame.arms ? !frame.pattern : isTail(tokens, at);
    };
    // Whether what comes here is a pattern: of a match arm up to its guard, or after `let` in the
    // head of an if or a while, and inside the brackets of either.
    const inPattern = () => {
        const head = headHere();
        if (head) return head.pattern;
        const frame = stack.at(-1);
        return frame?.arms ? frame.pattern : frame?.matched === true;
    };

    for (let i = 0; i < tokens.length; i++) {
        const token = tokens[i];
        if (isPunct(token, "#")) {
            const attribute = readAttribute(tokens, i);
            if (attribute) {
                // #![cfg(test)] covers what it stands in: the module, or at the top the file.
                if (attribute.testOnly && attribute.inner && stack.length === 0) break;
                if (attribute.testOnly && attribute.inner) i = endOfBlock(tokens, attribute.end) - 1;
                else i = (attribute.testOnly ? skipItem(tokens, attribute.end) : attribute.end) - 1;
                continue;
            }
        }
        if (token.type === "ident") {
            if (token.value === "if" || token.value === "while" || token.value === "match") {
                heads.push({ depth: stack.length, match: token.value === "match", pattern: false });
            } else if (token.value === "let" && headHere()) {
                headHere().pattern = true;
            }
            continue;
        }
        if (token.type === "punct") {
            const before = tokens[i - 1];
            if (token.value === "(") {
                const macro = isPunct(before, "!") && tokens[i - 2]?.type === "ident";
                const name = macro ? `${tokens[i - 2].value}!` : before?.type === "ident" ? before.value : null;
                const value = isValue(i);
                // A group or a tuple passes its content on, and so does a wrapper such as format!().
                // The argument of Key::find is a key ("strict"), also inside a group. Another
                // call's argument is not: format!() puts a key together, a method takes its own.
                const strict =
                    (name === "find" && isPunct(tokens[i - 2], ":") && isIdent(tokens[i - 4], "Key")) ||
                    (name === null && value && stack.at(-1)?.strict === true);
                const passes = value && (name === null || WRAPPERS.has(name));
                stack.push({ close: ")", name, passes, strict, matched: inPattern(), open: i });
            } else if (token.value === "[") {
                stack.push({ close: "]", name: null, passes: isValue(i) && !isIndex(tokens, i), matched: inPattern() });
            } else if (token.value === "{") {
                // The block of an if, a while or a match, unless the bracket is of a struct
                // pattern after `let`.
                const head = headHere()?.pattern ? null : headHere();
                if (head) heads.pop();
                // The branches of an if or a match pass their value on; a closure's body does not.
                const passes = isValue(i) && !isPunct(before, "|");
                const matched = inPattern();
                stack.push({
                    close: "}",
                    name: null,
                    passes,
                    strict: passes && stack.at(-1)?.strict === true,
                    // The arms of a match: a pattern up to "=>", then a value up to the arm's end.
                    arms: head?.match === true,
                    pattern: true,
                    armBody: isPunct(before, ">") && isPunct(tokens[i - 2], "="),
                    matched,
                });
            } else if (CLOSE.has(token.value)) {
                if (stack.at(-1)?.close !== token.value) continue;
                const closed = stack.pop();
                while (heads.length > 0 && heads.at(-1).depth > stack.length) heads.pop();
                // An arm whose value is a block needs no comma, unless the value goes on.
                const goesOn = isPunct(tokens[i + 1], ".") || isPunct(tokens[i + 1], "?");
                if (closed.armBody && stack.at(-1)?.arms && !goesOn) stack.at(-1).pattern = true;
            } else if (token.value === "=" && isPunct(tokens[i + 1], ">")) {
                // The end of an arm's pattern and of its guard.
                if (headHere()) heads.pop();
                if (stack.at(-1)?.arms) stack.at(-1).pattern = false;
            } else if (token.value === ",") {
                if (stack.at(-1)?.arms) stack.at(-1).pattern = true;
            } else if (token.value === ";") {
                // No block came: not an if, a while or a match after all.
                if (headHere()) heads.pop();
            } else if (headHere() && isAssignment(tokens, i)) {
                headHere().pattern = false;
            }
            continue;
        }
        if (token.type !== "string" || exemptLines.has(token.line)) continue;

        const text = collapse(token.value);
        const where = { file, line: token.line, column: token.column };
        const value = isValue(i);
        if (stack.at(-1)?.strict === true && value && !isCompared(tokens, i)) {
            // Key::find takes the name of one text, whatever the string looks like.
            const message = pluralFormProblem(token.value, index) ?? resolveKey(token.value, index);
            if (message) keys.push({ ...where, message });
            continue;
        }
        // A literal that a condition compares with or a pattern matches names no key to look up:
        // it only tells what the code is given. A list of names and what a branch gives are read.
        const tested = headHere() !== null || inPattern() || isComparison(tokens, i);
        if (!tested && KEY_LIKE.test(token.value) && !FILE_NAME.test(token.value)) {
            const namespace = token.value.slice(0, token.value.indexOf("."));
            if (index.namespaces.has(namespace)) {
                // A string that only looks like a key may also name a group (a list of codes).
                const message = resolveKey(token.value, index, { allowBranch: true });
                if (message) keys.push({ ...where, message });
                continue;
            }
        }
        if (!text) continue;
        if (JAPANESE.test(text)) {
            hardcoded.push({ ...where, kind: "rust-text", text });
            continue;
        }
        const call = value && !isComparison(tokens, i) ? displayedBy() : null;
        if (!call || !needsTranslation(withoutPlaceholders(text))) continue;
        if (!IDENTIFIER_LIKE.test(text) || (WORD.test(text) && isTextArgument(call, i))) {
            hardcoded.push({ ...where, kind: `rust-call:${call.name}`, text });
        }
    }
    return { keys, hardcoded, errors };
};
