//! The locale contract predates Fluent. Valid references to other keys are
//! allowed here, even though the app's converter cannot expand them.
use super::*;
use std::collections::BTreeSet;
type Keys = BTreeSet<String>;
#[derive(Default)]
pub struct Index {
    pub leaves: Keys,
    pub branches: Keys,
    pub plurals: Keys,
}
fn base(key: &str) -> Option<&str> {
    let (base, form) = key.rsplit_once('_')?;
    matches!(form, "zero" | "one" | "two" | "few" | "many" | "other").then_some(base)
}
impl Index {
    pub fn new(leaves: Keys, plurals: Keys) -> Self {
        let branches = leaves
            .iter()
            .flat_map(|key| key.match_indices('.').map(|(i, _)| key[..i].to_owned()))
            .collect();
        Self {
            leaves,
            branches,
            plurals,
        }
    }
    pub fn resolve(&self, key: &str, group: bool, strict: bool) -> Option<String> {
        if self.leaves.contains(key) {
            if strict
                && let Some(base) = base(key)
                && self.plurals.contains(base)
            {
                return Some(format!(
                    "\"{key}\" is one form of the plural \"{base}\"; Key::find takes \"{base}\""
                ));
            }
            return None;
        }
        if self.plurals.contains(key) {
            return None;
        }
        if self.branches.contains(key) {
            return (!group).then(|| format!("\"{key}\" names a group of keys, not one text"));
        }
        Some(format!("\"{key}\" is not defined in the reference locale"))
    }
}
fn flatten(key: &str, y: &Yaml, map: &mut BTreeMap<String, Yaml>) -> Result<()> {
    match y {
        Yaml::Hash(h) => {
            let mut names = BTreeSet::new();
            for (k, v) in h {
                let name = match k {
                    Yaml::String(s) => s.clone(),
                    Yaml::Integer(i) => i.to_string(),
                    Yaml::Real(s) => match s.as_str() {
                        ".inf" | ".Inf" | ".INF" | "+.inf" => "Infinity".into(),
                        "-.inf" | "-.Inf" | "-.INF" => "-Infinity".into(),
                        ".nan" | ".NaN" | ".NAN" => "NaN".into(),
                        _ => s.parse::<f64>()?.to_string(),
                    },
                    Yaml::Boolean(b) => b.to_string(),
                    Yaml::Null => "null".into(),
                    _ => return Err(format!("expected a scalar locale key under {key}").into()),
                };
                let path = if key.is_empty() {
                    name
                } else {
                    format!("{key}.{name}")
                };
                if !names.insert(path.clone()) {
                    return Err(format!("duplicate locale key: {path}").into());
                }
                flatten(&path, v, map)?;
            }
        }
        Yaml::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                flatten(&format!("{key}.{i}"), v, map)?;
            }
        }
        _ => {
            map.insert(key.into(), y.clone());
        }
    }
    Ok(())
}
fn variables(s: &str) -> Keys {
    re!(r"\{\{\s*-?\s*([^},\s]+)[^}]*\}\}")
        .captures_iter(s)
        .map(|c| c[1].to_owned())
        .collect()
}
pub fn line_of(s: &str, key: &str) -> usize {
    let mut line = 0;
    let mut depth = None;
    for part in key.split('.') {
        if part.parse::<usize>().is_ok() {
            break;
        }
        let mut found = false;
        for (i, raw) in s.lines().enumerate().skip(line) {
            let Some(c) = re!(r"^(\s*)([^\s:#][^:]*):").captures(raw) else {
                continue;
            };
            if depth.is_some_and(|d| c[1].len() <= d) {
                break;
            }
            if c[2].trim_matches(['\'', '"']) == part {
                line = i + 1;
                depth = Some(c[1].len());
                found = true;
                break;
            }
        }
        if !found {
            break;
        }
    }
    line.max(1)
}
pub fn check(sources: [&str; 2], scan: &mut Scan) -> Result<Index> {
    let mut locales = vec![];
    for (lang, s) in ["en", "ja"].into_iter().zip(sources) {
        let file = format!("locales/{lang}.yml");
        let docs = YamlLoader::load_from_str(s).map_err(|e| format!("{file}: YAML error: {e}"))?;
        if !matches!(docs.as_slice(), [Yaml::Hash(_)]) {
            return Err(format!("{file}: the top level must be a mapping").into());
        }
        let mut flat = BTreeMap::new();
        flatten("", &docs[0], &mut flat).map_err(|e| format!("{file}: {e}"))?;
        locales.push(flat);
    }
    let mut indexes = vec![];
    for (i, flat) in locales.iter().enumerate() {
        let lang = ["en", "ja"][i];
        let mut add = |key: &str, msg: String| {
            scan.errors.push(Finding::at(
                &format!("locales/{lang}.yml"),
                line_of(sources[i], key),
                1,
                format!("{key}: {msg}"),
            ))
        };
        let mut plurals = Keys::new();
        for (key, y) in flat {
            match y {
                Yaml::String(s) if s.is_empty() => add(key, "value is empty".into()),
                Yaml::String(s) => {
                    if let Some(b) = base(key)
                        && variables(s).contains("count")
                    {
                        plurals.insert(b.into());
                    }
                }
                _ => {
                    let ty = match y {
                        Yaml::Null => "empty (null)",
                        Yaml::Boolean(_) => "boolean",
                        _ => "number",
                    };
                    add(key, format!("value is {ty}; expected text"))
                }
            }
        }
        if i == 1 {
            let en = &locales[0];
            for key in en.keys().filter(|k| !flat.contains_key(*k)) {
                add(key, "missing; locales/en.yml has it".into())
            }
            for key in flat.keys().filter(|k| !en.contains_key(*k)) {
                add(key, "not in locales/en.yml (extra key)".into())
            }
            for (key, v) in en {
                let (Some(a), Some(b)) = (v.as_str(), flat.get(key)) else {
                    continue;
                };
                let expected = variables(a);
                let actual = variables(b.as_str().unwrap_or_default());
                let mut parts = vec![];
                for (label, left, right) in [
                    ("missing", &expected, &actual),
                    ("unknown", &actual, &expected),
                ] {
                    let vars = left
                        .difference(right)
                        .map(|v| format!("{{{{{v}}}}}"))
                        .collect::<Vec<_>>();
                    if !vars.is_empty() {
                        parts.push(format!("{label} {}", vars.join(", ")))
                    }
                }
                if !parts.is_empty() {
                    add(
                        key,
                        format!("interpolation differs from en: {}", parts.join("; ")),
                    )
                }
            }
        }
        for b in &plurals {
            let missing = ["one", "other"]
                .into_iter()
                .filter(|&form| lang == "en" || form == "other")
                .map(|form| format!("{b}_{form}"))
                .filter(|k| !flat.contains_key(k))
                .collect::<Vec<_>>();
            if !missing.is_empty() {
                add(b, format!("plural forms missing: {}", missing.join(", ")))
            }
        }
        for (key, v) in flat {
            for cap in re!(r"\$t\(\s*([^,)\s]+)").captures_iter(v.as_str().unwrap_or_default()) {
                let k = cap[1].trim_matches(['\'', '"']);
                if !flat.contains_key(k) && !plurals.contains(k) {
                    add(key, format!("$t({k}) points at no key"))
                }
            }
        }
        indexes.push(Index::new(flat.keys().cloned().collect(), plurals))
    }
    Ok(indexes.remove(0))
}
