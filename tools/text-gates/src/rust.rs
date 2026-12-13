//! Follow string values out of branches and wrappers to the widget or key
//! lookup that consumes them. A condition, a pattern or an index is not a label.
use super::{Finding, source::*};
use tree_sitter::Node;

fn label(name: &str, count: usize, pos: usize) -> Option<bool> {
    let place = (count, pos);
    Some(match name {
        "label" | "error" => false,
        "text" => matches!(place, (1, 0) | (4, 2)),
        "heading" | "title" | "set_title" | "bold" | "italic" | "button" | "badge"
        | "placeholder" | "description" | "aria_label" | "aria_value" | "alt" | "alert"
        | "confirm" | "cancel" | "empty" | "field" | "menu" | "menu_item" | "menu_label"
        | "submenu" | "collapsible" | "sidebar_label" => place == (1, 0),
        "checkbox" | "switch" | "toggle" | "alert_dialog" => place == (2, 1),
        "radio" => place == (3, 2),
        "tooltip" | "item" => matches!(place, (1, 0) | (2, 1)),
        "toast" => matches!(place, (1, 0) | (3, 2)),
        "link" | "tag" | "action" => place == (2, 0),
        "section_header" => matches!(place, (4, 2 | 3)),
        "setting_group" => place == (4, 2),
        "setting_row" | "setting_row_with_focus" => matches!(place, (5, 2 | 3)),
        "status_readout" => place == (4, 3),
        _ => return None,
    })
}
// all(test, ...) requires a test build; any(test, windows) does not.
fn only_test(pred: &str) -> bool {
    if pred == "test" {
        return true;
    }
    let Some((name, body)) = pred.strip_suffix(')').and_then(|s| s.split_once('(')) else {
        return false;
    };
    let mut depth = 0;
    let mut parts = body
        .split(|ch| {
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            ch == ',' && depth == 0
        })
        .filter(|s| !s.is_empty());
    match name {
        "all" => parts.any(only_test),
        "any" => !body.is_empty() && parts.all(only_test),
        _ => false,
    }
}
fn test_attr(s: &str) -> bool {
    let compact = s.split_whitespace().collect::<String>();
    let Some(inner) = compact
        .split_once('[')
        .and_then(|(_, s)| s.strip_suffix(']'))
    else {
        return false;
    };
    inner == "test"
        || inner
            .strip_prefix("cfg(")
            .and_then(|s| s.strip_suffix(')'))
            .is_some_and(only_test)
}
fn walk(n: Node, ctx: &mut Context) {
    match n.kind() {
        "string_literal" | "raw_string_literal" => {
            check(n, ctx);
            return;
        }
        "attribute_item" | "inner_attribute_item" | "line_comment" | "block_comment" => return,
        _ => {}
    }
    let mut skip = false;
    let mut cursor = n.walk();
    for child in n.named_children(&mut cursor) {
        match child.kind() {
            "line_comment" | "block_comment" => continue,
            "inner_attribute_item" if test_attr(text(child, ctx.code)) => return,
            "attribute_item" => {
                if test_attr(text(child, ctx.code)) {
                    // For a match arm the attribute belongs to the arm itself.
                    if matches!(n.kind(), "match_arm" | "field_initializer" | "enum_variant") {
                        return;
                    }
                    skip = true
                }
            }
            _ => {
                if !std::mem::take(&mut skip) {
                    walk(child, ctx)
                }
            }
        }
    }
}
fn comparison(n: Node, s: &str) -> bool {
    n.kind() == "binary_expression"
        && n.child_by_field_name("operator")
            .is_some_and(|op| matches!(text(op, s), "==" | "!=" | "<" | ">" | "<=" | ">="))
}
fn tested(mut n: Node, s: &str) -> bool {
    while let Some(p) = n.parent() {
        if p.kind().ends_with("_pattern")
            || comparison(p, s)
            || p.child_by_field_name("condition") == Some(n)
            || p.kind() == "match_expression" && p.child_by_field_name("value") == Some(n)
        {
            return true;
        }
        if matches!(p.kind(), "block" | "arguments") {
            break;
        }
        n = p;
    }
    false
}
enum Use<'a> {
    Key,
    Widget(&'a str, bool),
    Other,
}
fn consumer<'a>(mut n: Node, s: &'a str) -> Use<'a> {
    let mut wrapped = false;
    while let Some(p) = n.parent() {
        match p.kind() {
            "closure_expression" if n.kind() != "block" => wrapped = true,
            "arguments" => {
                let Some(call) = p.parent().and_then(|c| c.child_by_field_name("function")) else {
                    break;
                };
                let name = text(
                    call.child_by_field_name("field")
                        .or_else(|| call.child_by_field_name("name"))
                        .unwrap_or(call),
                    s,
                );
                if !wrapped
                    && name == "find"
                    && call.child_by_field_name("path").is_some_and(|path| {
                        text(path.child_by_field_name("name").unwrap_or(path), s) == "Key"
                    })
                {
                    return Use::Key;
                }
                if !matches!(name, "Some" | "from") {
                    let args: Vec<_> = children(p).into_iter().filter(|c| !c.is_extra()).collect();
                    let pos = args.iter().position(|&arg| arg == n).unwrap_or(args.len());
                    if let Some(word) = label(name, args.len(), pos) {
                        return Use::Widget(name, word);
                    }
                    break;
                }
                wrapped = true;
            }
            "macro_invocation" => {
                if !p
                    .child_by_field_name("macro")
                    .is_some_and(|v| matches!(text(v, s), "format" | "format_args" | "concat"))
                {
                    break;
                }
                wrapped = true
            }
            "block" => {
                if n.next_named_sibling().is_some_and(|v| !v.is_extra()) {
                    break;
                }
            }
            "expression_statement" => {
                if text(p, s).trim_end().ends_with(';') {
                    break;
                }
            }
            "if_expression" if p.child_by_field_name("condition") == Some(n) => break,
            "match_arm" if p.child_by_field_name("value") != Some(n) => break,
            "match_expression" if n.kind() != "match_block" => break,
            "index_expression" if p.named_child(0) != Some(n) => break,
            "binary_expression" if comparison(p, s) => break,
            "call_expression" if n.kind() != "arguments" => break,
            "call_expression"
            | "token_tree"
            | "parenthesized_expression"
            | "tuple_expression"
            | "reference_expression"
            | "array_expression"
            | "if_expression"
            | "else_clause"
            | "match_block"
            | "match_expression"
            | "match_arm"
            | "index_expression"
            | "binary_expression"
            | "try_expression"
            | "field_expression" => {}
            _ => break,
        }
        n = p
    }
    Use::Other
}
pub fn decode(raw: &str) -> String {
    if raw.starts_with('r') {
        return raw
            .split_once('"')
            .and_then(|(_, s)| s.rsplit_once('"'))
            .map(|(s, _)| s.to_owned())
            .unwrap_or_default();
    }
    let mut out = String::new();
    let mut chars = raw
        .trim_start_matches('"')
        .strip_suffix('"')
        .unwrap_or_default()
        .chars()
        .peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(next) = chars.next() else { break };
        match next {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            '\n' | '\r' => while chars.next_if(|c| c.is_whitespace()).is_some() {},
            'u' if chars.next_if_eq(&'{').is_some() => {
                let hex: String = chars
                    .by_ref()
                    .take_while(|&c| c != '}')
                    .filter(|&c| c != '_')
                    .collect();
                if !hex.is_empty()
                    && hex.len() <= 6
                    && let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                {
                    out.push(c)
                }
            }
            'x' => {
                let hex = chars.by_ref().take(2).collect::<String>();
                if let Ok(v) = u8::from_str_radix(&hex, 16) {
                    out.push(v as char)
                }
            }
            other => out.push(other),
        }
    }
    out
}
fn check(n: Node, ctx: &mut Context) {
    let raw = text(n, ctx.code);
    if raw.starts_with(['b', 'c']) || ctx.ignored(n.start_position().row + 1) {
        return;
    }
    let value = decode(raw);
    let usage = consumer(n, ctx.code);
    let strict = matches!(usage, Use::Key);
    if strict || (!tested(n, ctx.code) && looks_like_key(&value, ctx.index, true)) {
        ctx.key(n, ctx.index.resolve(&value, !strict, strict));
        return;
    }
    let s = collapse(&value);
    if re!(r"[\p{Hiragana}\p{Katakana}\p{Han}]").is_match(&s) {
        ctx.hard(ctx.at(n), "rust-text", &s);
        return;
    }
    let Use::Widget(name, word) = usage else {
        return;
    };
    let plain = s.replace("{{", " ").replace("}}", " ");
    if (!identifier(&s) || word && re!(r"^[a-z]+$").is_match(&s))
        && ctx
            .terms
            .needs(&re!(r"\{[^{}]*\}").replace_all(&plain, " "))
    {
        ctx.hard(ctx.at(n), &format!("rust-call:{name}"), &s)
    }
}
pub fn scan(root: Node, ctx: &mut Context) {
    // A broken escape may leave no complete string node. Recover the location
    // independently and still check the literals after it.
    let mut repaired = None;
    if ctx.code.contains("\\u") {
        for m in re!(r"\\u").find_iter(ctx.code) {
            let tail = &ctx.code[m.start()..];
            if re!(r"^\\u\{((?:[0-9a-fA-F]_*){1,6})\}")
                .captures(tail)
                .is_some_and(|c| {
                    u32::from_str_radix(&c[1].replace('_', ""), 16).is_ok_and(|v| v <= 0x10ffff)
                })
            {
                continue;
            }
            let mut node = root
                .descendant_for_byte_range(m.start(), m.end())
                .unwrap_or(root);
            while let Some(p) = node.parent() {
                if matches!(
                    node.kind(),
                    "string_literal"
                        | "line_comment"
                        | "block_comment"
                        | "raw_string_literal"
                        | "ERROR"
                ) {
                    break;
                }
                node = p;
            }
            if !matches!(node.kind(), "string_literal" | "ERROR") {
                continue;
            }
            let before = &ctx.code[..m.start()];
            if before.chars().rev().take_while(|&c| c == '\\').count() % 2 == 1 {
                continue;
            }
            repaired
                .get_or_insert_with(|| ctx.code.to_owned())
                .replace_range(m.start()..m.end(), "  ");
            ctx.scan.errors.push(Finding::at(
                ctx.file,
                before.matches('\n').count() + 1,
                super::units(before.rsplit('\n').next().unwrap()) + 1,
                r#"\u{ is not a Unicode escape: it needs 1 to 6 hex digits and a "}""#,
            ))
        }
    }
    // The grammar rejects separators in Unicode escapes. Parse a same-size
    // copy and read values from the original byte ranges.
    let code = repaired.as_deref().unwrap_or(ctx.code);
    let parseable = re!(r"\\u\{[0-9a-fA-F_]*_[0-9a-fA-F_]*\}")
        .replace_all(code, |c: &regex::Captures| " ".repeat(c[0].len()));
    if repaired.is_some() || matches!(parseable, std::borrow::Cow::Owned(_)) {
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .unwrap();
        let tree = parser.parse(parseable.as_ref(), None).unwrap();
        let mut recovered = Context {
            code,
            index: ctx.index,
            terms: ctx.terms,
            scan: ctx.scan,
            file: ctx.file,
            exempt: ctx.exempt.clone(),
        };
        walk(tree.root_node(), &mut recovered)
    } else {
        walk(root, ctx)
    }
}
