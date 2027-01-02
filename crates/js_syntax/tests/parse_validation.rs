use js_common::AtomTable;
use js_syntax::{parse_module, parse_program, AstArena, ParseError};

fn parse_ok(src: &str) {
    let mut atoms = AtomTable::new();
    let mut arena = AstArena::new();
    parse_program(src, &mut atoms, &mut arena)
        .unwrap_or_else(|e| panic!("expected {src:?} to parse: {} at {:?}", e.message, e.span));
}

fn module_ok(src: &str) {
    let mut atoms = AtomTable::new();
    let mut arena = AstArena::new();
    parse_module(src, &mut atoms, &mut arena).unwrap_or_else(|e| {
        panic!(
            "expected module {src:?} to parse: {} at {:?}",
            e.message, e.span
        )
    });
}

fn parse_err(src: &str) -> ParseError {
    let mut atoms = AtomTable::new();
    let mut arena = AstArena::new();
    parse_program(src, &mut atoms, &mut arena)
        .expect_err(&format!("expected parse error for {src:?}"))
}

fn module_err(src: &str) -> ParseError {
    let mut atoms = AtomTable::new();
    let mut arena = AstArena::new();
    parse_module(src, &mut atoms, &mut arena)
        .expect_err(&format!("expected module parse error for {src:?}"))
}

fn assert_redecl(src: &str) {
    let err = parse_err(src);
    assert!(
        err.message.starts_with("Identifier '")
            && err.message.ends_with("' has already been declared"),
        "unexpected redeclaration error for {src:?}: {}",
        err.message
    );
}

fn assert_module_redecl(src: &str) {
    let err = module_err(src);
    assert!(
        err.message.starts_with("Identifier '")
            && err.message.ends_with("' has already been declared"),
        "unexpected module redeclaration error for {src:?}: {}",
        err.message
    );
}

#[test]
fn rejects_script_lexical_and_var_redeclarations() {
    for src in [
        "let x; let x;",
        "let x; var x;",
        "var x; let x;",
        "const x = 1; const x = 2;",
        "const x = 1; function x() {}",
        "function x() {} const x = 1;",
        "let x; class x {}",
        "class x {}; class x {}",
        "let [x, x] = [1, 2];",
        "const { a: x, b: x } = {};",
    ] {
        assert_redecl(src);
    }
    assert_eq!(
        parse_err("let x; let x;").message,
        "Identifier 'x' has already been declared"
    );
}

#[test]
fn allows_sloppy_var_and_function_redeclarations() {
    for src in [
        "var x; var x;",
        "function f() {} function f() {}",
        "var x; function x() {}",
        "function x() {} var x;",
        "var f; { function f() {} }",
        "let f; { function f() {} }",
        "{ function f() {} function f() {} }",
        "{ let x; } var x;",
        "var x; { let x; }",
        "let x; function f() { var x; }",
        "function f() { var x; { let x; } }",
        "function f() { { let x; } var x; }",
        "function f(a) { var a; }",
        "function f(a) { function a() {} }",
        "function f(a) { { let a; } }",
        "function f(a, a) { return a; }",
    ] {
        parse_ok(src);
    }
}

#[test]
fn rejects_var_conflicting_with_enclosing_lexical_bindings() {
    for src in [
        "let x; { var x; }",
        "{ let x; var x; }",
        "{ let x; { var x; } }",
        "function f() { let x; { var x; } }",
        "function f(a) { let a; }",
        "function f(a) { const a = 1; }",
        "function f(a) { class a {} }",
        "function f({ a }) { let a; }",
        "const f = (a) => { let a; };",
    ] {
        assert_redecl(src);
    }
}

#[test]
fn rejects_strict_block_function_conflicts_and_duplicates() {
    for src in [
        "\"use strict\"; { function f() {} function f() {} }",
        "\"use strict\"; switch (1) { case 1: function f() {} case 2: function f() {} }",
        "\"use strict\"; try {} catch (e) { function f() {} function f() {} }",
        "{ function f() {} let f; }",
        "{ function f() {} var f; }",
        "{ var f; function f() {} }",
        "\"use strict\"; { function f() {} let f; }",
    ] {
        assert_redecl(src);
    }
    parse_ok("switch (1) { case 1: function f() {} case 2: function f() {} }");
}

