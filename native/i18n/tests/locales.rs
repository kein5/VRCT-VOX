//! Every text of `locales/en.yml` and `locales/ja.yml` reaches the CPUI app as the same words.
//!
//! The tests read the locale files again, apart from `build.rs`, and say each text the way
//! i18next does (`{{name}}` replaced, the plural form chosen by `count`). The Fluent message the
//! build made must show exactly that, in both languages.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use astarot_i18n::{Key, keys, testing, tr};
use yaml_rust2::{Yaml, YamlLoader};

const CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

/// The texts of one locale file by their i18next key.
fn locale(language: &str) -> BTreeMap<String, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../locales/{language}.yml"));
    let source = std::fs::read_to_string(&path).expect("the locale file");
    let documents = YamlLoader::load_from_str(&source).expect("YAML");
    let mut texts = BTreeMap::new();
    flatten(&documents[0], "", &mut texts);
    texts
}

fn flatten(tree: &Yaml, prefix: &str, out: &mut BTreeMap<String, String>) {
    match tree {
        Yaml::Hash(children) => {
            for (name, child) in children {
                let name = name.as_str().expect("a text key");
                let key = if prefix.is_empty() {
                    name.to_owned()
                } else {
                    format!("{prefix}.{name}")
                };
                flatten(child, &key, out);
            }
        }
        Yaml::String(text) => {
            out.insert(prefix.to_owned(), text.clone());
        }
        other => panic!("{prefix}: not text: {other:?}"),
    }
}

/// The names in the `{{name}}` interpolations of a text.
fn variables(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let end = start + rest[start..].find("}}").expect("a closed interpolation");
        names.insert(rest[start + 2..end].trim().to_owned());
        rest = &rest[end + 2..];
    }
    names
}

/// The text as i18next shows it with these values.
fn interpolate(text: &str, values: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let end = start + rest[start..].find("}}").expect("a closed interpolation");
        out.push_str(&rest[..start]);
        out.push_str(&values[rest[start + 2..end].trim()]);
        rest = &rest[end + 2..];
    }
    out + rest
}

fn plural_form(key: &str) -> Option<(&str, &str)> {
    let (base, suffix) = key.rsplit_once('_')?;
    CATEGORIES.contains(&suffix).then_some((base, suffix))
}

/// The plural groups of a locale: base -> category -> text. A group counts when one of its forms
/// uses `{{count}}`, as in tools/text-gates/src/locale.rs.
fn plural_groups(texts: &BTreeMap<String, String>) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut groups: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (key, text) in texts {
        if let Some((base, category)) = plural_form(key) {
            groups
                .entry(base.to_owned())
                .or_default()
                .insert(category.to_owned(), text.clone());
        }
    }
    groups.retain(|_, forms| forms.values().any(|text| variables(text).contains("count")));
    groups
}

/// The CLDR cardinal category of a whole number in the UI's languages: English has `one`,
/// Japanese only `other` (what `Intl.PluralRules` gives i18next).
fn category(language: &str, count: u64) -> &'static str {
    if language == "en" && count == 1 {
        "one"
    } else {
        "other"
    }
}

/// A value no text contains, so a variable that is dropped or doubled shows.
fn sentinel(name: &str) -> String {
    format!("⟦{name}⟧")
}

#[test]
fn the_translations_have_no_problems() {
    assert_eq!(astarot_i18n::translations().check(), Vec::<String>::new());
}

