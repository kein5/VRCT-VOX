//! Source rules for the React frontend. Keep its i18next plural semantics
//! separate from Key::find, which only accepts the base of a plural.
mod entities;
use super::source::*;
use tree_sitter::{Language, Node};
pub fn language(file: &str) -> Language {
    if file.ends_with(".tsx") {
        tree_sitter_typescript::LANGUAGE_TSX.into()
    } else if file.ends_with(".ts") {
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
    } else {
        tree_sitter_javascript::LANGUAGE.into()
    }
}
fn attribute(name: &str) -> bool {
    matches!(
        name,
        "title"
            | "placeholder"
            | "alt"
            | "label"
            | "tooltip"
            | "description"
            | "caption"
            | "heading"
            | "ariaLabel"
            | "aria-label"
            | "aria-description"
            | "aria-placeholder"
            | "aria-roledescription"
            | "aria-valuetext"
    )
}
fn property(name: &str) -> bool {
    attribute(name) && !name.starts_with("aria-") || matches!(name, "aria-label" | "desc")
}
// JS strings and template quasis use the same escapes. Collect UTF-16 units
// so two adjacent Unicode escapes can form one supplementary character.
fn cooked(raw: &str) -> String {
    if !raw.contains('\\') {
        return raw.to_owned();
    }
    let mut out = Vec::with_capacity(raw.len());
    let mut input = raw.chars().peekable();
    while let Some(mut c) = input.next() {
        if c == '\\' {
            let Some(escape) = input.next() else { break };
            c = match escape {
                '\n' | '\u{2028}' | '\u{2029}' => continue,
                '\r' => {
                    input.next_if_eq(&'\n');
                    continue;
                }
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'b' => '\x08',
                'f' => '\x0c',
                'v' => '\x0b',
                '0' => '\0',
                'u' if input.next_if_eq(&'{').is_some() => {
                    let hex: String = input.by_ref().take_while(|&v| v != '}').collect();
                    u32::from_str_radix(&hex, 16)
                        .ok()
                        .and_then(char::from_u32)
                        .unwrap_or(char::REPLACEMENT_CHARACTER)
                }
                'x' | 'u' => {
                    let hex: String = input
                        .by_ref()
                        .take(if escape == 'x' { 2 } else { 4 })
                        .collect();
                    out.push(u16::from_str_radix(&hex, 16).unwrap_or(0xfffd));
                    continue;
                }
                other => other,
            }
        }
        out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    String::from_utf16_lossy(&out)
}
// Tree-sitter rejects bare ampersands and some valid JSX references.
// Locate JSX spans with a same-width placeholder that also parses as a
// JS operator (&, &&, &=). Only mask JSX in the definitive parse so that
// syntax errors elsewhere are still reported against the original source.
pub fn parse_jsx_references(
    parser: &mut tree_sitter::Parser,
    code: &str,
) -> Option<tree_sitter::Tree> {
    if !code.contains('&') {
        return None;
    }
    let probe = code.replace('&', "|");
    let tree = parser.parse(&probe, None)?;
    let mut masked = code.to_owned();
    visit(tree.root_node(), &mut |node| {
        if node.kind() == "jsx_text"
            || (node.kind() == "string"
                && node.parent().is_some_and(|p| p.kind() == "jsx_attribute"))
        {
            let range = node.byte_range();
            masked.replace_range(range.clone(), &probe[range]);
            return false;
        }
        true
    });
    if masked == code {
        return None;
    }
    let recovered = parser.parse(&masked, None)?;
    (!recovered.root_node().has_error()).then_some(recovered)
}
// Quoted attributes and JSX text use character references, not JS escapes.
// Decode once so &amp;times; stays literal after one pass.
fn decode_jsx(body: &str) -> String {
    re!(r"&(#x[0-9a-fA-F]+|#[0-9]+|[a-zA-Z][a-zA-Z0-9]*);")
        .replace_all(body, |m: &regex::Captures| {
            let name = &m[1];
            let decoded = if let Some(hex) = name.strip_prefix("#x") {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
            } else if let Some(decimal) = name.strip_prefix('#') {
                decimal.parse().ok().and_then(char::from_u32)
            } else {
                entities::named(name)
            };
            decoded.map_or_else(|| m[0].to_owned(), |c| c.to_string())
        })
        .into_owned()
}
fn literal(n: Node, s: &str) -> String {
    let raw = text(n, s);
    let body = &raw[1..raw.len() - 1];
    if n.parent().is_some_and(|p| p.kind() == "jsx_attribute") {
        return decode_jsx(body);
    }
    if n.kind() != "template_string" {
        return cooked(body);
    }
    let mut out = String::new();
    let mut start = n.start_byte() + 1;
    for expr in children(n)
        .into_iter()
        .filter(|c| c.kind() == "template_substitution")
    {
        out.push_str(&cooked(&s[start..expr.start_byte()]));
        out.push(' ');
        start = expr.end_byte();
    }
    out.push_str(&cooked(&s[start..n.end_byte() - 1]));
    out
}
fn literals<'a>(n: Node<'a>, s: &str, out: &mut Vec<Node<'a>>) {
    match n.kind() {
        "string" | "template_string" => out.push(n),
        "ternary_expression" => {
            for key in ["consequence", "alternative"] {
                if let Some(branch) = n.child_by_field_name(key) {
                    literals(branch, s, out)
                }
            }
        }
        "binary_expression"
            if n.child_by_field_name("operator")
                .is_some_and(|op| matches!(text(op, s), "&&" | "||" | "??")) =>
        {
            for c in children(n) {
                literals(c, s, out)
            }
        }
        "jsx_expression" | "as_expression" | "non_null_expression" | "parenthesized_expression" => {
            if let Some(v) = n.named_child(0) {
                literals(v, s, out)
            }
        }
        _ => {}
    }
}
fn show(n: Node, kind: &str, ctx: &mut Context) {
    let mut values = vec![];
    literals(n, ctx.code, &mut values);
    for v in values {
        let raw = literal(v, ctx.code);
        let s = collapse(&raw);
        if !ctx.terms.needs(&s) || (!kind.starts_with("jsx-") && identifier(&s)) {
            continue;
        }
        ctx.hard(ctx.at(v), kind, &s)
    }
}
// Babel reports one JSXText for the whole run, including any intervening
// whitespace. Expressions and nested elements each start a new run.
fn jsx_text(first: Node, ctx: &mut Context) {
    let part = |node: Node| matches!(node.kind(), "jsx_text" | "html_character_reference");
    if first.prev_named_sibling().is_some_and(part) {
        return;
    }
    let mut last = first;
    while let Some(next) = last.next_named_sibling().filter(|n| part(*n)) {
        last = next;
    }
    let raw = decode_jsx(&ctx.code[first.start_byte()..last.end_byte()]);
    let value = collapse(&raw);
    if !ctx.terms.needs(&value) {
        return;
    }
    let mut f = ctx.at(first);
    let before = &raw[..raw.len() - raw.trim_start().len()];
    if let Some((_, tail)) = before.rsplit_once('\n') {
        f.line += before.matches('\n').count();
        f.column = 1 + super::units(tail)
    } else {
        f.column += super::units(before)
    }
    ctx.hard(f, "jsx-text", &value)
}
fn translate(n: Node, allow_group: bool, ctx: &mut Context) {
    match n.kind() {
        "string" | "template_string" => {
            if n.kind() == "template_string"
                && let Some(expr) = children(n)
                    .into_iter()
                    .find(|c| c.kind() == "template_substitution")
            {
                let head = cooked(&ctx.code[n.start_byte() + 1..expr.start_byte()]);
                if let Some((prefix, _)) = head.rsplit_once('.')
                    && !prefix.is_empty()
                    && !ctx.index.branches.contains(prefix)
                {
                    ctx.key(n, Some(format!(
                        "\"{head}${{...}}\" starts with \"{prefix}\", which is not a group in the reference locale"
                    )))
                }
            } else {
                ctx.key(
                    n,
                    ctx.index.resolve(&literal(n, ctx.code), allow_group, false),
                )
            }
        }
        "ternary_expression" => {
            for key in ["consequence", "alternative"] {
                if let Some(branch) = n.child_by_field_name(key) {
                    translate(branch, allow_group, ctx)
                }
            }
        }
        "parenthesized_expression" => {
            if let Some(child) = n.named_child(0) {
                translate(child, allow_group, ctx)
            }
        }
        _ => {}
    }
}
pub fn scan(root: Node, ctx: &mut Context) {
    if root.has_error() {
        let mut first = None;
        visit(root, &mut |n| {
            if n.is_error() || n.is_missing() {
                let token = if n.is_error()
                    && n.child(0)
                        .is_some_and(|c| matches!(c.kind(), "const" | "let" | "var"))
                {
                    n.child(1).unwrap_or(n)
                } else {
                    n
                };
                first.get_or_insert_with(|| ctx.at(token));
            }
            first.is_none()
        });
        let mut error = first.unwrap_or_else(|| ctx.at(root));
        error.message = format!(
            "cannot parse: Unexpected token ({}:{})",
            error.line,
            error.column - 1
        );
        ctx.scan.errors.push(error);
        return;
    }
    let s = ctx.code;
    let mut checked = std::collections::HashSet::new();
    visit(root, &mut |n| {
        match n.kind() {
            "call_expression" => {
                if let (Some(func), Some(args)) = (
                    n.child_by_field_name("function"),
                    n.child_by_field_name("arguments"),
                ) && (text(func, s) == "t" || text(func, s).ends_with(".t"))
                {
                    let mut arguments = children(args).into_iter().filter(|c| !c.is_extra());
                    let Some(first) = arguments.next() else {
                        return true;
                    };
                    let mut values = vec![];
                    literals(first, s, &mut values);
                    checked.extend(values.iter().map(|v| v.id()));
                    let group = arguments.next().is_some_and(|options| {
                        options.kind() == "object"
                            && children(options).iter().any(|p| {
                                p.child_by_field_name("key").is_some_and(|k| {
                                    text(k, s).trim_matches(['\'', '"']) == "returnObjects"
                                }) && p
                                    .child_by_field_name("value")
                                    .is_some_and(|v| v.kind() == "true")
                            })
                    });
                    translate(first, group, ctx)
                }
            }
            "jsx_attribute" | "pair" => {
                if let (Some(k), Some(v)) = (n.named_child(0), n.named_child(1)) {
                    let key = text(k, s).trim_matches(['\'', '"']);
                    if n.kind() == "pair" {
                        if property(key) {
                            show(v, &format!("property:{key}"), ctx)
                        }
                    } else if key == "i18nKey" && v.kind() == "string" {
                        checked.insert(v.id());
                        translate(v, false, ctx)
                    } else if attribute(key) {
                        show(v, &format!("attribute:{key}"), ctx)
                    }
                }
            }
            "jsx_text" | "html_character_reference"
                if n.parent().is_some_and(|p| p.kind() == "jsx_element") =>
            {
                jsx_text(n, ctx)
            }
            "jsx_expression" if n.parent().is_some_and(|p| p.kind() == "jsx_element") => {
                show(n, "jsx-expression", ctx)
            }
            "string"
                if !checked.contains(&n.id())
                    && !n.parent().is_some_and(|p| {
                        matches!(p.kind(), "import_statement" | "export_statement")
                    }) =>
            {
                let k = literal(n, s);
                if looks_like_key(&k, ctx.index, false) {
                    ctx.key(n, ctx.index.resolve(&k, true, false))
                }
            }
            _ => {}
        }
        true
    })
}
