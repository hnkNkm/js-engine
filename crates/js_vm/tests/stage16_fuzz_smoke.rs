#![forbid(unsafe_code)]

use js_vm::{BufferHostHooks, Runtime, VmError};

const MAX_FUEL: u64 = 50_000;
const SOUP_CASES: usize = 700;
const STRUCTURED_CASES: usize = 200;

const TOKENS: &[&str] = &[
    // identifiers / keywords
    "x",
    "y",
    "foo",
    "bar",
    "$a",
    "_b",
    "café",
    "π",
    "let",
    "const",
    "var",
    "function",
    "return",
    "if",
    "else",
    "while",
    "for",
    "class",
    "new",
    "typeof",
    "void",
    "delete",
    "in",
    "instanceof",
    "of",
    "this",
    "null",
    "true",
    "false",
    "undefined",
    "NaN",
    "Infinity",
    "throw",
    "try",
    "catch",
    "finally",
    "switch",
    "case",
    "default",
    "break",
    "continue",
    "import",
    "export",
    "from",
    "super",
    "extends",
    "static",
    "get",
    "set",
    "async",
    "await",
    "yield",
    // numbers / BigInt
    "0",
    "1",
    "42",
    "3.14",
    "1e10",
    "0x1f",
    "0b101",
    "0o77",
    "1_000",
    "123n",
    "1.5n",
    "999999999999999999999999999999n",
    "1e-5",
    ".5",
    "0xG",
    // strings / templates
    "'abc'",
    r#""def""#,
    r"'a\n\t\u0041'",
    r#""\u{1F600}""#,
    "`tmpl`",
    "`a${x}b`",
    "`${1+2}`",
    "`multi\nline`",
    "'😀'",
    r"'\x41'",
    r#""\0""#,
    "'unterminated",
    "`unterminated",
    "`a${1",
    // regex literals
    "/abc/",
    "/a+b*/gi",
    "/(a+)+b/",
    r"/\d+-\d+/",
    r"/[a-z\s]+/",
    r"/\u{1F600}/u",
    "/a/gg",
    r"/(a)\1/",
    "/[a-/",
    "/abc",
    // operators / punctuation / delimiters
    "{",
    "}",
    "(",
    ")",
    "[",
    "]",
    ";",
    ",",
    ".",
    "...",
    ":",
    "?",
    "+",
    "-",
    "*",
    "/",
    "%",
    "**",
    "++",
    "--",
    "=",
    "==",
    "===",
    "!=",
    "!==",
    "<",
    ">",
    "<=",
    ">=",
    "&&",
    "||",
    "??",
    "!",
    "~",
    "&",
    "|",
    "^",
    "<<",
    ">>",
    ">>>",
    "+=",
    "-=",
    "*=",
    "=>",
    "?.",
    "??=",
    "#x",
    "#",
    // comments
    "// comment\n",
    "/* block */",
    "/*",
    "*/",
    "//",
    // non-ASCII
    "日本語",
    "🚀",
];

const SEPARATORS: &[&str] = &["", " ", " ", "\n", "\t"];

const STMT_SNIPPETS: &[&str] = &[
    "let x = 0;",
    "const y = 1;",
    "var z = 'abc';",
    "x = x + 1;",
    "if (x < 3) { x++; } else { x--; }",
    "for (let i = 0; i < 4; i++) { x += i; }",
    "while (x > 0) { x--; }",
    "function f(a) { return a + 1; }",
    "const g = (a) => a * 2;",
    "const o = { a: 1, b: [2, 3] };",
    "const arr = [1, 2, 3].map((v) => v + x);",
    "`value ${x}`;",
    "try { throw new Error('x'); } catch (e) { x; }",
    "switch (x) { case 0: x = 1; break; default: x = 2; }",
    "class C { constructor() { this.v = x; } m() { return this.v; } }",
    "let gen = function*() { yield x; };",
    "x?.toString();",
    "3n ** 2n;",
    "/(a+)+b/.test('aaaaab');",
    "({}).toString();",
    "x = x ?? 0;",
];

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, upper: usize) -> usize {
        (self.next_u64() % upper as u64) as usize
    }

    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

fn random_soup(rng: &mut Rng) -> String {
    let token_count = 1 + rng.below(24);
    let mut source = String::new();
    for i in 0..token_count {
        if i > 0 {
            source.push_str(rng.pick(SEPARATORS));
        }
        source.push_str(rng.pick(TOKENS));
    }
    source
}

fn random_structured(rng: &mut Rng) -> String {
    let line_count = 1 + rng.below(5);
    let mut source = String::new();
    for _ in 0..line_count {
        source.push_str(rng.pick(STMT_SNIPPETS));
        source.push('\n');
    }
    source
}