#[test]
fn every_text_of_both_languages_is_shown_as_i18next_shows_it() {
    for language in astarot_i18n::LANGUAGES {
        let _language = testing::use_language(language);
        let texts = locale(language);
        let groups = plural_groups(&texts);
        let mut checked = 0;

        for (key, text) in &texts {
            if plural_form(key).is_some_and(|(base, _)| groups.contains_key(base)) {
                continue;
            }
            let found = Key::find(key).unwrap_or_else(|| panic!("{language}: {key} has no key"));
            let names = variables(text);
            let values: BTreeMap<String, String> = names
                .iter()
                .map(|name| (name.clone(), sentinel(name)))
                .collect();
            let mut message = found.message();
            for (name, value) in &values {
                message = message.arg(name, value);
            }
            assert_eq!(
                message.to_string(),
                interpolate(text, &values),
                "{language}: {key}"
            );
            checked += 1;
        }

        for (base, forms) in &groups {
            let found = Key::find(base).unwrap_or_else(|| panic!("{language}: {base} has no key"));
            for count in [0_u64, 1, 2, 5, 11, 21, 101, 1_234_567] {
                // i18next looks for the `_zero` form first when the count is 0.
                let form = match forms.get("zero") {
                    Some(zero) if count == 0 => zero,
                    _ => &forms[category(language, count)],
                };
                let names: BTreeSet<String> =
                    forms.values().flat_map(|text| variables(text)).collect();
                let mut values: BTreeMap<String, String> = names
                    .iter()
                    .map(|name| (name.clone(), sentinel(name)))
                    .collect();
                // i18next writes the number as it is, without separators.
                values.insert("count".to_owned(), count.to_string());
                let mut message = found.message().arg("count", count);
                for (name, value) in values.iter().filter(|(name, _)| *name != "count") {
                    message = message.arg(name, value);
                }
                assert_eq!(
                    message.to_string(),
                    interpolate(form, &values),
                    "{language}: {base} with count {count}"
                );
            }
            checked += forms.len();
        }
        assert_eq!(checked, texts.len(), "{language}: every text was compared");
    }
}

#[test]
fn the_keys_are_the_keys_of_the_reference_locale() {
    let texts = locale("en");
    let groups = plural_groups(&texts);
    let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (key, text) in &texts {
        match plural_form(key) {
            Some((base, _)) if groups.contains_key(base) => {
                let entry = expected.entry(base.to_owned()).or_default();
                entry.insert("count".to_owned());
                entry.extend(variables(text));
            }
            _ => {
                expected.insert(key.clone(), variables(text));
            }
        }
    }
    let actual: BTreeMap<String, BTreeSet<String>> = Key::all()
        .iter()
        .map(|key| {
            let variables = key
                .variables()
                .iter()
                .map(|name| (*name).to_owned())
                .collect();
            (key.name().to_owned(), variables)
        })
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(Key::all().len(), expected.len(), "no key is listed twice");
    // Both languages have the same keys (the gate holds the locale files to that too).
    let japanese = locale("ja");
    assert_eq!(
        japanese.keys().collect::<Vec<_>>(),
        texts.keys().collect::<Vec<_>>()
    );
}

#[test]
fn no_two_keys_share_a_fluent_id() {
    let mut ids = BTreeMap::new();
    for key in Key::all() {
        assert_eq!(key.id(), key.name().replace('.', "-"), "{}", key.name());
        // An id is what cpui looks up: no `.`, which it reads as "message.attribute".
        assert!(
            key.id()
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
            "{}",
            key.id()
        );
        assert!(
            key.id().starts_with(|c: char| c.is_ascii_alphabetic()),
            "{}",
            key.id()
        );
        // The id splits back into the name only if no part of the name has a `-`.
        assert!(!key.name().contains('-'), "{}", key.name());
        if let Some(first) = ids.insert(key.id(), key.name()) {
            panic!("{first} and {} share the id {}", key.name(), key.id());
        }
    }
}

#[test]
fn a_key_is_found_by_its_name() {
    assert!(
        Key::all()
            .windows(2)
            .all(|pair| pair[0].name() < pair[1].name()),
        "the keys are sorted"
    );
    for key in Key::all() {
        assert_eq!(Key::find(key.name()), Some(*key));
    }
    assert_eq!(Key::find("studio.minimize"), Some(keys::studio::MINIMIZE));
    assert_eq!(Key::find("studio"), None, "a group is not a text");
    assert_eq!(Key::find(""), None);
    // A plural is found by its base, not by its forms.
    assert_eq!(
        Key::find("config_page.common.duration_seconds"),
        Some(keys::config_page::common::DURATION_SECONDS)
    );
    assert_eq!(Key::find("config_page.common.duration_seconds_one"), None);
    // A key that only ends like a plural form is a text of its own.
    assert_eq!(
        Key::find("first_run_setup.choose_other"),
        Some(keys::first_run_setup::CHOOSE_OTHER)
    );
}

