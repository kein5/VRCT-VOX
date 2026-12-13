//! Mask non-prose without moving columns. Only malformed exemptions and release
//! note line breaks block a change. Other findings are warnings.
use super::*;
use std::sync::LazyLock;

pub fn locale(file: &str) -> bool {
    re!(r"^locales/[a-z]+\.yml$").is_match(file)
}
fn notes(file: &str) -> bool {
    file.starts_with("docs/release-notes/") && !file.ends_with("/README.md")
}
pub fn user(file: &str) -> bool {
    file.starts_with("site/") || file.starts_with("docs/readmes/") || notes(file) || locale(file)
}
fn blank(text: &str) -> String {
    text.encode_utf16()
        .map(|u| {
            char::from_u32(u.into())
                .filter(|c| c.is_whitespace())
                .unwrap_or('\u{e000}')
        })
        .collect()
}
fn mask(s: &str, re: &regex::Regex) -> String {
    re.replace_all(s, |c: &regex::Captures| blank(&c[0]))
        .into_owned()
}
pub(super) fn inline(raw: &str, mdx: bool) -> String {
    let mut s = raw.to_owned();
    for pat in [
        re!(r"`[^`]*`"),
        re!(r"<!--.*?--!?>"),
        re!(r"\]\([^)]*\)"),
        re!(r"<https?:[^>]*>"),
        re!(r"(?-u:\b)https?://[^\s)>\]]+"),
        re!(r"</?[A-Za-z][^>]*>"),
    ] {
        if pat.is_match(&s) {
            s = mask(&s, pat)
        }
    }
    if mdx {
        s = mask(&s, re!(r"\{[^}]*\}"))
    }
    mask(&s, re!(r"^\s*:::\s*[a-zA-Z0-9_-]*"))
}
#[derive(Default)]
struct Markdown {
    front: bool,
    fence: String,
    comment: bool,
    exempt: bool,
    next: bool,
}
impl Markdown {
    fn skip_block(&mut self, line: usize, raw: &str) -> bool {
        if line == 1 && raw.trim() == "---" {
            self.front = true
        }
        if self.front {
            if line > 1 && raw.trim() == "---" {
                self.front = false
            }
            return true;
        }
        let mark = re!(r"^\s*(```+|~~~+)").captures(raw);
        if !self.fence.is_empty() {
            if mark.is_some_and(|c| c[1].starts_with(&self.fence)) {
                self.fence.clear()
            }
            return true;
        }
        if let Some(c) = mark {
            self.fence = c[1].into();
            return true;
        }
        false
    }
    fn prose(&mut self, raw: &str, mdx: bool) -> std::result::Result<Option<String>, &'static str> {
        let marker = re!(r"`[^`]*`").replace_all(raw, "");
        if re!(r"<!--\s*writing-exempt-start:\s*\S[^>]*?\s*-->").is_match(&marker) {
            self.exempt = true;
            return Ok(None);
        }
        if re!(r"<!--\s*writing-exempt-end\s*-->").is_match(&marker) {
            self.exempt = false;
            return Ok(None);
        }
        let single = re!(r"<!--\s*writing-exempt:\s*\S[^>]*?\s*-->");
        if single.is_match(&marker) {
            if single.replace(&marker, "").trim().is_empty() {
                self.next = true
            }
            return Ok(None);
        }
        if re!(r"<!--\s*writing-exempt(-start|-end)?(?-u:\b)").is_match(&marker) {
            return Err(
                "Invalid writing-exempt marker. Reviewers need to know why the check skips text. Use <!-- writing-exempt: bad example --> for one line, or wrap a block in <!-- writing-exempt-start: bad examples --> and <!-- writing-exempt-end --> (docs/development.md#checking-prose-docswriting).",
            );
        }
        if self.exempt || std::mem::take(&mut self.next) {
            return Ok(None);
        }
        let mut text = raw.to_string();
        let end = re!(r"--!?>");
        if self.comment {
            let Some(m) = end.find(raw) else {
                return Ok(None);
            };
            text = blank(&raw[..m.end()]) + &raw[m.end()..];
            self.comment = false;
        }
        if let Some(i) = text.rfind("<!--")
            && !end.is_match(&text[i + 4..])
        {
            text.replace_range(i.., &blank(&text[i..]));
            self.comment = true
        }
        if text.trim_start().starts_with('>')
            || mdx && re!(r"^\s*(import|export)\s").is_match(&text)
        {
            return Ok(None);
        }
        Ok(Some(inline(&text, mdx)))
    }
}
fn value(raw: &str) -> Option<String> {
    let c = re!(r"^(\s*[^\s:#][^:]*:\s+)(.*)$").captures(raw)?;
    let mut s = c[2].trim_end().to_owned();
    if s.is_empty() || matches!(s.as_str(), "|" | ">" | "|-" | ">-") {
        return None;
    }
    if s.len() >= 2
        && (s.starts_with('"') && s.ends_with('"') || s.starts_with('\'') && s.ends_with('\''))
    {
        s = format!(" {} ", &s[1..s.len() - 1])
    }
    Some(blank(&c[1]) + &inline(&s, false))
}