#[test]
fn rejects_switch_lexical_conflicts() {
    for src in [
        "switch (1) { case 1: let x; case 2: let x; }",
        "switch (1) { case 1: let x; case 2: var x; }",
        "let x; switch (1) { case 1: var x; }",
        "switch (1) { case 1: const x = 1; case 2: class x {} }",
    ] {
        assert_redecl(src);
    }
    parse_ok("switch (1) { case 1: let x; case 2: { let x; } }");
    parse_ok("switch (1) { case 1: { let x; } case 2: var x; }");
    parse_ok("switch (1) { case 1: let x; case 2: var y; }");
}

#[test]
fn rejects_catch_parameter_conflicts() {
    for src in [
        "try {} catch (e) { let e; }",
        "try {} catch (e) { const e = 1; }",
        "try {} catch (e) { class e {} }",
        "try {} catch (e) { function e() {} }",
    ] {
        assert_redecl(src);
    }
    parse_ok("try {} catch (e) { var e; }");
    parse_ok("try {} catch (e) { { let e; } }");
    parse_ok("try {} catch (e) { var e; let f; }");
    parse_ok("\"use strict\"; try {} catch (e) { var e; }");
    assert_redecl("let x; try {} catch (e) { var x; }");
}

#[test]
fn rejects_for_loop_lexical_and_var_conflicts() {
    for src in [
        "for (let x;;) var x;",
        "for (let x;;) { var x; }",
        "for (let x of []) var x;",
        "for (let x of []) { var x; }",
        "for (let x in {}) { var x; }",
        "for (let x, x;;) {}",
        "for (let [x, x] of []) {}",
        "for (const x = 1; false;) { var x; }",
    ] {
        assert_redecl(src);
    }
    parse_ok("for (let x;;) { let x; }");
    parse_ok("for (let x of []) { let x; }");
    parse_ok("for (var x;;) { let x; }");
    parse_ok("for (let x = 1; x < 2; x++) { var y; }");
    parse_ok("for (let x of []) { function f() {} }");
}

#[test]
fn rejects_module_redeclarations_and_import_conflicts() {
    for src in [
        "let x; let x;",
        "let x; var x;",
        "var x; let x;",
        "function f() {} function f() {}",
        "var f; function f() {}",
        "function f() {} var f;",
        "class C {} class C {}",
        "var C; class C {}",
        "import x from \"m\"; let x;",
        "import { x } from \"m\"; var x;",
        "import { x } from \"m\"; function x() {}",
        "import { x } from \"m\"; import { y as x } from \"m\";",
        "import x from \"m\"; import x from \"m\";",
        "export default function f() {}; let f;",
        "export default function f() {}; var f;",
        "export default class C {}; class C {}",
        "let x; { var x; }",
    ] {
        assert_module_redecl(src);
    }
    assert_eq!(
        module_err("export const x = 1; export const x = 2;").message,
        "Duplicate export of 'x'"
    );
    for src in [
        "var x; var x;",
        "export { x }; let x;",
        "export { x }; var x;",
        "import { x } from \"m\"; export { x };",
        "let x; { let x; }",
        "let x; { var y; }",
        "function f() {} let g;",
    ] {
        module_ok(src);
    }
}