fn curated_scripts() -> Vec<String> {
    let cases: Vec<String> = vec![
        String::new(),
        "   \n\t ".into(),
        "// only comment".into(),
        "/* block */".into(),
        "/* nested /* comment */".into(),
        "/* unclosed".into(),
        "// line\n1 + 1;".into(),
        format!("{} = 1;", "a".repeat(4096)),
        format!("'{}';", "x".repeat(8192)),
        format!("({}1{});", "(".repeat(64), ")".repeat(64)),
        format!("const a = {}1{};", "[".repeat(64), "]".repeat(64)),
        format!("{}1;{}", "{".repeat(64), "}".repeat(64)),
        "(((((((((((".into(),
        "[[[[[[[[[[".into(),
        "{{{{{{{{{{".into(),
        "'abc".into(),
        "\"abc".into(),
        "`abc".into(),
        "`abc${1".into(),
        "/abc".into(),
        "/[a-z/".into(),
        "/\\u{110000}/u".into(),
        "0x;".into(),
        "1__0;".into(),
        "1.5n;".into(),
        "0b102;".into(),
        "0o8;".into(),
        "1e;".into(),
        "0n;".into(),
        "123n + 456n;".into(),
        "0x10n;".into(),
        "1n << 64n;".into(),
        "1n / 0n;".into(),
        "-1n ** 2n;".into(),
        "999999999999999999999999999999999999999999;".into(),
        "1_000_000;".into(),
        "0b1010_1010;".into(),
        "1e999;".into(),
        "`a${1 + 2}b`;".into(),
        "`${`inner ${1}`}`;".into(),
        "tag`raw\\n`;".into(),
        "`${missing}`;".into(),
        "`multi\nline`;".into(),
        "`\\unicode`;".into(),
        "\"日本語 🚀\";".into(),
        "const café = 1; café;".into(),
        "const π = 3.14; π;".into(),
        "\"\\u{1F600}\";".into(),
        "\"\\uD83D\\uDE00\";".into(),
        "\"\\uD800\";".into(),
        "/(a+)+b/.test('aaaaab');".into(),
        "/\\d+-\\d+/.exec('1-2');".into(),
        "/[a-z]+/gi.exec('ABC');".into(),
        "/(a)\\1/.test('aa');".into(),
        "/(?<name>a)/.test('a');".into(),
        "let x = 1; x / 2 / 1;".into(),
        "if (true) /a/.test('a');".into(),
        "let a = 1\nlet b = 2\na + b;".into(),
        "function f(){ return\n1; } f();".into(),
        "\"use strict\"; x = 1;".into(),
        "\"use strict\"; let x = 1; x = 2; x;".into(),
        "with (obj) {}".into(),
        "class A { #x = 1; get x() { return this.#x; } } new A().x;".into(),
        "class A { static { this.v = 1; } }".into(),
        "class A { #x = 1; } new A().#x;".into(),
        "const {a = 1, ...rest} = {a: 2, b: 3}; a + rest.b;".into(),
        "const [x, , y = 3] = [1, 2]; x + y;".into(),
        "const o = null; o?.a ?? 42;".into(),
        "function* g(){ yield 1; } g().next().value;".into(),
        "async function f(){ return await 1; } f();".into(),
        "yield 1;".into(),
        "await 1;".into(),
        "export const x = 1;".into(),
        "import x from 'missing';".into(),
        "export default 1;".into(),
        "import.meta;".into(),
        "while (true) {}".into(),
        "for (;;) {}".into(),
        "function f(){ return f(); } f();".into(),
        format!("1{};", "+ 1".repeat(24)),
        "let x = 1;\0".into(),
        "\0".into(),
        "#!/usr/bin/env js\n1 + 1;".into(),
        "<!-- comment\n1 + 1;".into(),
        "new.target;".into(),
        "super.x;".into(),
        "arguments;".into(),
        "this;".into(),
        "debugger;".into(),
        "outer: for (let i = 0; i < 3; i++) { for (let j = 0; j < 3; j++) { if (j === 1) continue outer; } }".into(),
        "try { throw 1; } catch (e) { e; } finally { }".into(),
        "let x = 1; x = 2;".into(),
    ];
    cases
}

