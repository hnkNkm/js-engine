use js_vm::{BufferHostHooks, Runtime};

fn make_rt() -> Runtime {
    Runtime::new(Box::new(BufferHostHooks::default()))
}

#[test]
fn templates_optional_chaining_destructuring_spread_rest_defaults() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let res = rt
        .eval_script(
            realm,
            r#"
            const user = { name: "Ada", scores: [10, 20, 30] };
            const greeting = `hi ${user.name}, sum=${1 + 2}, nested=${`[${user?.missing?.x ?? "none"}]`}`;

            const { name: n, role = "eng", ...extra } = { name: "Ken", team: "core" };
            const [first, , third = 99, ...tail] = [1, 2, 3, 4, 5];

            function combine(a = 10, ...rest) {
                return a + rest.reduce((x, y) => x + y, 0);
            }
            const mergedArr = [0, ...[1, 2], 3];
            const mergedObj = { a: 1, ...{ b: 2, a: 9 } };

            let iterSum = 0;
            for (const x of [4, 5, 6]) {
                iterSum += x;
            }
            let strChars = [];
            for (const ch of "a🚀b") {
                strChars.push(ch);
            }

            [
                greeting,
                n,
                role,
                extra.team,
                first,
                third,
                tail.join(","),
                combine(undefined, ...mergedArr),
                mergedObj.a + mergedObj.b,
                user?.scores?.[1],
                user?.nope?.(),
                iterSum,
                strChars.length,
            ].join("|");
            "#,
            false,
        )
        .unwrap();
    assert_eq!(
        rt.format_value(res),
        "hi Ada, sum=3, nested=[none]|Ken|eng|core|1|3|4,5|16|11|20||15|3"
    );
}

#[test]
fn classes_inheritance_super_static_getters() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let res = rt
        .eval_script(
            realm,
            r#"
            class Animal {
                constructor(name) {
                    this.name = name;
                }
                speak() {
                    return `${this.name} speaks`;
                }
                static kind() {
                    return "living";
                }
            }
            class Dog extends Animal {
                constructor(name, breed) {
                    super(name);
                    this.breed = breed;
                }
                speak() {
                    return `${super.speak()} and barks`;
                }
                get label() {
                    return `${this.name}(${this.breed})`;
                }
            }
            const d = new Dog("Pochi", "Shiba");
            [d instanceof Dog, d instanceof Animal, d.speak(), d.label, Dog.kind()].join("|");
            "#,
            false,
        )
        .unwrap();
    assert_eq!(
        rt.format_value(res),
        "true|true|Pochi speaks and barks|Pochi(Shiba)|living"
    );
}

#[test]
fn symbols_and_json_parse_stringify() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let res = rt
        .eval_script(
            realm,
            r#"
            const s1 = Symbol("id");
            const s2 = Symbol("id");
            const g1 = Symbol.for("shared");
            const g2 = Symbol.for("shared");
            const obj = {};
            obj[s1] = 42;

            const parsed = JSON.parse('{"a":1,"b":[true,null,"hi\\u0021"],"c":{"emoji":"\\uD83D\\uDE80"}}');
            const roundtrip = JSON.stringify(parsed);

            let cyclicErr = false;
            try {
                const c = {};
                c.self = c;
                JSON.stringify(c);
            } catch (e) {
                cyclicErr = e instanceof TypeError;
            }

            [s1 === s2, g1 === g2, Symbol.keyFor(g1), obj[s1], parsed.c.emoji, roundtrip, cyclicErr].join("|");
            "#,
            false,
        )
        .unwrap();
    assert_eq!(
        rt.format_value(res),
        r#"false|true|shared|42|🚀|{"a":1,"b":[true,null,"hi!"],"c":{"emoji":"🚀"}}|true"#
    );
}

#[test]
fn promises_and_async_await_with_microtask_event_loop() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    rt.set_stress_gc(true);
    rt.eval_script(
        realm,
        r#"
        const out = [];
        async function fetchValue(n) {
            const x = await Promise.resolve(n * 2);
            return x + 1;
        }
        async function main() {
            const vals = await Promise.all([fetchValue(5), fetchValue(10)]);
            out.push(`all:${vals.join(",")}`);
            try {
                await Promise.reject("boom");
            } catch (e) {
                out.push(`caught:${e}`);
            }
            const fin = await Promise.resolve("ok").finally(() => out.push("finally"));
            out.push(`fin:${fin}`);
        }
        main();
        out.push("sync");
        "#,
        false,
    )
    .unwrap();
    let drained = rt.drain_microtasks(realm).unwrap();
    assert!(drained > 0);
    let out = rt.eval_script(realm, "out.join('|')", false).unwrap();
    assert_eq!(
        rt.format_value(out),
        "sync|all:11,21|caught:boom|finally|fin:ok"
    );
}
