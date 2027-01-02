use js_common::AtomTable;
use js_syntax::{parse_program, AstArena, LexError, Lexer, ParseError, Token, TokenKind};

fn tokenize(src: &str) -> (Vec<Token>, AtomTable) {
    let mut atoms = AtomTable::new();
    let tokens = Lexer::new(src, &mut atoms)
        .tokenize()
        .unwrap_or_else(|e| panic!("tokenize failed for {src:?}: {} at {:?}", e.message, e.span));
    (tokens, atoms)
}

fn ident_name(src: &str) -> String {
    let (tokens, atoms) = tokenize(src);
    assert_eq!(tokens.len(), 2, "expected one token for {src:?}");
    match tokens[0].kind {
        TokenKind::Ident(atom) => atoms.get(atom).to_string(),
        other => panic!("expected identifier for {src:?}, got {other:?}"),
    }
}

fn lex_error(src: &str) -> LexError {
    let mut atoms = AtomTable::new();
    Lexer::new(src, &mut atoms)
        .tokenize()
        .expect_err(&format!("expected lex error for {src:?}"))
}

fn parse_ok(src: &str) {
    let mut atoms = AtomTable::new();
    let mut arena = AstArena::new();
    parse_program(src, &mut atoms, &mut arena)
        .unwrap_or_else(|e| panic!("expected {src:?} to parse: {} at {:?}", e.message, e.span));
}

fn parse_err(src: &str) -> ParseError {
    let mut atoms = AtomTable::new();
    let mut arena = AstArena::new();
    parse_program(src, &mut atoms, &mut arena)
        .expect_err(&format!("expected {src:?} to fail parsing"))
}

#[test]
fn accepts_identifiers_from_diverse_scripts() {
    for (src, expected) in [
        ("café", "café"),
        ("π", "π"),
        ("Ж", "Ж"),
        ("مرحبا", "مرحبا"),
        ("नमस्ते", "नमस्ते"),
        ("变量", "变量"),
        ("日本語", "日本語"),
        ("한글", "한글"),
        ("\u{1D49C}", "\u{1D49C}"),
        ("a\u{0301}", "a\u{0301}"),
        ("_$a1", "_$a1"),
        ("$", "$"),
        ("_", "_"),
    ] {
        assert_eq!(ident_name(src), expected);
    }
}

#[test]
fn rejects_emoji_and_other_non_identifier_characters() {
    for src in ["😀", "a😀", "a\u{1F600}b", "a\u{00D7}b", "\u{00D7}"] {
        let err = lex_error(src);
        assert!(
            err.message.starts_with("unexpected character") || err.message == "expected identifier",
            "unexpected error for {src:?}: {}",
            err.message
        );
    }
}

#[test]
fn allows_other_id_start_characters() {
    for ch in ['\u{2118}', '\u{212E}', '\u{309B}', '\u{309C}'] {
        let src = format!("{ch}x");
        assert_eq!(ident_name(&src), src);
        let continue_src = format!("a{ch}");
        assert_eq!(ident_name(&continue_src), continue_src);
        let escaped = format!(r"\u{:04X}abc", ch as u32);
        assert_eq!(ident_name(&escaped), format!("{ch}abc"));
        let escaped_continue = format!(r"a\u{:04X}b", ch as u32);
        assert_eq!(ident_name(&escaped_continue), format!("a{ch}b"));
    }
    // Escaped forms can be used as binding names and property names.
    parse_ok(r"const \u2118 = 1; const o = { \u212E: 2 }; o.\u212E;");
    parse_ok(r"const \u{309B} = 1; const \u{309C} = 2;");
}

#[test]
fn allows_other_id_continue_characters_only_in_continue_position() {
    for ch in [
        '\u{00B7}', '\u{0387}', '\u{1369}', '\u{136A}', '\u{1371}', '\u{19DA}',
    ] {
        let src = format!("a{ch}b");
        assert_eq!(ident_name(&src), src);
        let escaped = format!(r"a\u{:04X}b", ch as u32);
        assert_eq!(ident_name(&escaped), format!("a{ch}b"));

        let start = format!("{ch}a");
        assert!(lex_error(&start)
            .message
            .starts_with("unexpected character"));
        let escaped_start = format!(r"\u{:04X}a", ch as u32);
        assert_eq!(
            lex_error(&escaped_start).message,
            "invalid identifier character in unicode escape"
        );
    }
    parse_ok("const a\u{00B7}b = 1; const c\u{0387}d = 2; const e\u{1369}f = 3;");
    parse_ok(r"const a\u00B7b = 1; const c\u{19DA}d = 2;");
}

#[test]
fn allows_zwnj_and_zwj_only_in_continue_position() {
    for ch in ['\u{200C}', '\u{200D}'] {
        let src = format!("a{ch}b");
        assert_eq!(ident_name(&src), src);
        let escaped = format!(r"a\u{:04X}b", ch as u32);
        assert_eq!(ident_name(&escaped), format!("a{ch}b"));

        let start = format!("{ch}a");
        assert!(lex_error(&start)
            .message
            .starts_with("unexpected character"));
        let escaped_start = format!(r"\u{:04X}a", ch as u32);
        assert_eq!(
            lex_error(&escaped_start).message,
            "invalid identifier character in unicode escape"
        );
    }
    parse_ok(r"const a\u200Cb = 1; const c\u200Dd = 2; const e\u{200C}f = 3;");
}

#[test]
fn escaped_identifiers_work_in_bindings_properties_labels_and_private_names() {
    parse_ok(r"const \u2118 = 1; let o = { \u2118: \u2118 }; o.\u2118;");
    parse_ok(r"const o = { \u0069f: 1 }; o.\u0069f;");
    parse_ok(r"\u2118: while (true) { break \u2118; }");
    parse_ok(r"class C { #\u2118 = 1; m() { return this.#\u2118; } }");
    parse_ok("const ℘ = 1; ℘: while (true) { break ℘; } class C { #℘ = 1; }");
}

#[test]
fn escaped_reserved_words_remain_rejected_as_identifiers() {
    for src in [
        r"var \u0069f = 1;",
        r"var \u{69}f = 1;",
        r"\u0063onst x = 1;",
        r"let \u0069f = 1;",
        r"\u0069f (true);",
    ] {
        let _ = parse_err(src);
    }

    // Keywords are still valid as property names even when escaped.
    parse_ok(r"const o = { \u0069f: 1 }; o.\u0069f;");
}

#[test]
fn rejects_invalid_unicode_escapes_in_identifiers() {
    for (src, message) in [
        (
            r"\u0030abc",
            "invalid identifier character in unicode escape",
        ),
        (
            r"a\u0020b",
            "invalid identifier character in unicode escape",
        ),
        (r"\uD800", "invalid unicode escape in identifier"),
        (r"\u{110000}", "unicode code point out of range"),
        (r"\u{}", "unterminated unicode escape"),
        (r"\u{41", "unterminated unicode escape"),
        (r"\u12", "incomplete unicode escape"),
        (r"\u12xz", "invalid unicode escape"),
        (
            r"\u{1F600}",
            "invalid identifier character in unicode escape",
        ),
        (
            r"a\u{1F600}",
            "invalid identifier character in unicode escape",
        ),
        (r"#\u0030", "invalid identifier character in unicode escape"),
        (r"#\u0020", "invalid identifier character in unicode escape"),
        (
            r"#\u{1F600}",
            "invalid identifier character in unicode escape",
        ),
    ] {
        let err = lex_error(src);
        assert_eq!(err.message, message, "wrong error for {src:?}");
    }
    assert_eq!(lex_error("# 1").message, "expected identifier after '#'");
}
