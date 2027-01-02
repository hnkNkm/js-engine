use js_common::AtomId;

use crate::arena::{RealmId, SymbolId};
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::shape::{PropKey, PropertyFlags};
use crate::value::JsValue;
use crate::vm::Runtime;

pub(crate) fn ensure_well_known_symbols(rt: &mut Runtime) {
    for (expected, description) in [
        (SymbolId::ITERATOR, "Symbol.iterator"),
        (SymbolId::TO_STRING_TAG, "Symbol.toStringTag"),
        (SymbolId::TO_PRIMITIVE, "Symbol.toPrimitive"),
        (SymbolId::HAS_INSTANCE, "Symbol.hasInstance"),
        (SymbolId::IS_CONCAT_SPREADABLE, "Symbol.isConcatSpreadable"),
        (SymbolId::ASYNC_ITERATOR, "Symbol.asyncIterator"),
        (SymbolId::SPECIES, "Symbol.species"),
        (SymbolId::MATCH, "Symbol.match"),
        (SymbolId::REPLACE, "Symbol.replace"),
        (SymbolId::SEARCH, "Symbol.search"),
        (SymbolId::SPLIT, "Symbol.split"),
        (SymbolId::MATCH_ALL, "Symbol.matchAll"),
        (SymbolId::UNSCOPABLES, "Symbol.unscopables"),
    ] {
        let description = rt.atoms.intern(description);
        if rt.heap.symbol_entry(expected).is_none() {
            let id = rt.heap.alloc_symbol(Some(description), None);
            debug_assert_eq!(id, expected);
        } else {
            rt.heap.set_symbol_description(expected, Some(description));
        }
    }
}

