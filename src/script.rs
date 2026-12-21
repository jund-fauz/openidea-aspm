//! What the editor providers need from a source file: its global functions and its conflict markers.

/// Offset of the name, and the name, of every global function the Apps Script editor can run:
/// declared directly in the file, with a body, and not ending in `_` (private in Apps Script).
pub fn global_functions(text: &str) -> Vec<(usize, &str)> {
    let tokens = tokens(text);
    let mut out = Vec::new();
    let mut depth = 0i32;
    for (i, t) in tokens.iter().enumerate() {
        match t.text {
            "{" | "(" | "[" => depth += 1,
            "}" | ")" | "]" => depth -= 1,
            "function" if depth == 0 && starts_statement(text, &tokens, i) => {
                let mut next = i + 1;
                if tokens.get(next).is_some_and(|t| t.text == "*") {
                    next += 1;
                }
                let Some(name) = tokens.get(next).filter(|t| t.word) else {
                    continue;
                };
                if !name.text.ends_with('_') && has_body(text, &tokens[next + 1..]) {
                    out.push((name.start, name.text));
                }
            }
            _ => {}
        }
    }
    out
}

#[derive(Debug)]
struct Token<'a> {
    start: usize,
    text: &'a str,
    /// An identifier, keyword or number.
    word: bool,
}

/// `function` begins a declaration rather than a function expression.
fn starts_statement(text: &str, tokens: &[Token], mut i: usize) -> bool {
    if i > 0 && tokens[i - 1].text == "async" {
        i -= 1;
    }
    let Some(prev) = i.checked_sub(1).map(|p| &tokens[p]) else {
        return true;
    };
    // A return type, as in `(): void`, ends the declaration before
    let typed = i >= 2 && tokens[i - 2].text == ":";
    match prev.text {
        ";" | "}" | "export" | "default" => true,
        ")" | "]" => text[prev.start..tokens[i].start].contains('\n'),
        "return" | "typeof" | "void" | "new" | "delete" | "in" | "of" | "instanceof" | "await"
        | "yield" | "declare"
            if !typed =>
        {
            false
        }
        // A value that ends its line; after an operator the expression goes on.
        t => {
            (prev.word || t.starts_with(['"', '\'', '`', '/']))
                && text[prev.start + t.len()..tokens[i].start].contains('\n')
        }
    }
}

/// Whether the declaration after its name has a body: a TypeScript overload has none.
fn has_body(text: &str, rest: &[Token]) -> bool {
    let mut depth = 0i32;
    let mut parameters = false;
    let mut end = 0;
    for t in rest {
        match t.text {
            "{" if depth == 0 => return parameters,
            ";" if depth == 0 => return false,
            "function" | "export"
                if depth == 0 && parameters && text[end..t.start].contains('\n') =>
            {
                return false;
            }
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth -= 1;
                parameters |= depth == 0;
            }
            _ => {}
        }
        end = t.start + t.text.len();
    }
    false
}

/// The significant tokens: comments are dropped, strings, templates and regular expressions are one each.
fn tokens(text: &str) -> Vec<Token<'_>> {
    let b = text.as_bytes();
    let mut out: Vec<Token> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        let c = b[i];
        let word = is_word(c);
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        } else if b[i..].starts_with(b"//") || (start == 0 && b.starts_with(b"#!")) {
            i += b[i..]
                .iter()
                .position(|&c| c == b'\n')
                .unwrap_or(b.len() - i);
            continue;
        } else if b[i..].starts_with(b"/*") {
            i = text[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
            continue;
        } else if word {
            while i < b.len() && is_word(b[i]) {
                i += 1;
            }
        } else if matches!(c, b'"' | b'\'') {
            i = quoted(b, i, c);
        } else if c == b'`' {
            i = template(b, i);
        } else if c == b'/' && regex_allowed(out.last()) {
            i = regex(b, i);
        } else {
            i += 1;
        }
        out.push(Token {
            start,
            text: &text[start..i],
            word,
        });
    }
    out
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$') || c >= 0x80
}

/// The end of a string on one line; an unclosed one ends with its line.
fn quoted(b: &[u8], start: usize, quote: u8) -> usize {
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'\n' => return i,
            c if c == quote => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

fn template(b: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'`' => return i + 1,
            b'$' if b.get(i + 1) == Some(&b'{') => i = substitution(b, i + 2),
            _ => i += 1,
        }
    }
    b.len()
}

/// The end of a template's `${...}`, given the offset after `${`.
fn substitution(b: &[u8], mut i: usize) -> usize {
    let mut depth = 1;
    while i < b.len() {
        match b[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            q @ (b'"' | b'\'') => {
                i = quoted(b, i, q);
                continue;
            }
            b'`' => {
                i = template(b, i);
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

/// `/` starts a regular expression, not a division, where a value is expected.
fn regex_allowed(prev: Option<&Token>) -> bool {
    let Some(prev) = prev else { return true };
    match prev.text {
        "return" | "typeof" | "case" | "in" | "of" | "delete" | "void" | "throw" | "new"
        | "else" | "do" => true,
        ")" | "]" | "}" => false,
        t => !prev.word && !t.starts_with(['"', '\'', '`']) && !(t.len() > 1 && t.starts_with('/')),
    }
}

fn regex(b: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    let mut class = false;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            // Not a regular expression after all
            b'\n' => return start + 1,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => {
                i += 1;
                while i < b.len() && is_word(b[i]) {
                    i += 1;
                }
                return i;
            }
            _ => {}
        }
        i += 1;
    }
    start + 1
}

/// The conflict markers ASPM leaves in a file: the zero-based line of the first one, and whose side
/// the other one is.
pub fn conflict(text: &str) -> Option<(u32, &'static str)> {
    let mut lines = text.lines().zip(0u32..);
    let (_, line) = lines.find(|(l, _)| l.starts_with("<<<<<<< "))?;
    lines.find(|(l, _)| l.starts_with("======="))?;
    let (end, _) = lines.find(|(l, _)| l.starts_with(">>>>>>> "))?;
    Some((
        line,
        if end.starts_with(">>>>>>> STASH") {
            "Stash"
        } else {
            "Google"
        },
    ))
}