#[test]
fn enforces_strict_mode_early_errors() {
    for src in [
        "\"use strict\"; with (obj) {}",
        "function f() { \"use strict\"; with (obj) {} }",
        "\"use strict\"; if (true) function f() {}",
        "\"use strict\"; while (false) function f() {}",
        "\"use strict\"; label: function f() {}",
        "\"use strict\"; for (;;) function f() {}",
        "\"use strict\"; var implements = 1;",
        "\"use strict\"; var interface = 1;",
        "\"use strict\"; var package = 1;",
        "\"use strict\"; var private = 1;",
        "\"use strict\"; var protected = 1;",
        "\"use strict\"; var public = 1;",
        "\"use strict\"; var static = 1;",
        "\"use strict\"; var x = static;",
        "\"use strict\"; function f(static) {}",
        "\"use strict\"; var eval = 1;",
        "\"use strict\"; let arguments = 1;",
        "\"use strict\"; function f(eval) {}",
        "\"use strict\"; function eval() {}",
        "\"use strict\"; eval = 1;",
        "\"use strict\"; arguments++;",
        "\"use strict\"; [eval] = [];",
        "\"use strict\"; ({ a: arguments } = {});",
        "\"use strict\"; try {} catch (eval) {}",
        "\"use strict\"; delete missingIdentifier;",
        "\"use strict\"; delete (missingIdentifier);",
        "\"use strict\"; function f(a, a) {}",
        "\"use strict\"; function f({ a }, a) {}",
        "function f(a, a = 1) {}",
        "function f(a, ...a) {}",
        "(a, a) => 1",
        "\"use strict\"; var x = 010;",
        "\"use strict\"; var s = \"\\1\";",
        "\"use strict\"; var s = \"\\01\";",
        "function f() { \"use strict\"; var x = 08; }",
        "function f() { \"use strict\"; eval = 1; }",
        "function f() { \"use strict\"; delete x; }",
        "function f() { \"use strict\"; var arguments = 1; }",
        "function f(a = 1) { \"use strict\"; }",
    ] {
        let _ = parse_err(src);
    }

    let with_err = parse_err("\"use strict\"; with (obj) {}");
    assert_eq!(
        with_err.message,
        "'with' statements are not allowed in strict mode"
    );
    let function_err = parse_err("\"use strict\"; if (true) function f() {}");
    assert_eq!(
        function_err.message,
        "In strict mode, function declarations can only appear at top level or inside a block"
    );

    // Sloppy mode keeps accepting these forms.
    for src in [
        "var static = 1;",
        "var implements = 1;",
        "var eval = 1;",
        "var arguments = 1;",
        "eval = 1;",
        "arguments++;",
        "var x = 010;",
        "var s = \"\\1\";",
        "var value = 1; delete value;",
        "if (true) function f() {}",
        "label: function f() {}",
    ] {
        parse_ok(src);
    }
}

#[test]
fn propagates_strictness_to_modules_classes_and_nested_functions() {
    for src in [
        "var static = 1;",
        "with (obj) {}",
        "var eval = 1;",
        "delete x;",
    ] {
        let _ = module_err(src);
    }
    for src in [
        "class C { m() { var eval = 1; } }",
        "class C { m() { var static = 1; } }",
        "class C { static { var implements = 1; } }",
        "class C { m() { delete x; } }",
    ] {
        let _ = parse_err(src);
    }
    for src in [
        "class C { m() { let x; let x; } }",
        "class C { static { let x; var x; } }",
        "class C { x = (() => { let y; var y; }); }",
    ] {
        assert_redecl(src);
    }
    for src in [
        "function outer() { \"use strict\"; function inner() { var eval = 1; } }",
        "function outer() { \"use strict\"; const f = () => { var arguments = 1; }; }",
    ] {
        let _ = parse_err(src);
    }
    parse_ok("class C { static { var x; var x; } }");
}

#[test]
fn validates_nested_function_and_class_scopes() {
    for src in [
        "const f = function () { let x; let x; };",
        "const f = () => { let x; var x; };",
        "const o = { m() { let x; let x; } };",
        "const o = { get x() { let y; let y; } };",
        "function f() { function g() { let x; let x; } }",
        "function f() { const g = function () { let x; var x; }; }",
        "const C = class { m() { let x; let x; } };",
    ] {
        assert_redecl(src);
    }
    for src in [
        "const f = function () { var x; var x; };",
        "const f = () => { var x; var x; };",
        "const o = { m() { var x; var x; } };",
        "function f() { function g() { var x; var x; } }",
        "const C = class { m() { var x; var x; } };",
    ] {
        parse_ok(src);
    }
}
