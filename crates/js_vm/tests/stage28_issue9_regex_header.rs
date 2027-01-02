use js_common::AtomTable;
use js_syntax::{parse_program, AstArena, Lexer, TokenKind};
use js_vm::{BufferHostHooks, Runtime};

fn eval(src: &str) -> String {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let val = rt
        .eval_script(realm, src, false)
        .unwrap_or_else(|e| panic!("eval failed: {} for {src}", rt.format_error(&e)));
    rt.format_value(val)
}

fn lex_kinds(src: &str) -> Vec<TokenKind> {
    let mut atoms = AtomTable::new();
    Lexer::new(src, &mut atoms)
        .tokenize()
        .unwrap_or_else(|e| panic!("lex failed for {src:?}: {}", e.message))
        .into_iter()
        .map(|t| t.kind)
        .collect()
}

fn parse_ok(src: &str) {
    let mut atoms = AtomTable::new();
    let mut arena = AstArena::new();
    parse_program(src, &mut atoms, &mut arena)
        .unwrap_or_else(|e| panic!("parse failed for {src:?}: {} at {:?}", e.message, e.span));
}

fn assert_lexes_regex(src: &str) {
    let kinds = lex_kinds(src);
    assert!(
        kinds.iter().any(|k| matches!(k, TokenKind::RegExp { .. })),
        "expected a RegExp token in {src:?}, got {kinds:?}"
    );
    assert!(
        !kinds.contains(&TokenKind::Slash),
        "unexpected division token in {src:?}: {kinds:?}"
    );
}

fn assert_lexes_division(src: &str) {
    let kinds = lex_kinds(src);
    assert!(
        !kinds.iter().any(|k| matches!(k, TokenKind::RegExp { .. })),
        "unexpected RegExp token in {src:?}: {kinds:?}"
    );
    assert!(
        kinds.contains(&TokenKind::Slash),
        "expected division token in {src:?}, got {kinds:?}"
    );
}

#[test]
fn lexer_recognizes_regex_after_control_flow_headers() {
    for src in [
        r#"if (true) /\s/.test(" ");"#,
        r#"if (x) /re/.test(s);"#,
        r#"if ((a)) /re/;"#,
        r#"if (")") /re/;"#,
        r#"if (/* ) */ true) /re/;"#,
        r#"if (`${")"}`) /re/;"#,
        r#"if (true)
            /re/;"#,
        r#"for (let i = 0; i < 1; i++) /\s/.test(" ");"#,
        r#"for (;;) /re/;"#,
        r#"for (let i = (0); i < 1; i++) /re/;"#,
        r#"for await (const x of xs) /re/;"#,
        r#"let k = 1; while (k--) /\s/.test(" ");"#,
        r#"while (x) /re/;"#,
        r#"while ((x)) /re/;"#,
        r#"with (obj) /re/.test(s);"#,
    ] {
        assert_lexes_regex(src);
    }
}

#[test]
fn lexer_keeps_division_after_grouping_calls_and_statements() {
    for src in [
        r#"(a + b) / c"#,
        r#"x = (a) / b"#,
        r#"f(a) / b"#,
        r#"if (x) (y) / z"#,
        r#"while (x) y / z"#,
        r#"for (;;) x / y"#,
        r#"for (let i = 0; i < 1; i++) x / y"#,
        r#"obj.if(x) / y"#,
        r#"obj?.if(x) / y"#,
        r#"obj.with(x) / y"#,
        r#"obj?.with(x) / y"#,
    ] {
        assert_lexes_division(src);
    }
}

#[test]
fn parses_regex_after_headers_including_empty_for_header() {
    for src in [
        r#"if (true) /\s/.test(" ");"#,
        r#"if ((a)) /re/;"#,
        r#"for (let i = 0; i < 1; i++) /\s/.test(" ");"#,
        r#"for (;;) /re/;"#,
        r#"while (x) /re/;"#,
        r#"for (;;) x / y;"#,
        r#"while (x) y / z;"#,
        r#"if (x) (y) / z;"#,
    ] {
        parse_ok(src);
    }
}

#[test]
fn executes_regex_literals_after_if_for_while_headers() {
    let out = eval(
        r#"
        let count = 0;
        for (let i = 0; i < 2; i++) /\s/.test(" ") && count++;
        if (true) /\s/.test(" ") && count++;
        let k = 1;
        while (k--) /\s/.test(" ") && count++;
        count;
        "#,
    );
    assert_eq!(out, "4");

    // Exact minimal repro shapes as statements.
    let out = eval(
        r#"
        let hit = 0;
        for (let i = 0; i < 1; i++) /\s/.test(" ");
        if (true) /\s/.test(" ");
        let k = 1;
        while (k--) /\s/.test(" ");
        if (true) /\s/.test(" ") && (hit = 1);
        hit;
        "#,
    );
    assert_eq!(out, "1");
}

#[test]
fn executes_nested_headers_and_header_contents_with_parens() {
    let out = eval(
        r#"
        let a = true;
        let count = 0;
        if ((a)) /\s/.test(" ") && count++;
        for (let i = (0); i < 1; i++) /\s/.test(" ") && count++;
        let k = 1;
        while ((k--)) /\s/.test(" ") && count++;
        if (")") /re/.test("re") && count++;
        if (/* ) */ true) /\(/.test("(") && count++;
        if (`${")"}`) /re/.test("re") && count++;
        if (true)
            /re/.test("re") && count++;
        count;
        "#,
    );
    assert_eq!(out, "7");
}

#[test]
fn division_remains_division_after_grouping_and_statements() {
    assert_eq!(eval("const a = 6, b = 4, c = 2; (a + b) / c;"), "5");
    assert_eq!(eval("let x; const a = 6, b = 2; x = (a) / b; x;"), "3");
    assert_eq!(
        eval("function f(v) { return v * 2; } const b = 2; f(3) / b;"),
        "3"
    );
    assert_eq!(
        eval(
            r#"
            let r = 0;
            const x = true, y = 8, z = 2;
            if (x) r = (y) / z;
            r;
            "#,
        ),
        "4"
    );
    assert_eq!(
        eval(
            r#"
            let r = 0;
            let x = true;
            const y = 8, z = 2;
            while (x) r = y / z, x = false;
            r;
            "#,
        ),
        "4"
    );
    assert_eq!(
        eval(
            r#"
            let r = 0;
            const x = 8, y = 2;
            for (let i = 0; i < 1; i++) r = x / y;
            r;
            "#,
        ),
        "4"
    );
    assert_eq!(
        eval(
            r#"
            const obj = {
                if(v) { return v * 2; },
                with(v) { return v * 3; },
            };
            const y = 2;
            obj.if(3) / y + obj.with(4) / y;
            "#,
        ),
        "9"
    );
}