// Most lines match none of the rules. Search for candidate rules together
// before evaluating their lookarounds. Dropping a zero-width assertion here
// can only add candidates. The full pattern still decides each match.
static CANDIDATES: LazyLock<regex::RegexSet> = LazyLock::new(|| {
    let assertions = re!(r"\(\?<?[!=][^()]*\)");
    regex::RegexSet::new(
        rules::RULES
            .iter()
            .map(|r| assertions.replace_all(r.3, "").replace(r"\b", r"(?-u:\b)")),
    )
    .unwrap()
});
static PATTERNS: LazyLock<Vec<fancy_regex::Regex>> = LazyLock::new(|| {
    rules::RULES
        .iter()
        .map(|r| fancy_regex::Regex::new(r.3).unwrap_or_else(|e| panic!("{}: {e}", r.0)))
        .collect()
});
fn check_line(file: &str, n: usize, text: &str, heading: bool, user: bool, scan: &mut Scan) {
    let lang = if re!(r"[぀-ヿ]").is_match(text) {
        "ja"
    } else if !re!(r"[　-鿿＀-￯]").is_match(text) && re!(r"[a-zA-Z]").is_match(text) {
        "en"
    } else {
        ""
    };
    // Matches from different rules need not be in column order. Index a
    // non-ASCII line once, only when it actually has a finding.
    let columns = LazyLock::new(|| {
        let mut offsets = vec![0; text.len() + 1];
        let mut units = 0;
        for (byte, c) in text.char_indices() {
            offsets[byte] = units;
            units += c.len_utf16();
        }
        offsets[text.len()] = units;
        offsets
    });
    let ascii = text.is_ascii();
    for index in CANDIDATES.matches(text).iter() {
        let (id, language, audience, _, msg) = rules::RULES[index];
        let pattern = &PATTERNS[index];
        if language != "both" && language != lang
            || audience == "user" && !user
            || audience == "documents" && locale(file)
            || audience == "pairs" && !heading
            || id == "emoji" && file.starts_with("docs/release-notes/")
        {
            continue;
        }
        for found in pattern.find_iter(text) {
            let m = found.expect("writing rule evaluation");
            if id == "emoji" && matches!(m.as_str(), "©" | "®" | "™") {
                continue;
            }
            let before = &text[..m.start()];
            // The table separator can be any number of spaces before the dash.
            if matches!(id, "ja-dash" | "en-dash")
                && !m.as_str().contains('-')
                && before.trim_end().ends_with('|')
            {
                continue;
            }
            if id == "en-dash" && m.as_str() == "–" {
                let mut chars = before.chars().rev();
                let last = chars.next();
                if last.is_some_and(|c| {
                    c.is_ascii_digit()
                        || c.is_whitespace() && chars.next().is_some_and(|d| d.is_ascii_digit())
                }) {
                    continue;
                }
            }
            scan.findings.push(
                Finding::at(
                    file,
                    n,
                    1 + if ascii { m.start() } else { columns[m.start()] },
                    msg,
                )
                .rule(id, m.as_str().trim()),
            )
        }
    }
}
fn punctuation(file: &str, line: usize, text: &str, items: &mut Vec<Finding>) {
    static PAUSE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
        fancy_regex::Regex::new(r"^[^、。「」（）()]{1,8}?(?<![぀-ゟ])(?<!場合)(?:では|には|は)、")
            .unwrap()
    });
    if text.trim_start().starts_with('|') {
        return;
    }
    let plain = re!(r"\x{e000}+").replace_all(text, "X");
    let plain = re!(r"^\s*(?:[-*]|\d+\.)\s+").replace(&plain, "");
    for s in plain.split_inclusive(['。', '！', '？']).map(str::trim) {
        if !re!(r"[぀-ヿ]").is_match(s) {
            continue;
        }
        if re!(r"（[^（）]*）|「[^「」]*」|\([^()]*\)")
            .replace_all(s, "")
            .matches('、')
            .count()
            >= 4
        {
            items.push(Finding::at(file,line,1,"読点が4つ以上ある文です。並べるものは箇条書きにするか、文を分けます（docs/writing/japanese-guideline.md「読点」「文の組み立て」）").rule("ja-release-notes-commas",&s.chars().take(40).collect::<String>()));
        }
        if let Some(m) = PAUSE.find(s).unwrap() {
            items.push(Finding::at(file,line,1,"文の頭の短い主題のあとの、間を置くだけの読点です（docs/writing/japanese-guideline.md「読点」）").rule("ja-release-notes-pause-comma",m.as_str()))
        }
    }
}
fn breaks(file: &str, lines: &[&str], items: &mut Vec<Finding>) {
    let paragraph = |s: &str| {
        !s.is_empty()
            && !s.starts_with(char::is_whitespace)
            && !re!(r"^(?:#{1,6}\s|[-*]\s|\d+\.\s|\||<!--|---\s*$|```|~~~)").is_match(s)
    };
    let mut state = Markdown::default();
    for (i, &s) in lines.iter().enumerate() {
        if state.skip_block(i + 1, s) {
            continue;
        }
        let mut add = |col, what: &str| {
            items.push(Finding::at(file,i+1,col,"段落は1行に書き、ブロックの間は空行1つにします（docs/writing/japanese-guideline.md「書式」、docs/release-notes/README.md）").rule("release-notes-breaks",what))
        };
        let end = s.trim_end();
        if s != end {
            add(units(end) + 1, "行末の空白")
        }
        if end.ends_with('：') {
            add(units(end), "行末の「：」")
        }
        if i > 0 && end.is_empty() && lines[i - 1].trim().is_empty() {
            add(1, "空行が2つ続く")
        }
        if re!(r"^#{1,6}\s").is_match(s) {
            if i > 0 && !lines[i - 1].trim().is_empty() {
                add(1, "見出しの前に空行がない")
            }
            if lines.get(i + 1).is_some_and(|s| !s.trim().is_empty()) {
                add(1, "見出しのあとに空行がない")
            }
        } else if i > 0 && paragraph(s) && paragraph(lines[i - 1]) {
            add(1, "段落の途中の改行")
        }
    }
}
pub fn document(file: &str, s: &str, user: bool, scan: &mut Scan) {
    let mut state = Markdown::default();
    let mut extra = vec![];
    let lines: Vec<_> = s.split('\n').map(|s| s.trim_end_matches('\r')).collect();
    for (i, &raw) in lines.iter().enumerate() {
        let n = i + 1;
        let text = if locale(file) {
            value(raw)
        } else if state.skip_block(n, raw) {
            continue;
        } else {
            match state.prose(raw, file.ends_with(".mdx")) {
                Ok(text) => text,
                Err(msg) => {
                    scan.errors.push(Finding::at(file, n, 1, msg));
                    continue;
                }
            }
        };
        if let Some(text) = text
            && !text.trim().is_empty()
        {
            let heading = re!(r"^\s*#{1,6}\s").is_match(raw);
            check_line(file, n, &text, heading, user, scan);
            if notes(file) && !heading {
                punctuation(file, n, &text, &mut extra)
            }
        }
    }
    if state.exempt {
        scan.errors.push(Finding::at(file,lines.len(),1,"Unclosed writing-exempt-start. The check skips the rest of the document. Add <!-- writing-exempt-end --> on its own line after the last exempt line (docs/development.md#checking-prose-docswriting)."))
    }
    if notes(file) {
        scan.findings.extend(extra);
        breaks(file, &lines, &mut scan.findings)
    }
}