pub fn install(rt: &mut Runtime, realm: RealmId) {
    ensure_well_known_symbols(rt);
    let (obj_proto, sym_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (r.object_proto, r.symbol_proto)
    };

    define_method(rt, sym_proto, "toString", proto_to_string);
    define_method(rt, sym_proto, "valueOf", proto_value_of);
    let description_atom = rt.atoms.intern("description");
    let description_getter_name = rt.atoms.intern("get description");
    let description_getter = rt
        .heap
        .register_native_fn(description_getter_name, proto_description);
    rt.heap.define_accessor_with_flags(
        sym_proto,
        description_atom.into(),
        Some(JsValue::from_native_fn(description_getter)),
        None,
        PropertyFlags(PropertyFlags::CONFIGURABLE),
    );

    let sym_name = rt.atoms.intern("Symbol");
    let ctor_id = rt.heap.register_native_fn(sym_name, ctor_symbol);
    let ctor_val = JsValue::from_native_fn(ctor_id);
    let backing = rt.heap.ensure_native_backing_object(ctor_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(sym_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        sym_proto,
        AtomId::CONSTRUCTOR.into(),
        ctor_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    let symbol_tag = rt.alloc_string_value("Symbol");
    rt.heap.set_own_property_with_flags(
        sym_proto,
        PropKey::Symbol(SymbolId::TO_STRING_TAG),
        symbol_tag,
        PropertyFlags(PropertyFlags::CONFIGURABLE),
    );
    let to_prim_name = rt.atoms.intern("[Symbol.toPrimitive]");
    let to_prim_fn = rt.heap.register_native_fn(to_prim_name, proto_to_primitive);
    rt.heap.set_native_fn_length(to_prim_fn, 1);
    rt.heap.set_own_property_with_flags(
        sym_proto,
        PropKey::Symbol(SymbolId::TO_PRIMITIVE),
        JsValue::from_native_fn(to_prim_fn),
        PropertyFlags(PropertyFlags::CONFIGURABLE),
    );
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::ITERATOR.into(),
        JsValue::from_symbol(SymbolId::ITERATOR),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::TO_STRING_TAG.into(),
        JsValue::from_symbol(SymbolId::TO_STRING_TAG),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::TO_PRIMITIVE.into(),
        JsValue::from_symbol(SymbolId::TO_PRIMITIVE),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::HAS_INSTANCE.into(),
        JsValue::from_symbol(SymbolId::HAS_INSTANCE),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::IS_CONCAT_SPREADABLE.into(),
        JsValue::from_symbol(SymbolId::IS_CONCAT_SPREADABLE),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::ASYNC_ITERATOR.into(),
        JsValue::from_symbol(SymbolId::ASYNC_ITERATOR),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::SPECIES.into(),
        JsValue::from_symbol(SymbolId::SPECIES),
        PropertyFlags::NON_ENUM_CONST,
    );
    for (atom, sym) in [
        (AtomId::MATCH, SymbolId::MATCH),
        (AtomId::REPLACE, SymbolId::REPLACE),
        (AtomId::SEARCH, SymbolId::SEARCH),
        (AtomId::SPLIT, SymbolId::SPLIT),
        (AtomId::MATCH_ALL, SymbolId::MATCH_ALL),
        (AtomId::UNSCOPABLES, SymbolId::UNSCOPABLES),
    ] {
        rt.heap.set_own_property_with_flags(
            backing,
            atom.into(),
            JsValue::from_symbol(sym),
            PropertyFlags::NON_ENUM_CONST,
        );
    }
    define_method(rt, backing, "for", static_for);
    define_method(rt, backing, "keyFor", static_key_for);

    rt.set_global(realm, sym_name, ctor_val);
}

fn ctor_symbol(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    rt.gc_safepoint()?;
    let desc = match args.first().copied() {
        None => None,
        Some(v) if v.is_undefined() => None,
        Some(v) => {
            let s = rt.format_value(v);
            Some(rt.atoms.intern(&s))
        }
    };
    let id = rt.heap.alloc_symbol(desc, None);
    Ok(JsValue::from_symbol(id))
}

fn static_for(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let key_s = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_else(|| "undefined".into());
    let key = rt.atoms.intern(&key_s);
    for idx in rt.heap.symbols.iter_live_ids() {
        if rt.heap.symbols.get(idx).registry_key == Some(key) {
            return Ok(JsValue::from_symbol(SymbolId(idx)));
        }
    }
    let id = rt.heap.alloc_symbol(Some(key), Some(key));
    Ok(JsValue::from_symbol(id))
}

fn static_key_for(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let Some(sym) = args.first().copied().and_then(|v| v.as_symbol()) else {
        return Err(VmError::TypeError("Symbol.keyFor requires a symbol".into()));
    };
    let key = rt.heap.symbol_entry(sym).and_then(|e| e.registry_key);
    match key {
        Some(atom) => {
            let s = rt.atoms.get(atom).to_string();
            Ok(rt.alloc_string_value(&s))
        }
        None => Ok(JsValue::UNDEFINED),
    }
}

fn symbol_receiver(rt: &Runtime, this: JsValue, method: &str) -> Result<SymbolId, VmError> {
    if let Some(sym) = this.as_symbol() {
        return Ok(sym);
    }
    if let Some(obj_id) = this.as_object() {
        if let Some(prim) = rt.primitive_wrapper_value(obj_id) {
            if let Some(sym) = prim.as_symbol() {
                return Ok(sym);
            }
        }
    }
    Err(VmError::TypeError(format!(
        "Symbol.prototype.{method} requires that 'this' be a Symbol"
    )))
}

fn proto_to_string(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let sym = symbol_receiver(rt, this, "toString")?;
    let s = rt.format_value(JsValue::from_symbol(sym));
    Ok(rt.alloc_string_value(&s))
}

fn proto_value_of(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let sym = symbol_receiver(rt, this, "valueOf")?;
    Ok(JsValue::from_symbol(sym))
}

fn proto_to_primitive(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let sym = symbol_receiver(rt, this, "[Symbol.toPrimitive]")?;
    Ok(JsValue::from_symbol(sym))
}

fn proto_description(
    rt: &mut Runtime,
    _realm: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let sym = symbol_receiver(rt, this, "description")?;
    let desc = rt.heap.symbol_entry(sym).and_then(|e| e.description);
    match desc {
        Some(atom) => {
            let s = rt.atoms.get(atom).to_string();
            Ok(rt.alloc_string_value(&s))
        }
        None => Ok(JsValue::UNDEFINED),
    }
}
