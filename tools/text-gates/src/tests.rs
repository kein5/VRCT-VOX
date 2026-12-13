//! Inputs and expected diagnostics from the original Vitest suites.
//! Keep the line breaks in the source samples: line and column are part of each check.
use super::*;
fn locales(en: &str, ja: &str, expected: &[&str]) {
    let mut scan = Scan::default();
    locale::check([en, ja], &mut scan).unwrap();
    assert_eq!(
        scan.errors
            .iter()
            .map(|f| format!("{} {}", f.file, f.message))
            .collect::<Vec<_>>(),
        expected
    );
}
fn expect(scan: Scan, errors: &[&str], findings: &[&str]) {
    let actual = scan
        .errors
        .iter()
        .map(|f| format!("{}:{}: {}", f.line, f.column, f.message))
        .collect::<Vec<_>>();
    assert_eq!(actual, errors);
    assert_eq!(
        scan.findings
            .iter()
            .map(|f| format!("{}:{}:{}:{}", f.line, f.column, f.kind, f.text))
            .collect::<Vec<_>>(),
        findings
    );
}
fn document(file: &str, s: &str, errors: &[&str], findings: &[&str]) {
    let mut scan = Scan::default();
    writing::document(file, s, writing::user(file), &mut scan);
    expect(scan, errors, findings)
}
fn source_case(
    file: &str,
    s: &str,
    plural_case: bool,
    terms: &[&str],
    errors: &[&str],
    findings: &[&str],
) {
    let mut scan = Scan::default();
    let y = if plural_case {
        "main:\n  files_one: \"{{count}} file\"\n  files_other: \"{{count}} files\"\n  jump_other: \"Jump elsewhere\"\n  lone_one: \"One\"\n"
    } else {
        "main:\n  title: \"Title\"\n  list:\n    - \"One\"\n  files_one: \"{{count}} file\"\n  files_other: \"{{count}} files\"\nvoice:\n  ok: \"OK\"\n"
    };
    let index = locale::check([y, y], &mut scan).unwrap();
    source::scan_file(
        file,
        s,
        &index,
        &source::Terms::new(terms.iter().map(|s| s.to_string()).collect()),
        &mut scan,
    )
    .unwrap();
    expect(scan, errors, findings)
}
// matching locales pass
#[test]
fn matching_locales() {
    locales(
        r###"a:
  title: "Hello {{name}}"
  items_one: "{{count}} item"
  items_other: "{{count}} items"
  see: "$t(a.title)"
"###,
        r###"a:
  title: "こんにちは{{name}}"
  items_one: "{{count}}件"
  items_other: "{{count}}件"
  see: "$t(a.title)"
"###,
        &[],
    );
}
// CT-40 (docs/spec/contracts.md)
// a key only one language has is reported on the other
#[test]
fn missing_keys() {
    locales(
        r###"a:
  b: "B"
  c: "C"
"###,
        r###"a:
  b: "ビー"
  d: "ディー"
"###,
        &[
            "locales/ja.yml a.c: missing; locales/en.yml has it",
            "locales/ja.yml a.d: not in locales/en.yml (extra key)",
        ],
    );
}
// CT-40 (docs/spec/contracts.md)
// empty and non-text values are reported; whitespace separators are allowed
#[test]
fn empty_values_and_separators() {
    locales(
        r###"a: ""
b: ~
c: "; "
"###,
        r###"a: "ア"
b: "ビー"
c: "　"
"###,
        &[
            "locales/en.yml a: value is empty",
            "locales/en.yml b: value is empty (null); expected text",
        ],
    );
}
// interpolation variables must match the reference language
#[test]
fn interpolation() {
    locales(
        r###"a: "{{count}} of {{total, number}}"
"###,
        r###"a: "{{count}}／{{totl}}"
"###,
        &["locales/ja.yml a: interpolation differs from en: missing {{total}}; unknown {{totl}}"],
    );
}
// each language needs its own plural forms
#[test]
fn plural_forms() {
    locales(
        r###"n_other: "{{count}} files"
"###,
        r###"n_other: "{{count}}件"
"###,
        &["locales/en.yml n: plural forms missing: n_one"],
    );
}
// $t() nesting must point at a key
#[test]
fn nested_references() {
    locales(
        r###"a: "$t(b)"
"###,
        r###"a: "$t(b)"
"###,
        &[
            "locales/en.yml a: $t(b) points at no key",
            "locales/ja.yml a: $t(b) points at no key",
        ],
    );
}
// keys named in the code must exist
#[test]
fn legacy_key_references() {
    source_case(
        "src-ui/A.jsx",
        r###"
        t("main.title"); t("main.files", { count: 2 }); i18n.t("main.list", { returnObjects: true });
        t("main.missing"); t("main.list"); t(`main.${id}`); t(`nope.${id}`);
        const KEYS = { a: "voice.ok", b: "voice.gone" }; const file = "voice.pth";
        const el = <Trans i18nKey="main.absent" />;
    "###,
        false,
        &["ASTAROT"],
        &[
            r###"3:11: translation key "main.missing" is not defined in the reference locale"###,
            r###"3:30: translation key "main.list" names a group of keys, not one text"###,
            r###"3:63: translation key "nope.${...}" starts with "nope", which is not a group in the reference locale"###,
            r###"4:42: translation key "voice.gone" is not defined in the reference locale"###,
            r###"5:35: translation key "main.absent" is not defined in the reference locale"###,
        ],
        &[],
    );
}
// CT-40 (docs/spec/contracts.md)
// text written into JSX, user-facing attributes and option labels is found
#[test]
fn displayed_jsx() {
    source_case(
        "src-ui/A.jsx",
        r###"
        const options = [{ id: "a", label: "First choice" }, { id: "b", label: t("main.title") }];
        export const A = () => <div title="Close window" aria-label={busy ? "Busy" : t("main.title")} className="Some class">
            Hello there
            {"Inline text"}
            {t("main.title")}
            <img alt="ASTAROT" />
            <input placeholder="settings_id" />
        </div>;
    "###,
        false,
        &["ASTAROT"],
        &[],
        &[
            "2:44:property:label:First choice",
            "3:43:attribute:title:Close window",
            "3:77:attribute:aria-label:Busy",
            "4:13:jsx-text:Hello there",
            "5:14:jsx-expression:Inline text",
        ],
    );
}
// terms of exceptions.yml and i18n-exempt comments with a reason are allowed
#[test]
fn jsx_exemptions() {
    source_case(
        "src-ui/A.jsx",
        r###"
        export const A = () => <div>
            <span>ASTAROT</span>
            {/* i18n-exempt: shown in English on purpose */}
            <span>UI Language</span>
            <span>Still flagged</span>
            <span>Symbol</span>{/* i18n-exempt: covers this line only */}
            <span>Next line</span>
        </div>;
        // i18n-exempt-start: service names
        const names = [{ label: "DeepL API" },
            { label: "Gemini API" }];
        // i18n-exempt-end
        // i18n-exempt
        const x = { label: "No reason" };
    "###,
        false,
        &["ASTAROT"],
        &["14:9: i18n-exempt needs a reason: // i18n-exempt: <why this text is not translated>"],
        &[
            "6:19:jsx-text:Still flagged",
            "8:19:jsx-text:Next line",
            "15:28:property:label:No reason",
        ],
    );
}
// TypeScript files parse, and a file that does not parse is an error
#[test]
fn typescript_and_syntax_errors() {
    source_case(
        "src-ui/a.ts",
        "const a: string = t('main.title') as string;",
        false,
        &["ASTAROT"],
        &[],
        &[],
    );
    source_case(
        "src-ui/A.jsx",
        "const = ;",
        false,
        &["ASTAROT"],
        &["1:7: cannot parse: Unexpected token (1:6)"],
        &[],
    );
}
// Rust: Japanese text is found wherever it is written
#[test]
fn japanese_anywhere() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        pub const TITLE: &str = "設定";
        fn status(count: usize) -> String {
            let on = if count > 0 { "オン" } else { "オフ" };
            // コメントの "日本語" は読まない
            /* block "コメント" /* nested "入れ子" */ も読まない */
            format!("保存 {count} 回: {on}")
        }
        const RAW: &str = r#"生の "文字列" です"#;
        const JOINED: &str = "一行目\
            二行目";
        const BYTES: &[u8] = b"\xE8\xA8\xAD";
        const KANA: char = 'あ';
        fn lifetime<'a>(text: &'a str) -> &'a str { text }
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[
            "2:33:rust-text:設定",
            "4:37:rust-text:オン",
            "4:51:rust-text:オフ",
            "7:21:rust-text:保存 {count} 回: {on}",
            r###"9:27:rust-text:生の "文字列" です"###,
            "10:30:rust-text:一行目二行目",
        ],
    );
}
// Rust: text handed to a call that shows it is found, also through format!, Some and branches
#[test]
fn wrapped_labels() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        fn view(ui: &mut Ui<'_>, theme: &SegalTheme, busy: bool, name: &str) {
            ui.text("Settings file");
            ui.button(if busy { "Please wait" } else { "Save changes" }).aria_label(format!("Save {name} now"));
            section_header(ui, theme, "Voice routes", Some("Send and receive"));
            ui.text(format_args!("{name}: {}", 3));
            ui.text(config.read("Lookup Name"));
            ui.button("ASTAROT").tooltip("settings_id");
            setting_group(ui, theme, "Group title", |ui| {
                let key = "Not Shown";
                log::warn!("Failed to save");
                ui.switch(&mut on, "Send to chatbox");
            });
            let label = "Plain English";
            assert_eq!(label, "Compared Only");
        }
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[
            "3:21:rust-call:text:Settings file",
            "4:33:rust-call:button:Please wait",
            "4:56:rust-call:button:Save changes",
            "4:93:rust-call:aria_label:Save {name} now",
            "5:39:rust-call:section_header:Voice routes",
            "5:60:rust-call:section_header:Send and receive",
            "9:38:rust-call:setting_group:Group title",
            "12:36:rust-call:switch:Send to chatbox",
        ],
    );
}
// Rust: test-only code is not read
#[test]
fn test_code() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        #[cfg(test)]
        use helper::thing;
        fn shown(ui: &mut Ui<'_>) { ui.text("表示する文言"); }
        #[cfg(test)]
        mod tests {
            #[test]
            fn renders() { assert_eq!(text(), "試験の文言"); let _ = [1; 2]; }
        }
        #[cfg(all(test, windows))]
        fn only_in_tests() -> &'static str { "試験だけ" }
        #[test]
        fn alone() { let _ = "単独の試験"; }
        #[cfg(not(test))]
        fn outside_tests() -> &'static str { "試験の外" }
        #[derive(Debug)]
        struct After { label: &'static str }
        const AFTER: After = After { label: "あとの文言" };
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[
            "4:45:rust-text:表示する文言",
            "15:46:rust-text:試験の外",
            "18:45:rust-text:あとの文言",
        ],
    );
    source_case(
        "native/ui/src/a.rs",
        r###"#![cfg(test)]
const A: &str = "試験のファイル";
"###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
}
// Rust: a cfg that also holds outside tests is read
#[test]
fn mixed_cfg() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        #[cfg(any(test, windows))]
        fn on_windows_too() -> &'static str { "試験の外でも出る" }
        #[cfg(any(test, feature = "testing"))]
        const SHARED: &str = "機能でも出る";
        #[cfg(any(test))]
        const ONLY: &str = "試験だけの定数";
        #[cfg(all(unix, any(test, all(test, debug_assertions))))]
        const NESTED: &str = "入れ子でも試験だけ";
        #[cfg(all(test, not(windows)))]
        const NOT_WINDOWS: &str = "ほかのOSの試験";
        #[cfg(all(unix, not(test)))]
        const RELEASED: &str = "製品の文言";
        #[cfg_attr(test, allow(dead_code))]
        const ATTR: &str = "属性だけ";
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[
            "3:47:rust-text:試験の外でも出る",
            "5:30:rust-text:機能でも出る",
            "13:32:rust-text:製品の文言",
            "15:28:rust-text:属性だけ",
        ],
    );
}
// Rust: a test-only match arm, field or variant ends at its comma
#[test]
fn test_arms_and_fields() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        fn label(kind: Kind) -> &'static str {
            match kind {
                #[cfg(test)]
                Kind::Fake => "試験の腕",
                Kind::Real => "本物の腕",
                #[cfg(test)]
                Kind::Block => { "試験のブロック" }
                Kind::Chosen => if kind.on() { "入" } else { "切" },
                #[cfg(test)]
                Kind::Either => if kind.on() { "試験の入" } else { "試験の切" },
                Kind::Last => "最後の腕",
            }
        }
        const LABELS: Labels = Labels {
            #[cfg(test)]
            fake: "試験の欄",
            real: "本物の欄",
        };
        #[cfg(test)]
        fn generic<A, B>(a: A, b: B) -> &'static str { "試験の関数" }
        const AFTER: &str = "あとの文言";
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[
            "6:31:rust-text:本物の腕",
            "9:48:rust-text:入",
            "9:61:rust-text:切",
            "12:31:rust-text:最後の腕",
            "18:19:rust-text:本物の欄",
            "22:29:rust-text:あとの文言",
        ],
    );
}
// Rust: a test-only match arm with a struct pattern runs to the end of its value
#[test]
fn struct_patterns() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        fn label(kind: Kind) -> &'static str {
            match kind {
                #[cfg(test)]
                Kind::Named { name: _ } => "試験の腕",
                Kind::Real => "本物の腕",
                #[cfg(test)]
                Kind::Block { .. } => { "試験のブロック" }
                Kind::Chosen { on } => if on { "入" } else { "切" },
                #[cfg(test)]
                Kind::A { .. } | Kind::B { inner: Inner { .. } } if kind.on() => "試験の組",
                Kind::Next => "次の腕",
                #[cfg(test)]
                Kind::Built { .. } => Label { text: "試験の構造体" }.text,
                Kind::After => "あとの腕",
                #[cfg(test)]
                Kind::Last { .. } => "試験の最後"
            }
        }
        enum Kind {
            #[cfg(test)]
            Fake { label: &'static str },
            Real,
        }
        const AFTER: &str = "あとの文言";
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[
            "6:31:rust-text:本物の腕",
            "9:48:rust-text:入",
            "9:61:rust-text:切",
            "12:31:rust-text:次の腕",
            "15:32:rust-text:あとの腕",
            "25:29:rust-text:あとの文言",
        ],
    );
}
// Rust: #![cfg(test)] inside a module covers that module only
#[test]
fn module_cfg() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        const BEFORE: &str = "前の文言";
        mod checks {
            #![cfg(test)]
            const INSIDE: &str = "試験のモジュール";
            mod deeper { const DEEPER: &str = "その中"; }
        }
        mod shown {
            #![allow(dead_code)]
            const SHOWN: &str = "出る文言";
        }
        fn view(ui: &mut Ui<'_>) { ui.text("Shown after it"); }
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[
            "2:30:rust-text:前の文言",
            "10:33:rust-text:出る文言",
            "12:44:rust-call:text:Shown after it",
        ],
    );
    source_case(
        "native/ui/src/a.rs",
        r###"#![cfg(test)]
mod a { const A: &str = "試験"; }
const B: &str = "試験";
"###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
}
// Rust: i18n-exempt comments with a reason are allowed
#[test]
fn rust_exemptions() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        // i18n-exempt: a font's own name
        const MEIRYO: &str = "メイリオ";
        const STILL: &str = "まだ直書き";
        const SAME_LINE: &str = "同じ行"; // i18n-exempt: sample text for measuring glyphs
        const NEXT: &str = "次の行";
        // i18n-exempt-start: font names
        const A: &str = "游ゴシック";
        const B: &str = "ヒラギノ";
        // i18n-exempt-end
        // i18n-exempt
        const NO_REASON: &str = "理由なし";
    "###,
        false,
        &["ASTAROT", "TTS"],
        &["11:9: i18n-exempt needs a reason: // i18n-exempt: <why this text is not translated>"],
        &[
            "4:29:rust-text:まだ直書き",
            "6:28:rust-text:次の行",
            "12:33:rust-text:理由なし",
        ],
    );
    source_case(
        "native/ui/src/a.rs",
        r###"// i18n-exempt-start: open
"###,
        false,
        &["ASTAROT", "TTS"],
        &["1:1: i18n-exempt-start without i18n-exempt-end"],
        &[],
    );
}
// Rust: keys named as strings must exist
#[test]
fn rust_key_names() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        fn keys() {
            Key::find("main.title"); Key::find("main.files"); Key::find("main.missing"); Key::find("main");
            let lists = ["main.list", "voice", "voice.gone"];
            let file = "voice.pth"; let other = "config.toml"; let unknown = "nope.title";
            Key::find("nope.title");
        }
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[
            r###"3:73: translation key "main.missing" is not defined in the reference locale"###,
            r###"3:100: translation key "main" names a group of keys, not one text"###,
            r###"4:48: translation key "voice.gone" is not defined in the reference locale"###,
            r###"6:23: translation key "nope.title" is not defined in the reference locale"###,
        ],
        &[],
    );
    source_case(
        "native/ui/src/a.rs",
        r###"fn f() { Key::find("main.list"); }"###,
        false,
        &["ASTAROT", "TTS"],
        &[r###"1:20: translation key "main.list" names a group of keys, not one text"###],
        &[],
    );
}
// Rust: Key::find takes the base of a plural, not one of its forms
#[test]
fn plural_base_only() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        fn keys(flag: bool) {
            Key::find("main.files"); Key::find("main.jump_other"); Key::find("main.lone_one");
            Key::find("main.files_one"); Key::find("main.files_other");
            Key::find(if flag { "main.files_one" } else { "main.files" });
            Key::find("main.files_few");
        }
    "###,
        true,
        &[],
        &[
            r###"4:23: translation key "main.files_one" is one form of the plural "main.files"; Key::find takes "main.files""###,
            r###"4:52: translation key "main.files_other" is one form of the plural "main.files"; Key::find takes "main.files""###,
            r###"5:33: translation key "main.files_one" is one form of the plural "main.files"; Key::find takes "main.files""###,
            r###"6:23: translation key "main.files_few" is not defined in the reference locale"###,
        ],
        &[],
    );
    source_case(
        "src-ui/A.jsx",
        r###"t("main.files_one"); t("main.files"); t("main.jump_other"); t("main.files_few");"###,
        true,
        &[],
        &[r###"1:63: translation key "main.files_few" is not defined in the reference locale"###],
        &[],
    );
}
// Rust: the argument of Key::find is a key whatever it looks like
#[test]
fn strict_lookup() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        fn keys() {
            Key::find("missing"); Key::find("main"); Key::find("voice.pth"); Key::find("Not A Key");
            Key::find("main.title"); Key::find("");
            let plain = ["missing", "Not A Key"];
        }
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[
            r###"3:23: translation key "missing" is not defined in the reference locale"###,
            r###"3:45: translation key "main" names a group of keys, not one text"###,
            r###"3:64: translation key "voice.pth" is not defined in the reference locale"###,
            r###"3:88: translation key "Not A Key" is not defined in the reference locale"###,
            r###"4:48: translation key "" is not defined in the reference locale"###,
        ],
        &[],
    );
}
// Rust: Key::find checks a key behind parentheses and branches
#[test]
fn grouped_keys() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        fn keys(flag: bool, kind: Kind, code: &str) {
            Key::find(if flag { "nope.title" } else { "main.title" });
            Key::find(("gone"));
            Key::find(match kind { Kind::A => "voice.ok", Kind::B => { "voice.gone" } _ => "main.files" });
            Key::find(if code == "nope.code" { "main.title" } else if "nope.other" != code { "voice.ok" } else { "main.absent" });
            Key::find(match code { "nope.pattern" | "nope.second" => "main.title", _ => "voice.ok" });
            Key::find(&format!("nope.{code}"));
            Key::find(code.strip_prefix("nope.prefix").unwrap_or("nope.argument"));
            Key::find(lookup(|name| { "nope.closure" }));
            let later = if flag { "nope.later" } else { "main.title" };
        }
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[
            r###"3:33: translation key "nope.title" is not defined in the reference locale"###,
            r###"4:24: translation key "gone" is not defined in the reference locale"###,
            r###"5:72: translation key "voice.gone" is not defined in the reference locale"###,
            r###"6:114: translation key "main.absent" is not defined in the reference locale"###,
        ],
        &[],
    );
}
// Rust: a test-only const, static or let runs to its semicolon
#[test]
fn test_initializers() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        #[cfg(test)]
        const TEXT: &str = if true { "試験A" } else { "試験B" };
        #[cfg(test)]
        pub(crate) static TABLE: [&str; 2] = match 1 { 1 => { ["試験C", "試験D"] } _ => ["試験E", "試験F"] };
        fn view(ui: &mut Ui<'_>, kind: Kind) {
            #[cfg(test)]
            let label = if kind.on() { "試験G" } else if kind.off() { "試験H" } else { "試験I" };
            ui.text("本番の文言");
        }
        #[cfg(test)]
        pub const fn helper() -> &'static str { "試験J" }
        const AFTER: &str = "あとの文言";
        #[cfg(test)]
        const unsafe fn other() -> &'static str { "試験K" }
        fn last() -> &'static str { "最後の文言" }
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[
            "9:21:rust-text:本番の文言",
            "13:29:rust-text:あとの文言",
            "16:37:rust-text:最後の文言",
        ],
    );
}
// Rust: Key::find checks the results of a match, not its patterns
#[test]
fn match_values() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        fn keys(code: &str, enabled: bool, name: Option<&str>) {
            Key::find(match (code, enabled) { ("not a key", true) => "main.title", _ => "voice.ok" });
            Key::find(match (code, enabled) {
                ("still not", _) | (_, true) => "main.gone",
                (other, _) if other == "nor this" || known(other, "nor that") => { "voice.gone" }
                ("last pattern", false) => if enabled { "nope.branch" } else { "voice.ok" },
                _ => "main.absent",
            });
            Key::find(match name { Some("wrapped") => "nope.result", Some(["in", "a list"]) => ("gone"), _ => "voice.ok" });
        }
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[
            r###"5:49: translation key "main.gone" is not defined in the reference locale"###,
            r###"6:84: translation key "voice.gone" is not defined in the reference locale"###,
            r###"7:57: translation key "nope.branch" is not defined in the reference locale"###,
            r###"8:22: translation key "main.absent" is not defined in the reference locale"###,
            r###"10:55: translation key "nope.result" is not defined in the reference locale"###,
            r###"10:97: translation key "gone" is not defined in the reference locale"###,
        ],
        &[],
    );
}
// Rust: a literal that looks like a key is not one where it is only compared or matched
#[test]
fn comparisons_and_patterns() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        fn keys(code: &str, kind: Kind, name: Option<&str>) {
            Key::find(match code { "main.absent" => "main.title", _ => "voice.ok" });
            Key::find(match code { "main.first" | "main.second" => "main.gone", _ => "voice.ok" });
            let text = match name { Some("main.wrapped") => "main.nope", Some(["main.in", "main.list"]) => "voice.ok", _ => "voice.none" };
            match kind { Kind::Named { code: "main.field" } => {} Kind::Other(other) if other == "main.guard" || known(other, "main.argument") => {} _ => {} }
            if code == "main.equal" || "main.reversed" != code {}
            while next() != "main.loop" {}
            if let Some("main.letpattern") = name { use_key("main.inlet"); }
            if lookup("main.called").is_some() {}
            const CODES: [&str; 2] = ["main.title", "main.listed"];
            let picked = "main.picked";
            let closure = |_| "main.closure";
            fn tail() -> &'static str { "main.tail" }
            let later = match code { "main.before" => 1, _ => 2 }; let after = "main.after";
        }
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[
            r###"4:68: translation key "main.gone" is not defined in the reference locale"###,
            r###"5:61: translation key "main.nope" is not defined in the reference locale"###,
            r###"5:125: translation key "voice.none" is not defined in the reference locale"###,
            r###"6:127: translation key "main.argument" is not defined in the reference locale"###,
            r###"9:61: translation key "main.inlet" is not defined in the reference locale"###,
            r###"10:23: translation key "main.called" is not defined in the reference locale"###,
            r###"11:53: translation key "main.listed" is not defined in the reference locale"###,
            r###"12:26: translation key "main.picked" is not defined in the reference locale"###,
            r###"13:31: translation key "main.closure" is not defined in the reference locale"###,
            r###"14:41: translation key "main.tail" is not defined in the reference locale"###,
            r###"15:80: translation key "main.after" is not defined in the reference locale"###,
        ],
        &[],
    );
}
// Rust: Key::find checks what a block gives, not what it sets on the way
#[test]
fn block_results() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        fn keys(flag: bool) {
            Key::find({ let _note = "not a key"; "main.title" });
            Key::find({ let _note = ("not a key"); if flag { "nope.block" } else { "voice.ok" } });
            Key::find({
                let picked = if flag { "not a result" } else { "nor this" };
                let list = ["nor", "these"];
                note(picked);
                match flag { true => { let inner = "not this either"; "main.gone" } false => "voice.ok" }
            });
            Key::find({ "nope.only" });
        }
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[
            r###"4:62: translation key "nope.block" is not defined in the reference locale"###,
            r###"9:71: translation key "main.gone" is not defined in the reference locale"###,
            r###"11:25: translation key "nope.only" is not defined in the reference locale"###,
        ],
        &[],
    );
}
// Rust: a literal a condition or a pattern compares with is not text of the call
#[test]
fn widget_conditions() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        fn view(ui: &mut Ui<'_>, status: &str, kind: Kind) {
            ui.text(if status == "not ready" { "Still waiting" } else { "Now ready" });
            ui.label(if "not done" != status { "Still working" } else { "All done" });
            ui.text(match status {
                "not ready" | "not set" => "Please wait",
                other if other == "not known" => "Not known",
                _ => "Now ready",
            });
            ui.text(match kind { Kind::Named { name: "exact name" } => "Has a name", Kind::Other(Some("exact other")) => "Other one", _ => "No name" });
            if ui.button("Click here").clicked() { ui.text("Was clicked"); }
            while ui.checkbox(&mut on, "Keep going") { ui.label(format!("Round {n}")); }
            match ui.button("Press here") { Pressed if ui.confirm("Really press") => ui.text("Was pressed"), _ => {} }
            ui.text({ let note = "Not shown"; ui.label("Shown inside"); "Shown last" });
            ui.tooltip(|| "From a closure");
            ui.text(if let Kind::Named { name: "exact name" } = kind { "Named so" } else { "Named other" });
            if status == "状態の比較" {}
        }
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[
            "3:48:rust-call:text:Still waiting",
            "3:73:rust-call:text:Now ready",
            "4:48:rust-call:label:Still working",
            "4:73:rust-call:label:All done",
            "6:44:rust-call:text:Please wait",
            "7:50:rust-call:text:Not known",
            "8:22:rust-call:text:Now ready",
            "10:72:rust-call:text:Has a name",
            "10:122:rust-call:text:Other one",
            "10:140:rust-call:text:No name",
            "11:26:rust-call:button:Click here",
            "11:60:rust-call:text:Was clicked",
            "12:40:rust-call:checkbox:Keep going",
            "12:73:rust-call:label:Round {n}",
            "13:29:rust-call:button:Press here",
            "13:67:rust-call:confirm:Really press",
            "13:94:rust-call:text:Was pressed",
            "14:56:rust-call:label:Shown inside",
            "14:73:rust-call:text:Shown last",
            "15:27:rust-call:tooltip:From a closure",
            "16:72:rust-call:text:Named so",
            "16:92:rust-call:text:Named other",
            "17:26:rust-text:状態の比較",
        ],
    );
}
// Rust: a lower-case word is text where a call takes its label
#[test]
fn lowercase_labels() {
    source_case(
        "native/ui/src/a.rs",
        r###"
        fn view(ui: &mut Ui<'_>, theme: &SegalTheme, on: &mut bool, kind: Kind) {
            ui.button("start"); ui.button("Start");
            ui.text("ready").tooltip("stop"); ui.heading(format!("saved"));
            ui.switch(on, "mute"); ui.checkbox(on, "send"); ui.radio(&mut kind, Kind::A, "fast");
            ui.tooltip(&response, "copy"); ui.toast("sent").action("undo", Undo);
            setting_row(ui, theme, "volume", Some("loudness"), |ui, extra| {});
            section_header(ui, theme, if *on { "routes" } else { "voice" }, None);
            status_readout(ui, theme, ReadoutTone::Ok, "running"); toast(ui, ToastTone::Info, "done");
            group.item("left", "west"); accordion.item("general"); ui.field("name");
            ui.alert_dialog("delete-voice", "delete"); rich.link("docs", "docs-link");
            painter.text(font, (0.0, 0.0), "drawn", color); ui.text(["first", "second"][n]);
            ui.button("ASTAROT"); ui.button("ms"); ui.button("{count} ms"); ui.button("save_id"); ui.button("sign-in"); ui.text("docs/a.md");
            f.debug_struct("View").field("bytes", &self.len()).field("offset", &self.offset);
            ui.text(&config["preset"]); ui.text(&config["Preset Name"][0]); ui.text(names()["shown"]);
            ui.text(config.read("lookup")); ui.button(icon("play"));
            ui.error("code"); ui.label("plain"); ui.title("one", "two"); setting_row("volume");
            ui.toast("saved_id", extra); ui.checkbox("checkbox-id", on);
        }
    "###,
        false,
        &["ASTAROT", "ms"],
        &[],
        &[
            "3:23:rust-call:button:start",
            "3:43:rust-call:button:Start",
            "4:21:rust-call:text:ready",
            "4:38:rust-call:tooltip:stop",
            "4:66:rust-call:heading:saved",
            "5:27:rust-call:switch:mute",
            "5:52:rust-call:checkbox:send",
            "5:90:rust-call:radio:fast",
            "6:35:rust-call:tooltip:copy",
            "6:53:rust-call:toast:sent",
            "6:68:rust-call:action:undo",
            "7:36:rust-call:setting_row:volume",
            "7:51:rust-call:setting_row:loudness",
            "8:48:rust-call:section_header:routes",
            "8:66:rust-call:section_header:voice",
            "9:56:rust-call:status_readout:running",
            "9:95:rust-call:toast:done",
            "10:32:rust-call:item:west",
            "10:56:rust-call:item:general",
            "10:77:rust-call:field:name",
            "11:45:rust-call:alert_dialog:delete",
            "11:66:rust-call:link:docs",
            "12:44:rust-call:text:drawn",
            "12:70:rust-call:text:first",
            "12:79:rust-call:text:second",
        ],
    );
}
// Rust: a Unicode escape that is not closed is an error, and the scan goes on
#[test]
fn truncated_escapes() {
    source_case(
        "native/ui/src/a.rs",
        r###"const A: &str = "\u{3042"###,
        false,
        &["ASTAROT", "TTS"],
        &[r###"1:18: \u{ is not a Unicode escape: it needs 1 to 6 hex digits and a "}""###],
        &[],
    );
    source_case(
        "native/ui/src/a.rs",
        r###"
        const A: &str = "\u{3042";
        const B: &str = "あとの文言";
        fn f() { g("\u{110000}", "\u{}", "\u{zz}", "\u"); }
        const C: &str = "\u{30_42}\u{1F600}の文言";
    "###,
        false,
        &["ASTAROT", "TTS"],
        &[
            r###"2:26: \u{ is not a Unicode escape: it needs 1 to 6 hex digits and a "}""###,
            r###"4:21: \u{ is not a Unicode escape: it needs 1 to 6 hex digits and a "}""###,
            r###"4:35: \u{ is not a Unicode escape: it needs 1 to 6 hex digits and a "}""###,
            r###"4:43: \u{ is not a Unicode escape: it needs 1 to 6 hex digits and a "}""###,
            r###"4:53: \u{ is not a Unicode escape: it needs 1 to 6 hex digits and a "}""###,
        ],
        &["3:25:rust-text:あとの文言", "5:25:rust-text:あ😀の文言"],
    );
    source_case(
        "native/ui/src/a.rs",
        r###"const A: u8 = "abc"###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
    source_case(
        "native/ui/src/a.rs",
        r###"const A: u8 = "abc\"###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
    source_case(
        "native/ui/src/a.rs",
        r###"const A: u8 = "\x4"###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
    source_case(
        "native/ui/src/a.rs",
        r###"const A: u8 = r#"abc"###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
    source_case(
        "native/ui/src/a.rs",
        r###"const A: u8 = b"abc"###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
    source_case(
        "native/ui/src/a.rs",
        "const A: u8 = b'a",
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
    source_case(
        "native/ui/src/a.rs",
        r###"const A: u8 = b'\"###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
    source_case(
        "native/ui/src/a.rs",
        r###"const A: u8 = '\"###,
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
    source_case(
        "native/ui/src/a.rs",
        "const A: u8 = 'a",
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
    source_case(
        "native/ui/src/a.rs",
        "const A: u8 = /* a /* b */",
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
    source_case(
        "native/ui/src/a.rs",
        "const A: u8 = // a",
        false,
        &["ASTAROT", "TTS"],
        &[],
        &[],
    );
}
// code, links, URLs, quotes and front matter are not read as prose
#[test]
fn non_prose() {
    document(
        "docs/a.md",
        r###"---
title: サーバ
---
```sh
サーバを起動する
```
`サーバ` は [フォルダー](https://example.com/サーバ) です。
> サーバの話を引用します。
<!-- サーバ -->"###,
        &[],
        &[],
    );
}
// an HTML comment ends at --> or --!>, on its line or a later one
#[test]
fn comment_endings() {
    document(
        "docs/a.md",
        r###"<!-- サーバ --!> サーバ
<!--
サーバ
--!> サーバ
<!-- サーバ
-->
サーバ"###,
        &[],
        &[
            "1:15:ja-long-vowel-er:サーバ",
            "4:6:ja-long-vowel-er:サーバ",
            "7:1:ja-long-vowel-er:サーバ",
        ],
    );
}
// an exempt marker leaves out its lines and needs a reason
#[test]
fn exemptions() {
    document(
        "docs/a.md",
        r###"<!-- writing-exempt-start: examples of what to avoid -->
| サーバ | サーバー |
<!-- writing-exempt-end -->
<!-- writing-exempt: quotes the wrong form -->
「メモリー」とは書きません。
<!-- writing-exempt-start -->
サーバ"###,
        &[
            "6:1: Invalid writing-exempt marker. Reviewers need to know why the check skips text. Use <!-- writing-exempt: bad example --> for one line, or wrap a block in <!-- writing-exempt-start: bad examples --> and <!-- writing-exempt-end --> (docs/development.md#checking-prose-docswriting).",
        ],
        &["7:1:ja-long-vowel-er:サーバ"],
    );
}
// a marker written as inline code is text, not a marker
#[test]
fn inline_markers() {
    document(
        "docs/a.md",
        r###"目印は `<!-- writing-exempt-start: 理由 -->` と書きます。
サーバ"###,
        &[],
        &["2:1:ja-long-vowel-er:サーバ"],
    );
}
// a marker at the end of a line leaves out that line only
#[test]
fn trailing_markers() {
    document(
        "docs/a.md",
        r###"| サーバ | サーバー | <!-- writing-exempt: the wrong form, as an example -->
サーバ"###,
        &[],
        &["2:1:ja-long-vowel-er:サーバ"],
    );
}
// Japanese rules read Japanese lines, English rules read English lines
#[test]
fn language_choice() {
    document(
        "docs/a.md",
        "サーバの設定を保存することができます。",
        &[],
        &[
            "1:10:ja-roundabout:することができ",
            "1:1:ja-long-vowel-er:サーバ",
        ],
    );
    document(
        "docs/a.md",
        "The server is robust.",
        &[],
        &["1:15:en-promotional:robust"],
    );
    document("docs/a.md", "robust という語を使います。", &[], &[]);
}
// the long vowel rules follow the guideline's lists
#[test]
fn long_vowels() {
    document(
        "docs/a.md",
        "サーバー、フォルダー、ユーザビリティ、メモリを使います。",
        &[],
        &[],
    );
    document(
        "docs/a.md",
        "サーバ側のメモリーを使います。",
        &[],
        &[
            "1:1:ja-long-vowel-er:サーバ",
            "1:6:ja-long-vowel-y:メモリー",
        ],
    );
}
// words a kanji is right for are not flagged as kana words
#[test]
fn kanji() {
    document(
        "docs/a.md",
        "変更に合わせて、同等の起動時刻を使います。",
        &[],
        &[],
    );
    document(
        "docs/a.md",
        "次の通り、他のアプリ等を閉じて下さい。",
        &[],
        &[
            "1:1:ja-kana-words:次の通り",
            "1:6:ja-kana-words:他の",
            "1:11:ja-kana-words:等",
            "1:16:ja-kana-words:下さい",
        ],
    );
}
// a dash alone in a table cell is an empty cell, not a dash
#[test]
fn table_dashes() {
    document("docs/a.md", "| 項目 | — |", &[], &[]);
    document(
        "docs/a.md",
        "設定を保存します——すぐに。",
        &[],
        &["1:9:ja-dash:—", "1:10:ja-dash:—"],
    );
    document(
        "docs/a.md",
        r###"| item | – |
| range | 1–3 |"###,
        &[],
        &[],
    );
    document(
        "docs/a.md",
        "It saves – then stops.",
        &[],
        &["1:10:en-dash:–"],
    );
}
// user-facing rules read only user-facing text
#[test]
fn audience() {
    for path in [
        "site/ja/guide/install.mdx",
        "locales/ja.yml",
        "docs/release-notes/0.6.0.md",
    ] {
        assert!(writing::user(path))
    }
    for path in ["docs/release-notes/README.md", "docs/development.md"] {
        assert!(!writing::user(path))
    }
    document(
        "site/ja/a.md",
        "このPCで ASTAROT を動かします。",
        &[],
        &[
            "1:1:ja-this-pc:このPC",
            "1:5:ja-latin-spacing:で A",
            "1:13:ja-latin-spacing:T を",
        ],
    );
    document("docs/a.md", "このPCで ASTAROT を動かします。", &[], &[]);
    document(
        "site/en/a.md",
        "Click Save, e.g. on this PC.",
        &[],
        &[
            "1:13:en-eg-ie:e.g.",
            "1:21:en-this-pc:this PC",
            "1:1:en-click:Click",
        ],
    );
}
// a heading with both languages puts English first
#[test]
fn heading_order() {
    document("docs/a.md", "## Summary / 概要", &[], &[]);
    document(
        "docs/a.md",
        "## 概要 / Summary",
        &[],
        &["1:4:both-language-order:概要 / Su"],
    );
    document("docs/a.md", "| 大きさ / SHA-256 |", &[], &[]);
}
// emoji: none, but release notes decide for themselves and © is no emoji
#[test]
fn emoji() {
    document("docs/a.md", "保存しました 🎉", &[], &["1:8:emoji:🎉"]);
    document(
        "docs/release-notes/0.6.0.md",
        "## 🔒 プライバシー",
        &[],
        &[],
    );
    document("docs/a.md", "VRChat © VRChat Inc.", &[], &[]);
}
// a question mark is fine in a UI confirmation, not in a document
#[test]
fn confirmation_question() {
    document(
        "locales/ja.yml",
        r###"title: "変更を破棄しますか？""###,
        &[],
        &[],
    );
    document("docs/a.md", "どうしますか？", &[], &["1:7:ja-question:？"]);
}
// release notes: a sentence with four or more commas outside brackets is flagged
#[test]
fn commas() {
    document(
        "docs/release-notes/0.9.0.md",
        "設定、ログ、モデル、辞書、資格情報を引き継ぎます。",
        &[],
        &["1:1:ja-release-notes-commas:設定、ログ、モデル、辞書、資格情報を引き継ぎます。"],
    );
    document(
        "docs/release-notes/0.9.0.md",
        "6つのプリセット（Dark Plum、Midnight、Lagoon、Forest、Rose）から選べます。",
        &[],
        &[],
    );
    document(
        "docs/a.md",
        "設定、ログ、モデル、辞書、資格情報を引き継ぎます。",
        &[],
        &[],
    );
    document(
        "docs/release-notes/README.md",
        "設定、ログ、モデル、辞書、資格情報を引き継ぎます。",
        &[],
        &[],
    );
}
// release notes: a comma after a short topic is flagged, one after a condition is not
#[test]
fn topic_pause() {
    document(
        "docs/release-notes/0.9.0.md",
        "Windowsでは、仮想ケーブルを使います。",
        &[],
        &["1:1:ja-release-notes-pause-comma:Windowsでは、"],
    );
    document(
        "docs/release-notes/0.9.0.md",
        "- `xdg-open`は、ホストのものを使います。",
        &[],
        &["1:1:ja-release-notes-pause-comma:Xは、"],
    );
    document(
        "docs/release-notes/0.9.0.md",
        "手で置いていた場合は、置き換えてください。",
        &[],
        &[],
    );
    document(
        "docs/release-notes/0.9.0.md",
        "見つからないときは、既定のフォルダーに保存します。",
        &[],
        &[],
    );
    document(
        "docs/release-notes/0.9.0.md",
        "設定を変えると、すぐに反映されます。",
        &[],
        &[],
    );
    document(
        "docs/release-notes/0.9.0.md",
        "GPUで変換するには、実行環境を取得します。",
        &[],
        &[],
    );
    document(
        "docs/release-notes/0.9.0.md",
        "設定によっては、時間がかかります。",
        &[],
        &[],
    );
    document(
        "docs/release-notes/0.9.0.md",
        "この説明は、見出しの横に移しました。",
        &[],
        &["1:1:ja-release-notes-pause-comma:この説明は、"],
    );
}
// release notes: a paragraph is one line, with one blank line between blocks
#[test]
fn line_breaks() {
    document(
        "docs/release-notes/0.9.0.md",
        r###"# ASTAROT 0.9.0

一文目です。
二文目です。"###,
        &[],
        &["4:1:release-notes-breaks:段落の途中の改行"],
    );
    document(
        "docs/release-notes/0.9.0.md",
        r###"## 🎨 題
本文です。"###,
        &[],
        &["1:1:release-notes-breaks:見出しのあとに空行がない"],
    );
    document(
        "docs/release-notes/0.9.0.md",
        r###"本文です。
## 🎨 題
"###,
        &[],
        &["2:1:release-notes-breaks:見出しの前に空行がない"],
    );
    document(
        "docs/release-notes/0.9.0.md",
        r###"本文です。


次です。"###,
        &[],
        &["3:1:release-notes-breaks:空行が2つ続く"],
    );
    document(
        "docs/release-notes/0.9.0.md",
        "本文です。  ",
        &[],
        &["1:6:release-notes-breaks:行末の空白"],
    );
    document(
        "docs/release-notes/0.9.0.md",
        "次のとおりです：",
        &[],
        &[
            "1:8:ja-colon-line-end:：",
            "1:8:release-notes-breaks:行末の「：」",
        ],
    );
    document(
        "docs/release-notes/0.9.0.md",
        r###"本文です。

- 一つ目
- 二つ目

| a | b |
|---|---|

```sh
a
b
```

---"###,
        &[],
        &[],
    );
    document(
        "docs/a.md",
        r###"一文目です。
二文目です。"###,
        &[],
        &[],
    );
}
// only the release notes' line breaks fail; the other rules warn (decision of 2026-12-02)
#[test]
fn severity() {
    for kind in [
        "ja-terms",
        "en-british",
        "ja-long-vowel-er",
        "en-contraction",
        "emoji",
        "ja-release-notes-commas",
    ] {
        assert_eq!(level(&Finding::default().rule(kind, ""), true), "warning")
    }
    assert_eq!(
        level(&Finding::default().rule("release-notes-breaks", ""), true),
        "error"
    );
    document(
        "docs/release-notes/0.9.0.md",
        r###"一文目です。
二文目です。"###,
        &[],
        &["2:1:release-notes-breaks:段落の途中の改行"],
    );
    document(
        "docs/a.md",
        "サーバのデフォルト",
        &[],
        &["1:1:ja-long-vowel-er:サーバ", "1:5:ja-terms:デフォルト"],
    );
}
// the form of an exemption is an error, whatever the rule
#[test]
fn invalid_exemptions() {
    document(
        "docs/a.md",
        r###"<!-- writing-exempt-start: 例 -->
サーバ"###,
        &[
            "2:1: Unclosed writing-exempt-start. The check skips the rest of the document. Add <!-- writing-exempt-end --> on its own line after the last exempt line (docs/development.md#checking-prose-docswriting).",
        ],
        &[],
    );
}

#[test]
fn only_new_or_removed_text_changes_the_baseline() {
    let item = |s: &str, line| Finding::at("src-ui/A.jsx", line, 1, "").rule("jsx-text", s);
    let base = counts(&[item("Old", 1), item("Gone", 1)]);
    assert_eq!(base["src-ui/A.jsx"]["jsx-text|Gone"], 1);
    let mut scan = Scan::default();
    scan.findings.extend([item("Old", 9), item("New", 10)]);
    let problems = compare(&scan, &base, false);
    assert_eq!(problems.len(), 2);
    assert_eq!(problems[0].text, "New");
    assert!(problems[1].message.contains("Gone"));
    scan.findings = vec![item("Old", 1), item("Old", 2)];
    assert_eq!(
        compare(&scan, &base, false)
            .iter()
            .filter(|x| x.kind == "jsx-text")
            .count(),
        2
    );
}
#[test]
fn every_exception_needs_a_reason() {
    let ex = exceptions(
        "x",
        "terms:\n  - text: ASTAROT\n    reason: product name\n  - text: Foo\npaths: []\n",
        false,
    )
    .unwrap();
    assert_eq!(ex.terms, ["ASTAROT"]);
    assert_eq!(ex.errors.len(), 1);
}
#[test]
fn nearest_key_line() {
    let y = "# note\na:\n    title: \"T\"\n    search:\n        label: \"L\"\n        requires: \"R: {{name}}\"\nb:\n    requires: \"X\"";
    assert_eq!(locale::line_of(y, "a.search.requires"), 6);
    assert_eq!(locale::line_of(y, "b.requires"), 8);
    assert_eq!(locale::line_of(y, "a.search.gone"), 4);
}
#[test]
fn whole_terms() {
    let terms = source::Terms::new(vec!["ms".into(), "VRChat".into()]);
    for text in ["120 ms", "VRChat", "→ 0.5"] {
        assert!(!terms.needs(text))
    }
    for text in ["items", "VRChat settings"] {
        assert!(terms.needs(text))
    }
}
#[test]
fn tokens_keep_strings_comments_and_lifetimes_apart() {
    let code = r###"fn f<'a>(x: &'a str) { g("a\"b", r"c\d", r##"e"#f"##, '"', '\'', b'"', b'\'', "\u{3042}\n"); } // "g"
"###;
    let mut p = tree_sitter::Parser::new();
    p.set_language(&tree_sitter_rust::LANGUAGE.into()).unwrap();
    let tree = p.parse(code, None).unwrap();
    let mut values = vec![];
    let mut comments = vec![];
    source::visit(tree.root_node(), &mut |n| {
        let raw = source::text(n, code);
        match n.kind() {
            "string_literal" | "raw_string_literal" => values.push(rust::decode(raw)),
            "line_comment" => comments.push(&raw[2..]),
            _ => {}
        }
        true
    });
    assert_eq!(values, ["a\"b", "c\\d", "e\"#f", "あ\n"]);
    assert_eq!(comments, [" \"g\""]);
}
#[test]
fn prose_values_and_container_titles() {
    document(
        "locales/ja.yml",
        "a:\n  b: \"サーバの設定\"\n  # サーバ\n  c: |\n",
        &[],
        &["2:7:ja-long-vowel-er:サーバ"],
    );
    let text = writing::inline("::: warning サーバ", true);
    assert!(text.contains("サーバ"));
    assert!(!text.contains("warning"));
}
#[test]
fn excepted_paths_and_inventory() {
    let ex = exceptions("x", "paths:\n  - path: CHANGELOG.md\n", true).unwrap();
    assert_eq!(ex.errors.len(), 1);
    assert!(
        re!(r"CHANGELOG\.md.*why.*path and reason.*docs/development\.md")
            .is_match(&ex.errors[0].message)
    );
    assert_eq!(level(&ex.errors[0], true), "error");
    let f = |file, kind| Finding::at(file, 1, 1, "").rule(kind, "");
    assert_eq!(
        inventory(
            &[
                f("docs/spec/a.md", "x"),
                f("docs/spec/b.md", "x"),
                f("AGENTS.md", "y")
            ],
            true
        ),
        [
            vec![("x".into(), 2), ("y".into(), 1)],
            vec![("docs/spec".into(), 2), ("AGENTS.md".into(), 1)]
        ]
    );
}
#[test]
fn baseline_severity() {
    let terms = Finding::at("docs/a.md", 1, 1, "ja-terms").rule("ja-terms", "デフォルト");
    let br = Finding::at("docs/release-notes/0.9.0.md", 1, 1, "release-notes-breaks")
        .rule("release-notes-breaks", "行末の空白");
    let mut scan = Scan::default();
    scan.findings.extend([terms.clone(), br.clone()]);
    let old = counts(&[terms.clone(), terms.clone(), br.clone()]);
    let problems = compare(&scan, &old, true);
    assert_eq!(problems[0].file, "docs/a.md");
    assert!(
        problems[0]
            .message
            .starts_with("fixed 1 × ja-terms [デフォルト]: below the baseline")
    );
    assert_eq!(
        verdict(&problems, "2 documents"),
        (
            "writing gate: 2 documents passed with 1 warning(s)".into(),
            0
        )
    );
    scan.findings.extend([terms.clone(), terms, br]);
    assert_eq!(
        verdict(&compare(&scan, &old, true), "2 documents"),
        (
            "writing gate: 2 error(s) and 3 warning(s) in 2 documents".into(),
            1
        )
    );
    assert_eq!(
        verdict(&[], "2 documents"),
        ("writing gate: 2 documents passed".into(), 0)
    );
}
#[test]
fn baseline_rewrite_lists_increases() {
    let old =
        serde_json::from_str(r#"{"docs/a.md":{"ja-terms|デフォルト":1,"en-british|colour":2}}"#)
            .unwrap();
    let a = Finding::at("docs/a.md", 1, 1, "");
    let t = a.clone().rule("ja-terms", "デフォルト");
    let new = counts(&[
        t.clone(),
        t,
        a.rule("en-british", "colour"),
        Finding::at("docs/b.md", 1, 1, "").rule("en-contraction", "don't"),
    ]);
    assert_eq!(
        increases(&new, &old).collect::<Vec<_>>(),
        [
            ("docs/a.md", "ja-terms", "デフォルト", 1),
            ("docs/b.md", "en-contraction", "don't", 1)
        ]
    );
}
#[test]
fn missing_and_broken_baselines() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("old.json");
    assert!(read_counts(&file).unwrap().is_empty());
    fs::write(&file, r#"{"docs/a.md":{"ja-terms|デフォルト":1}}"#).unwrap();
    assert_eq!(
        read_counts(&file).unwrap()["docs/a.md"]["ja-terms|デフォルト"],
        1
    );
    fs::write(&file, r#"{"docs/a.md":{"ja-terms|"#).unwrap();
    assert!(
        read_counts(&file)
            .unwrap_err()
            .to_string()
            .starts_with("the old baseline cannot be read")
    );
    for broken in [
        r#"{"docs/a.md":{"ja-terms|デフォルト":-9223372036854775808}}"#,
        "[]",
        r#"{"docs/a.md":[]}"#,
        r#"{"docs/a.md":{"ja-terms|デフォルト":"1"}}"#,
        r#"{"docs/a.md":{"ja-terms|デフォルト":{"valueOf":1,"toString":1}}}"#,
    ] {
        fs::write(&file, broken).unwrap();
        assert_eq!(
            read_counts(&file).unwrap_err().to_string(),
            "the old baseline does not hold counts per file"
        );
    }
}

// Additional coverage for differences found during the migration review.
#[test]
fn js_escapes_and_commented_arguments() {
    source_case(
        "src-ui/A.tsx",
        r#"t(/* key */ 'main.\x74itle');
t('main.list', /* options */ {returnObjects: true});
t(/* note */ 'missing');
t(`main.\${missing}`);
t(`ma\u{69}n.${id}`);
const x = {label: 'S\x61ve \uD83D\uDE00'};"#,
        false,
        &[],
        &[
            r#"3:14: translation key "missing" is not defined in the reference locale"#,
            r#"4:3: translation key "main.${missing}" is not defined in the reference locale"#,
        ],
        &["6:19:property:label:Save 😀"],
    );
}

#[test]
fn rust_calls_ignore_spacing_and_comments() {
    source_case(
        "native/ui/src/view.rs",
        r#"fn f() {
ui. /* label */ button("Save");
Key :: find("unknown.key");
i18n :: Key /* key */ :: find("unknown.other");
}"#,
        false,
        &[],
        &[
            r#"3:13: translation key "unknown.key" is not defined in the reference locale"#,
            r#"4:31: translation key "unknown.other" is not defined in the reference locale"#,
        ],
        &["2:24:rust-call:button:Save"],
    );
}

#[test]
fn an_exemption_cannot_end_inside_a_word() {
    source_case(
        "src-ui/A.jsx",
        "// i18n-exempt-start: names\nconst a = <div>Save</div>;\n// i18n-exempt-ending",
        false,
        &[],
        &[
            "3:1: i18n-exempt needs a reason: // i18n-exempt: <why this text is not translated>",
            "1:1: i18n-exempt-start without i18n-exempt-end",
        ],
        &["2:16:jsx-text:Save"],
    );
}
#[test]
fn decimal_locale_keys_are_distinct() {
    locales(
        "items: {1.5: First}",
        "items: {2.5: 一番}",
        &[
            "locales/ja.yml items.1.5: missing; locales/en.yml has it",
            "locales/ja.yml items.2.5: not in locales/en.yml (extra key)",
        ],
    );
    assert!(
        locale::check(
            ["items: {1.5: First, '1.5': Second}", "{}"],
            &mut Scan::default()
        )
        .is_err()
    );
}
#[test]
fn exception_groups_must_be_arrays_when_present() {
    for key in ["paths", "terms"] {
        let error = exceptions(
            "x",
            &format!("{key}: {{path: CHANGELOG.md, reason: generated}}"),
            false,
        )
        .err()
        .unwrap();
        assert!(error.to_string().contains(key));
    }
    assert!(exceptions("x", "paths: []", false).is_ok());
}
#[test]
fn baseline_order_keeps_existing_keys_before_sorted_additions() {
    let old: Counts = serde_json::from_str(r#"{"z":{"y":1,"x":1},"b":{},"gone":{}}"#).unwrap();
    let mut new: Counts =
        serde_json::from_str(r#"{"c":{},"b":{},"a":{},"z":{"b":1,"x":2,"y":1,"a":1}}"#).unwrap();
    order_baseline(&mut new, &old);
    assert_eq!(
        serde_json::to_string(&new).unwrap(),
        r#"{"z":{"y":1,"x":2,"a":1,"b":1},"b":{},"a":{},"c":{}}"#
    );
}
#[test]
fn japanese_boundaries_and_utf16_columns() {
    document("a.md", "詳細はhttps://example.org/サーバ", &[], &[]);
    let mut scan = Scan::default();
    writing::document("a.md", "<!-- writing-exempt開始 -->", false, &mut scan);
    assert!(
        scan.errors[0]
            .message
            .starts_with("Invalid writing-exempt marker")
    );
    document(
        "a.md",
        "𠮷 サーバ サーバ",
        &[],
        &["1:4:ja-long-vowel-er:サーバ", "1:8:ja-long-vowel-er:サーバ"],
    );
}

#[test]
fn jsx_attributes_decode_character_references_once_and_keep_backslashes() {
    for file in ["src-ui/A.jsx", "src-ui/A.tsx"] {
        source_case(
            file,
            r#"const a = <span title="&times;" />;
const b = <Trans i18nKey="main&#46;title" />;
const c = <Trans i18nKey='main&#x2e;title' />;
const d = <span title="Save &amp; close&#33; \n &amp;times;" />;
const e = <span title="&#x1F600; &unknown; &apos;" />;
const f = <span title={'Save &amp; close'} />;
const g = <span title="&frac12; &#128512; &#x000041; now" />;
const h = <span title={'Literal &frac12;'} />;"#,
            false,
            &[],
            &[],
            &[
                r"4:23:attribute:title:Save & close! \n &times;",
                "5:23:attribute:title:😀 &unknown; '",
                "6:24:attribute:title:Save &amp; close",
                "7:23:attribute:title:½ 😀 A now",
                "8:24:attribute:title:Literal &frac12;",
            ],
        );
    }
}

#[test]
fn jsx_bare_ampersands_are_text() {
    for file in ["src-ui/A.jsx", "src-ui/A.tsx"] {
        source_case(
            file,
            r#"const a = <span title="AT&T">R&D</span>;"#,
            false,
            &[],
            &[],
            &["1:23:attribute:title:AT&T", "1:30:jsx-text:R&D"],
        );
    }
}

#[test]
fn jsx_recovery_preserves_javascript_operators() {
    for file in ["src-ui/A.jsx", "src-ui/A.tsx"] {
        source_case(
            file,
            r#"const bits = 3, flag1 = 1;
const value = bits &flag1;
const el = value && <span title="&frac12;" />;"#,
            false,
            &[],
            &[],
            &[],
        );
    }
}

#[test]
fn jsx_text_combines_references_until_the_next_element_or_expression() {
    for file in ["src-ui/A.jsx", "src-ui/A.tsx"] {
        source_case(
            file,
            r#"const a = <span>&#83;&#97;&#118;&#101;</span>;
const b = <span>Save &amp; close{n}A&#x42;<b>Hi</b>Now</span>;
const c = <span>
  &nbsp;Save &amp;amp; close</span>;"#,
            false,
            &[],
            &[],
            &[
                "1:17:jsx-text:Save",
                "2:17:jsx-text:Save & close",
                "2:36:jsx-text:AB",
                "2:46:jsx-text:Hi",
                "2:52:jsx-text:Now",
                "4:4:jsx-text:Save &amp; close",
            ],
        );
    }
}
