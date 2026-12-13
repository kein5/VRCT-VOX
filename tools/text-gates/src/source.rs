//! Common source scanning. Parse once, collect exemptions before checking
//! literals (a trailing comment can exempt text earlier on the same line).
use super::*;
use locale::Index;
use std::collections::HashSet;
use tree_sitter::{Node, Parser};

pub fn text<'a>(n: Node, s: &'a str) -> &'a str {
    &s[n.byte_range()]
}
pub fn children(n: Node) -> Vec<Node> {
    let mut c = n.walk();
    n.named_children(&mut c).collect()
}
pub fn visit(n: Node, cb: &mut impl FnMut(Node) -> bool) {
    if !cb(n) {
        return;
    }
    let mut cursor = n.walk();
    for child in n.named_children(&mut cursor) {
        visit(child, cb)
    }
}
fn files(dir: &Path, ex: &Exceptions, rust: bool, out: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry?;
        let p = entry.path();
        let ty = entry.file_type()?;
        if ty.is_dir() && entry.file_name() != "node_modules" {
            files(&p, ex, rust, out)?
        }
        if !ty.is_file() {
            continue;
        }
        let name = p.to_string_lossy().replace('\\', "/");
        let take = if rust {
            name.ends_with(".rs")
        } else {
            re!(r"\.[jt]sx?$").is_match(&name)
                && !re!(r"\.(test|spec)\.[jt]sx?$|\.d\.ts$").is_match(&name)
        };
        if take && !ex.skip(&name) {
            out.push(name)
        }
    }
    Ok(())
}
pub fn check(ex: &Exceptions, scan: &mut Scan) -> Result<usize> {
    let index = locale::check(
        [
            &fs::read_to_string("locales/en.yml")?,
            &fs::read_to_string("locales/ja.yml")?,
        ],
        scan,
    )?;
    let mut files_to_scan = vec![];
    for root in ["src-ui", "packages/segal/src"] {
        files(Path::new(root), ex, false, &mut files_to_scan)?
    }
    for dir in ["app", "i18n", "overlay", "platform", "ui", "ui-vr"] {
        files(
            Path::new(&format!("native/{dir}/src")),
            ex,
            true,
            &mut files_to_scan,
        )?
    }
    if env::var("ASTAROT_CHECK_SEGAL").as_deref() == Ok("1") {
        files(Path::new("target/segal/src"), ex, true, &mut files_to_scan)?
    }
    files_to_scan.sort_by_key(|p| (p.ends_with(".rs"), p.clone()));
    let terms = Terms::new(ex.terms.clone());
    for file in &files_to_scan {
        scan_file(file, &fs::read_to_string(file)?, &index, &terms, scan)?
    }
    Ok(files_to_scan.len())
}
pub struct Terms(Vec<String>);
impl Terms {
    pub fn new(mut terms: Vec<String>) -> Self {
        terms.sort_by_key(|s| std::cmp::Reverse(units(s)));
        Self(terms)
    }
    pub fn needs(&self, s: &str) -> bool {
        let mut rest = s.to_owned();
        for term in &self.0 {
            let word = |c: char| c.is_alphanumeric() || c == '_';
            if !rest.contains(term) {
                continue;
            }
            let mut next = String::new();
            let mut last = 0;
            for (i, _) in rest.match_indices(term) {
                let end = i + term.len();
                if rest[..i].chars().next_back().is_some_and(word)
                    || rest[end..].chars().next().is_some_and(word)
                {
                    continue;
                }
                next.push_str(&rest[last..i]);
                next.push(' ');
                last = end
            }
            next.push_str(&rest[last..]);
            rest = next
        }
        re!(r"\p{L}").is_match(&rest)
    }
}
pub struct Context<'a> {
    pub code: &'a str,
    pub index: &'a Index,
    pub terms: &'a Terms,
    pub scan: &'a mut Scan,
    pub file: &'a str,
    pub exempt: HashSet<usize>,
}
impl Context<'_> {
    pub fn at(&self, n: Node) -> Finding {
        let start = n.start_byte();
        let line_start = start - n.start_position().column;
        Finding::at(
            self.file,
            n.start_position().row + 1,
            units(&self.code[line_start..start]) + 1,
            "",
        )
    }
    pub fn ignored(&self, line: usize) -> bool {
        self.exempt.contains(&line)
    }
    pub fn key(&mut self, n: Node, msg: Option<String>) {
        if let Some(msg) = msg {
            let mut f = self.at(n);
            if self.ignored(f.line) {
                return;
            }
            f.message = format!("translation key {msg}");
            self.scan.errors.push(f)
        }
    }
    pub fn hard(&mut self, mut f: Finding, kind: &str, value: &str) {
        if self.ignored(f.line) {
            return;
        }
        let label = match kind {
            "jsx-text" | "rust-text" => "text".into(),
            _ => kind.trim_start_matches("rust-").replacen(':', " ", 1),
        };
        let translate = if kind.starts_with("rust-") {
            "tr!()"
        } else {
            "t()"
        };
        f.message = format!(
            "hard-coded {label} \"{value}\": move it to locales/en.yml and locales/ja.yml and use {translate}, or mark it // i18n-exempt: <reason>"
        );
        self.scan.findings.push(f.rule(kind, value));
    }
    fn exemptions(&mut self, root: Node) {
        let mut block = None;
        visit(root, &mut |n| {
            if !matches!(n.kind(), "comment" | "line_comment" | "block_comment") {
                return true;
            }
            let val = text(n, self.code).trim_end_matches("*/");
            let Some(i) = val.find("i18n-exempt") else {
                return false;
            };
            let mut f = self.at(n);
            let end = n.end_position().row + 1;
            let tail = &val[i + "i18n-exempt".len()..];
            if re!(r"^-end(?-u:\b)").is_match(tail) {
                if let Some(start) = block.take() {
                    self.exempt.extend(start..=end);
                    return false;
                }
                f.message = "i18n-exempt-end without i18n-exempt-start".into()
            } else {
                let start = tail.starts_with("-start");
                if !tail
                    .trim_start_matches("-start")
                    .strip_prefix(':')
                    .is_some_and(|s| !s.trim().is_empty())
                {
                    f.message = format!(
                        "i18n-exempt needs a reason: // i18n-exempt{}: <why this text is not translated>",
                        if start { "-start" } else { "" }
                    );
                } else if start {
                    if block.replace(f.line).is_none() {
                        return false;
                    }
                    f.message = "i18n-exempt-start inside another one".into()
                } else {
                    self.exempt.insert(end);
                    let before =
                        &self.code[n.start_byte() - n.start_position().column..n.start_byte()];
                    if before.trim().is_empty()
                        || (!self.file.ends_with(".rs") && before.trim() == "{")
                    {
                        self.exempt.insert(end + 1);
                    }
                    return false;
                }
            }
            self.scan.errors.push(f);
            false
        });
        if let Some(line) = block {
            self.scan.errors.push(Finding::at(
                self.file,
                line,
                1,
                "i18n-exempt-start without i18n-exempt-end",
            ))
        }
    }
}
pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
pub fn identifier(s: &str) -> bool {
    re!(r"^[a-z0-9_.\-:/#?=&%]+$").is_match(s)
}
pub fn looks_like_key(key: &str, index: &Index, rust: bool) -> bool {
    re!(r"^[a-z][a-z0-9_]*(\.[A-Za-z0-9_]+)+$").is_match(key)
 &&!re!(r"(?i)\.(pth|index|gguf|onnx|bin|pt|ckpt|safetensors|json|ya?ml|txt|wav|mp3|ogg|flac|png|jpe?g|svg|ico|exe|dll|so|zip|tar|gz|log|md|html|css|js|ts)$").is_match(key)
 &&!(rust&&re!(r"(?i)\.(rs|toml|lock|ftl|ttf|ttc|otf)$").is_match(key))
 &&key.split_once('.').is_some_and(|(ns,_)|index.branches.contains(ns)||index.leaves.contains(ns))
}
pub fn scan_file(
    file: &str,
    code: &str,
    index: &Index,
    terms: &Terms,
    scan: &mut Scan,
) -> Result<()> {
    let mut parser = Parser::new();
    let rust = file.ends_with(".rs");
    let lang = if rust {
        tree_sitter_rust::LANGUAGE.into()
    } else {
        legacy::language(file)
    };
    parser.set_language(&lang)?;
    let mut tree = parser.parse(code, None).ok_or("source parse interrupted")?;
    if !rust
        && tree.root_node().has_error()
        && let Some(recovered) = legacy::parse_jsx_references(&mut parser, code)
    {
        tree = recovered;
    }
    let root = tree.root_node();
    let mut ctx = Context {
        file,
        code,
        index,
        terms,
        scan,
        exempt: HashSet::new(),
    };
    ctx.exemptions(root);
    if rust {
        rust::scan(root, &mut ctx)
    } else {
        legacy::scan(root, &mut ctx)
    }
    Ok(())
}
