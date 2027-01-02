use js_vm::{BufferHostHooks, Runtime, SymbolId};

#[test]
fn regexp_well_known_symbols_survive_gc_without_js_references() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    rt.eval_script(
        realm,
        r#"
        (function () {
            const names = ["match", "replace", "search", "split", "matchAll"];
            const symbols = names.map((name) => Symbol[name]);
            for (const name of names) {
                delete Symbol[name];
            }
            for (const symbol of symbols) {
                delete RegExp.prototype[symbol];
                delete String.prototype[symbol];
            }
        })();
        "#,
        false,
    )
    .expect("setup script");
    rt.collect_garbage();
    for id in SymbolId::MATCH.0..=SymbolId::MATCH_ALL.0 {
        assert!(
            rt.heap.symbols.is_live(id),
            "well-known symbol {id} was collected"
        );
    }
    rt.collect_garbage();
    for id in SymbolId::MATCH.0..=SymbolId::MATCH_ALL.0 {
        assert!(
            rt.heap.symbols.is_live(id),
            "well-known symbol {id} was collected on second GC"
        );
    }
}
