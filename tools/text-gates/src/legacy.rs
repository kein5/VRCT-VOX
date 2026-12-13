//! Source rules for the React frontend. Keep its i18next plural semantics
//! separate from Key::find, which only accepts the base of a plural.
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
fn literal(n: Node, s: &str) -> String {
    let raw = text(n, s);
    if n.kind() == "jsx_text" {
        return raw.to_owned();
    }
    let v = &raw[1..raw.len() - 1];
    if n.kind() == "template_string" {
        let mut out = String::new();
        for child in children(n) {
            if child.kind() == "template_substitution" {
                out.push(' ')
            } else if child.kind() == "escape_sequence" {
                let esc = text(child, s);
                out.push_str(
                    &serde_json::from_str::<String>(&format!("\"{esc}\""))
                        .unwrap_or_else(|_| esc.to_owned()),
                )
            } else {
                out.push_str(text(child, s))
            }
        }
        return out;
    }
    let json = if raw.starts_with('\'') {
        format!("\"{}\"", v.replace("\\'", "'").replace('"', "\\\""))
    } else {
        raw.into()
    };
    serde_json::from_str::<String>(&json).unwrap_or_else(|_| {
        v.replace("\\'", "'")
            .replace("\\n", "\n")
            .replace("\\t", "\t")
    })
}
fn literals<'a>(n: Node<'a>, s: &str, out: &mut Vec<Node<'a>>) {
    match n.kind() {
        "string" | "template_string" | "jsx_text" => out.push(n),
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
        let mut f = ctx.at(v);
        if v.kind() == "jsx_text" {
            let before = &raw[..raw.len() - raw.trim_start().len()];
            if let Some((_, tail)) = before.rsplit_once('\n') {
                f.line += before.matches('\n').count();
                f.column = 1 + super::units(tail)
            } else {
                f.column += super::units(before)
            }
        }
        ctx.hard(f, kind, &s)
    }
}
fn translate(n: Node, allow_group: bool, ctx: &mut Context) {
    match n.kind() {
        "string" | "template_string" => {
            let raw = text(n, ctx.code);
            if n.kind() == "template_string"
                && let Some((head, _)) = raw[1..].split_once("${")
            {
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
                    && let Some(first) = args.named_child(0)
                {
                    let mut values = vec![];
                    literals(first, s, &mut values);
                    checked.extend(values.iter().map(|v| v.id()));
                    let group = args.named_child(1).is_some_and(|options| {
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
            "jsx_text" => show(n, "jsx-text", ctx),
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