fn curated_modules() -> Vec<String> {
    vec![
        "export const x = 1;".into(),
        "export default 42;".into(),
        "import x from 'missing';".into(),
        "export { x } from 'y';".into(),
        "await 1;".into(),
        "import.meta;".into(),
        "import.meta.url;".into(),
        "export async function f() { return await 1; }".into(),
        "var x = 1; export { x };".into(),
        "import { y } from './missing.mjs';".into(),
        "await 1; export const z = 2;".into(),
        "import x from;".into(),
        "export".into(),
        "return 1;".into(),
        "await;".into(),
    ]
}

fn make_runtime() -> Runtime {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_max_fuel(MAX_FUEL);
    rt
}

fn run_source(rt: &mut Runtime, source: &str, module: Option<&str>) -> Result<(), VmError> {
    rt.set_max_fuel(MAX_FUEL);
    let realm = rt.default_realm();
    let result = match module {
        Some(specifier) => rt
            .eval_module(realm, "<fuzz>", specifier, Some(source), false)
            .map(|_| ()),
        None => rt.eval_script(realm, source, false).map(|_| ()),
    };
    let _ = rt.drain_microtasks(realm);
    result
}

fn assert_runtime_usable(rt: &mut Runtime, context: &str) {
    rt.set_max_fuel(MAX_FUEL);
    let realm = rt.default_realm();
    let probe = rt.eval_script(realm, "1 + 1", false).unwrap_or_else(|err| {
        panic!(
            "runtime unusable after {context}: {}",
            rt.format_error(&err)
        )
    });
    assert_eq!(
        probe.as_number(),
        Some(2.0),
        "runtime returned unexpected probe value after {context}: {}",
        rt.format_value(probe)
    );
}

#[test]
fn deterministic_fuzz_smoke_never_panics_and_recovers() {
    let mut rt = make_runtime();
    let mut rng = Rng::new(0x1234_5678_9ABC_DEF0);
    let mut successes = 0usize;
    let mut errors = 0usize;
    let mut evals = 0usize;
    let scripts = curated_scripts();
    let modules = curated_modules();
    let expected_evals = SOUP_CASES + STRUCTURED_CASES + scripts.len() + modules.len();

    // Sanity check that the initial runtime works before fuzzing.
    assert_runtime_usable(&mut rt, "startup");

    for case_index in 0..SOUP_CASES {
        let source = random_soup(&mut rng);
        let specifier = if case_index % 4 == 0 {
            Some(format!("fuzz_soup_{case_index}.mjs"))
        } else {
            None
        };
        let label = format!("soup case {case_index}: {source:?}");
        match run_source(&mut rt, &source, specifier.as_deref()) {
            Ok(()) => successes += 1,
            Err(_) => errors += 1,
        }
        evals += 1;
        assert_runtime_usable(&mut rt, &label);
    }

    for case_index in 0..STRUCTURED_CASES {
        let source = random_structured(&mut rng);
        let label = format!("structured case {case_index}: {source:?}");
        match run_source(&mut rt, &source, None) {
            Ok(()) => successes += 1,
            Err(_) => errors += 1,
        }
        evals += 1;
        assert_runtime_usable(&mut rt, &label);
    }

    for (case_index, source) in scripts.into_iter().enumerate() {
        let module = (case_index % 7 == 0).then(|| format!("fuzz_curated_{case_index}.mjs"));
        let label = format!("curated script {case_index}: {source:?}");
        match run_source(&mut rt, &source, module.as_deref()) {
            Ok(()) => successes += 1,
            Err(_) => errors += 1,
        }
        evals += 1;
        assert_runtime_usable(&mut rt, &label);
    }

    for (case_index, source) in modules.into_iter().enumerate() {
        let specifier = format!("fuzz_module_{case_index}.mjs");
        let label = format!("curated module {case_index}: {source:?}");
        match run_source(&mut rt, &source, Some(&specifier)) {
            Ok(()) => successes += 1,
            Err(_) => errors += 1,
        }
        evals += 1;
        assert_runtime_usable(&mut rt, &label);
    }

    assert_eq!(evals, expected_evals);
    assert!(
        successes > 0,
        "fuzz corpus should contain at least one successful evaluation"
    );
    assert!(
        errors > 0,
        "fuzz corpus should exercise syntax/runtime error paths"
    );
}

#[test]
fn bounded_fuel_interrupts_and_runtime_recovers() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    rt.set_max_fuel(1_000);

    let result = rt.eval_script(realm, "while (true) {}", false);
    assert!(
        matches!(result, Err(VmError::Interrupted)),
        "expected Interrupted, got {result:?}"
    );

    rt.set_max_fuel(MAX_FUEL);
    let probe = rt
        .eval_script(realm, "1 + 1", false)
        .expect("runtime must recover after fuel interruption");
    assert_eq!(probe.as_number(), Some(2.0));
}
