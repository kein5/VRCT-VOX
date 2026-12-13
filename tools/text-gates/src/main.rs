//! Checks run from the repository root. Columns use UTF-16 units, like the editor and the original gates.
use indexmap::IndexMap;
use std::{
    collections::BTreeMap,
    env, fs,
    path::Path,
    process::{Command, ExitCode},
};
use yaml_rust2::{Yaml, YamlLoader};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Counts = IndexMap<String, IndexMap<String, u64>>;
macro_rules! re {
    ($p:literal) => {{
        static PATTERN: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($p).unwrap());
        &*PATTERN
    }};
}
#[cfg(test)]
mod legacy;
mod locale;
mod rules;
mod rust;
mod source;
#[cfg(test)]
mod tests;
mod writing;

#[derive(Default, Debug, Clone)]
struct Finding {
    file: String,
    line: usize,
    column: usize,
    kind: String,
    text: String,
    message: String,
}
impl Finding {
    fn at(file: &str, line: usize, column: usize, message: impl Into<String>) -> Self {
        Self {
            file: file.into(),
            line,
            column,
            message: message.into(),
            ..Default::default()
        }
    }
    fn rule(mut self, kind: &str, text: &str) -> Self {
        self.kind = kind.into();
        self.text = text.into();
        self
    }
    fn entry(&self) -> String {
        format!("{}|{}", self.kind, self.text)
    }
    fn print(&self, level: &str, writing: bool) {
        let Self {
            file,
            line,
            column,
            message,
            text,
            ..
        } = self;
        print!("{file}:{line}:{column}: ");
        if writing {
            print!("{level}: ")
        }
        print!("{message}");
        if writing && !text.is_empty() {
            print!(" [{text}]")
        }
        println!();
        if env::var("GITHUB_ACTIONS").as_deref() == Ok("true") {
            let escaped = message
                .replace('%', "%25")
                .replace('\r', "%0D")
                .replace('\n', "%0A");
            println!("::{level} file={file},line={line},col={column}::{escaped}");
        }
    }
}
#[derive(Default, Debug)]
struct Scan {
    errors: Vec<Finding>,
    findings: Vec<Finding>,
}
fn units(s: &str) -> usize {
    s.encode_utf16().count()
}
fn counts(items: &[Finding]) -> Counts {
    let mut map = Counts::new();
    for f in items {
        *map.entry(f.file.clone())
            .or_default()
            .entry(f.entry())
            .or_default() += 1;
    }
    map
}
fn read_counts(path: &Path) -> Result<Counts> {
    if !path.try_exists()? {
        return Ok(Counts::new());
    }
    serde_json::from_str(&fs::read_to_string(path)?).map_err(|e| {
        if e.is_data() {
            "the old baseline does not hold counts per file".into()
        } else {
            format!("the old baseline cannot be read ({e})").into()
        }
    })
}
// Keep surviving files and entries where reviewers saw them. Append additions
// in lexical order regardless of the order of traversal.
fn order_baseline(new: &mut Counts, old: &Counts) {
    fn order<V>(map: &mut IndexMap<String, V>, old: Option<&IndexMap<String, V>>) {
        let rank = |key: &String| old.and_then(|m| m.get_index_of(key)).unwrap_or(usize::MAX);
        map.sort_by(|a, _, b, _| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
    }
    order(new, Some(old));
    for (file, entries) in new {
        order(entries, old.get(file));
    }
}
fn count(map: &Counts, file: &str, key: &str) -> u64 {
    map.get(file).and_then(|m| m.get(key)).copied().unwrap_or(0)
}
fn increases<'a>(
    new: &'a Counts,
    old: &'a Counts,
) -> impl Iterator<Item = (&'a str, &'a str, &'a str, u64)> {
    new.iter().flat_map(move |(file, entries)| {
        entries.iter().filter_map(move |(key, n)| {
            let delta = n.checked_sub(count(old, file, key))?;
            let (kind, text) = key.split_once('|')?;
            (delta > 0).then_some((file.as_str(), kind, text, delta))
        })
    })
}
fn compare(scan: &Scan, old: &Counts, writing: bool) -> Vec<Finding> {
    let actual = counts(&scan.findings);
    let mut problems = scan.errors.clone();
    // A raised count reports every occurrence, since a line number cannot identify the new one.
    for f in &scan.findings {
        let key = f.entry();
        if count(&actual, &f.file, &key) > count(old, &f.file, &key) {
            problems.push(f.clone())
        }
    }
    for (file, kind, text, n) in increases(old, &actual) {
        let message = if writing {
            format!(
                "fixed {n} × {kind} [{text}]: below the baseline; write it back with --update-baseline, in the pull request that fixed it or in the next periodic rewrite"
            )
        } else {
            format!(
                "{n} fewer hard-coded \"{text}\" than tools/i18n_gate/baseline.json lists; run cargo run --locked -p text-gates -- i18n --update-baseline so it cannot come back"
            )
        };
        problems.push(Finding::at(file, 1, 1, message).rule("fixed", ""));
    }
    problems
}
fn level(f: &Finding, writing: bool) -> &'static str {
    if !writing || matches!(f.kind.as_str(), "" | "release-notes-breaks") {
        "error"
    } else {
        "warning"
    }
}
fn verdict(items: &[Finding], subject: &str) -> (String, u8) {
    let errors = items.iter().filter(|i| level(i, true) == "error").count();
    let warnings = items.len() - errors;
    let msg = if errors > 0 {
        format!("{errors} error(s) and {warnings} warning(s) in {subject}")
    } else if warnings > 0 {
        format!("{subject} passed with {warnings} warning(s)")
    } else {
        format!("{subject} passed")
    };
    (format!("writing gate: {msg}"), u8::from(errors > 0))
}
#[derive(Default)]
struct Exceptions {
    terms: Vec<String>,
    paths: Vec<String>,
    errors: Vec<Finding>,
}
fn exceptions(file: &str, s: &str, writing: bool) -> Result<Exceptions> {
    let mut result = Exceptions::default();
    for doc in YamlLoader::load_from_str(s)? {
        for (group, key, target) in [
            ("paths", "path", &mut result.paths),
            ("terms", "text", &mut result.terms),
        ] {
            if writing && group == "terms" {
                continue;
            }
            let Some(value) = doc
                .as_hash()
                .and_then(|m| m.get(&Yaml::String(group.into())))
            else {
                continue;
            };
            let rows = value
                .as_vec()
                .ok_or_else(|| format!("{file}: {group} must be an array"))?;
            for row in rows {
                if let (Some(name), Some(_)) = (
                    row[key].as_str().filter(|x| !x.is_empty()),
                    row["reason"].as_str().filter(|x| !x.is_empty()),
                ) {
                    target.push(name.to_owned())
                } else {
                    let entry = yaml_json(row);
                    let msg = if writing {
                        format!(
                            "Incomplete exclusion in exceptions.yml ({entry}). Reviewers need to know which text the check skips and why. Set both path and reason, for example {{path: CHANGELOG.md, reason: generated from commits}} (docs/development.md#checking-prose-docswriting)."
                        )
                    } else {
                        format!(
                            "exceptions.yml: every {} needs {key} and reason ({entry})",
                            group.trim_end_matches('s')
                        )
                    };
                    result.errors.push(Finding::at(file, 1, 1, msg));
                }
            }
        }
    }
    Ok(result)
}
fn yaml_json(y: &Yaml) -> serde_json::Value {
    match y {
        Yaml::Hash(map) => map
            .iter()
            .map(|(k, v)| (k.as_str().unwrap_or_default().to_string(), yaml_json(v)))
            .collect(),
        Yaml::String(s) => s.clone().into(),
        Yaml::Integer(n) => (*n).into(),
        Yaml::Boolean(b) => (*b).into(),
        _ => serde_json::Value::Null,
    }
}
impl Exceptions {
    fn skip(&self, file: &str) -> bool {
        self.paths.iter().any(|p| {
            if p.ends_with('/') {
                file.starts_with(p)
            } else {
                file == p
            }
        })
    }
}
fn inventory(items: &[Finding], writing: bool) -> [Vec<(String, usize)>; 2] {
    let mut groups = [vec![], vec![]];
    for item in items {
        let parts: Vec<_> = item.file.split('/').collect();
        let area = if !writing {
            4
        } else if parts.len() > 2 && matches!(parts[0], "docs" | "site") {
            2
        } else {
            1
        };
        for (rows, key) in groups
            .iter_mut()
            .zip([item.kind.clone(), parts[..area.min(parts.len())].join("/")])
        {
            if let Some((_, n)) = rows.iter_mut().find(|(k, _)| k == &key) {
                *n += 1
            } else {
                rows.push((key, 1))
            }
        }
    }
    for rows in &mut groups {
        rows.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    }
    groups
}
fn run(args: &[String]) -> Result<u8> {
    let Some(which @ ("writing" | "i18n")) = args.first().map(String::as_str) else {
        return Err("expected writing or i18n".into());
    };
    let writing = which == "writing";
    let has = |flag: &str| args.iter().any(|s| s == flag);
    if writing && let Some(i) = args.iter().position(|a| a == "--file") {
        let file = args
            .get(i + 1)
            .filter(|s| Path::new(s).exists())
            .ok_or("--file needs a file to read")?;
        let mut scan = Scan::default();
        writing::document(file, &fs::read_to_string(file)?, has("--user"), &mut scan);
        let items = compare(&scan, &Counts::new(), true);
        for f in &items {
            f.print(level(f, true), true)
        }
        let (msg, code) = verdict(&items, file);
        println!("{msg}");
        return Ok(code);
    }
    for a in &args[1..] {
        if !matches!(a.as_str(), "--inventory" | "--update-baseline") {
            return Err(format!("Unknown option: {a}").into());
        }
    }
    let dir = format!("tools/{which}_gate");
    let file = format!("{dir}/exceptions.yml");
    let mut ex = exceptions(&file, &fs::read_to_string(&file)?, writing)?;
    let mut scan = Scan {
        errors: std::mem::take(&mut ex.errors),
        ..Default::default()
    };
    let files = if writing {
        let out = Command::new("git").args(["ls-files", "-z"]).output()?;
        if !out.status.success() {
            return Err("git ls-files failed".into());
        }
        let paths = String::from_utf8(out.stdout)?;
        let mut n = 0;
        for path in paths.split('\0').filter(|s| {
            !ex.skip(s) && (s.ends_with(".md") || s.ends_with(".mdx") || writing::locale(s))
        }) {
            writing::document(
                path,
                &fs::read_to_string(path)?,
                writing::user(path),
                &mut scan,
            );
            n += 1;
        }
        n
    } else {
        source::check(&ex, &mut scan)?
    };
    let baseline = format!("{dir}/baseline.json");
    let path = Path::new(&baseline);
    let total = scan.findings.len();
    let update = has("--update-baseline") && !(writing && has("--inventory"));
    if update {
        let mut new = counts(&scan.findings);
        let previous = read_counts(path);
        let report = writing && previous.is_ok();
        let old = previous.unwrap_or_else(|e| {
            if writing {
                println!("writing gate: {e}; rewriting it without the list of what it takes in")
            }
            Counts::new()
        });
        order_baseline(&mut new, &old);
        if report {
            for (file, kind, text, n) in increases(&new, &old) {
                println!("taken in: {file}: +{n} × {kind} [{text}]")
            }
        }
        fs::write(path, format!("{}\n", serde_json::to_string_pretty(&new)?))?;
        if writing {
            println!("writing gate: baseline rewritten with {total} findings in {files} documents")
        } else {
            println!("Wrote {baseline}.")
        }
    }
    if has("--inventory") || update && !writing {
        if writing {
            println!("{files} documents, {total} findings")
        } else {
            println!(
                "Known hard-coded text: {total} in {} files\n",
                counts(&scan.findings).len()
            )
        }
        for (heading, rows) in (if writing {
            ["by rule:", "by area:"]
        } else {
            ["By kind:", "\nBy area:"]
        })
        .into_iter()
        .zip(inventory(&scan.findings, writing))
        {
            println!("{heading}");
            for (name, n) in rows {
                println!("  {n:5}  {name}")
            }
        }
        if writing {
            return Ok(0);
        }
    }
    let problems = if update {
        scan.errors
    } else {
        compare(&scan, &read_counts(path)?, writing)
    };
    for item in &problems {
        item.print(level(item, writing), writing)
    }
    if writing {
        let (msg, code) = verdict(&problems, &format!("{files} documents"));
        if !update {
            println!("{msg}")
        }
        Ok(code)
    } else {
        let status = if problems.is_empty() {
            "no problems".into()
        } else {
            format!("{} problem(s)", problems.len())
        };
        println!(
            "i18n gate: {files} source files, en/ja locales; {status} (known hard-coded text: {total})."
        );
        Ok(u8::from(!problems.is_empty()))
    }
}
fn main() -> ExitCode {
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(code) => code.into(),
        Err(e) => {
            eprintln!("{e}");
            2.into()
        }
    }
}