#[test]
fn the_reference_text_of_a_key_is_its_english_text_as_the_file_writes_it() {
    // Whatever language is shown.
    let _language = testing::use_language("ja");
    let english = locale("en");
    let plurals = plural_groups(&english);
    for key in Key::all() {
        let expected = match plurals.get(key.name()) {
            Some(forms) => &forms["other"],
            None => &english[key.name()],
        };
        assert_eq!(key.reference_text(), expected, "{}", key.name());
    }
    assert_eq!(keys::studio::MINIMIZE.reference_text(), "Minimize window");
}

#[test]
fn the_constants_show_the_text_of_the_language() {
    let language = testing::use_language("en");
    assert_eq!(astarot_i18n::language(), "en");
    assert_eq!(tr!(keys::studio::MINIMIZE).to_string(), "Minimize window");
    assert_eq!(keys::studio::MINIMIZE.to_string(), "Minimize window");
    assert_eq!(
        tr!(keys::config_page::common::DURATION_SECONDS, count = 1).to_string(),
        "1 second"
    );
    assert_eq!(
        tr!(keys::config_page::common::DURATION_SECONDS, count = 90).to_string(),
        "90 seconds"
    );
    drop(language);

    let _language = testing::use_language("ja");
    assert_eq!(astarot_i18n::language(), "ja");
    assert_eq!(
        tr!(keys::studio::MINIMIZE).to_string(),
        "ウィンドウを最小化"
    );
    assert_eq!(
        tr!(keys::config_page::common::DURATION_SECONDS, count = 1).to_string(),
        "1秒"
    );
    // A value may be a `String`, a `&str` or a number.
    let version = String::from("0.8.0");
    let by_reference = tr!(keys::common::COPY_VERSION, version = &version).to_string();
    assert_eq!(
        by_reference,
        tr!(keys::common::COPY_VERSION, version = "0.8.0").to_string()
    );
    assert!(by_reference.contains("0.8.0"), "{by_reference}");
}

#[test]
fn a_number_is_written_without_separators_and_a_missing_value_shows() {
    let _language = testing::use_language("en");
    let seconds = tr!(
        keys::config_page::common::DURATION_SECONDS,
        count = 1_234_567
    )
    .to_string();
    assert_eq!(seconds, "1234567 seconds");
    assert_eq!(
        tr!(keys::config_page::common::DURATION_SECONDS, count = 1.5).to_string(),
        "1.5 seconds"
    );
    // `tr!` does not build without the value. A message built by hand without it shows the
    // variable's name, where i18next shows nothing.
    let missing = keys::common::COPY_VERSION.message().to_string();
    assert_eq!(missing, "Copy version {$version}");
}

#[test]
fn a_language_the_ui_does_not_have_is_shown_in_the_default_language() {
    let _language = testing::use_language("ja");
    for unknown in ["ko", "zh-Hans", "", "JA", "ja-JP"] {
        assert_eq!(astarot_i18n::set_language("ja"), "ja");
        assert_eq!(astarot_i18n::set_language(unknown), "en", "{unknown:?}");
        assert_eq!(astarot_i18n::language(), "en");
        assert_eq!(tr!(keys::studio::MINIMIZE).to_string(), "Minimize window");
    }
    assert_eq!(astarot_i18n::install("ja"), "ja");
    assert_eq!(cpui::i18n::languages(), astarot_i18n::LANGUAGES);
}

#[test]
fn the_variables_of_a_key_are_checked_by_name() {
    let key = keys::common::COPY_VERSION;
    assert_eq!(key.variables(), ["version"]);
    assert!(key.takes_exactly(&["version"]));
    assert!(!key.takes_exactly(&[]));
    assert!(!key.takes_exactly(&["verison"]));
    assert!(!key.takes_exactly(&["version", "count"]));
    let two = keys::common_error::THRESHOLD_INVALID_VALUE;
    assert_eq!(two.variables(), ["max", "min"]);
    assert!(two.takes_exactly(&["min", "max"]), "in any order");
    assert!(!two.takes_exactly(&["min", "min"]));
    assert!(keys::studio::MINIMIZE.takes_exactly(&[]));
}
