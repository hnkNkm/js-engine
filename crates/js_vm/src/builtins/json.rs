use std::collections::HashSet;

use js_common::AtomId;

use crate::arena::RealmId;
use crate::builtins::define_method_atom;
use crate::embedder::VmError;
use crate::shape::PropKey;
use crate::string::{alloc_js_string_utf16, js_string_utf16};
use crate::value::JsValue;
use crate::vm::Runtime;

const MAX_JSON_DEPTH: usize = 128;

fn ensure_json_output(rt: &mut Runtime, len: usize) -> Result<(), VmError> {
    if len > crate::vm::MAX_SINGLE_ALLOC_BYTES {
        return Err(VmError::RangeError("JSON output too large".into()));
    }
    rt.ensure_heap_bytes(len.saturating_mul(2).saturating_add(24))
}

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let obj_proto = rt.realms[realm.0 as usize].object_proto;
    let json_obj = rt.heap.alloc_object(Some(obj_proto));
    define_method_atom(rt, json_obj, AtomId::PARSE, json_parse);
    define_method_atom(rt, json_obj, AtomId::STRINGIFY, json_stringify);
    rt.set_global(realm, AtomId::JSON, JsValue::from_object(json_obj));
}

fn json_parse(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let input_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let src = if input_val.is_string() {
        // Replace lone surrogates in the raw input with JSON `\uXXXX` escapes
        // so the byte-oriented parser can preserve exact UTF-16 code units.
        let units = js_string_utf16(rt, input_val).unwrap_or_default();
        let mut out = String::new();
        let mut i = 0usize;
        while i < units.len() {
            let u = units[i];
            if (0xD800..=0xDBFF).contains(&u) {
                if let Some(&low) = units.get(i + 1) {
                    if (0xDC00..=0xDFFF).contains(&low) {
                        let cp = 0x10000 + (((u - 0xD800) as u32) << 10) + (low - 0xDC00) as u32;
                        if let Some(ch) = char::from_u32(cp) {
                            out.push(ch);
                            i += 2;
                            continue;
                        }
                    }
                }
                out.push_str(&format!("\\u{u:04X}"));
                i += 1;
            } else if (0xDC00..=0xDFFF).contains(&u) {
                out.push_str(&format!("\\u{u:04X}"));
                i += 1;
            } else {
                if let Some(ch) = char::from_u32(u as u32) {
                    out.push(ch);
                }
                i += 1;
            }
        }
        out
    } else {
        rt.format_value(input_val)
    };
    let mut parser = JsonParser {
        bytes: src.as_bytes(),
        src: &src,
        pos: 0,
        work: 0,
    };
    let val = parser.parse_value(rt, realm, 0)?;
    parser.skip_ws(rt)?;
    if parser.pos < parser.bytes.len() {
        return Err(VmError::SyntaxError(format!(
            "unexpected trailing character in JSON at position {}",
            parser.pos
        )));
    }
    let reviver = args.get(1).copied().filter(|&v| rt.is_callable_value(v));
    if let Some(reviver) = reviver {
        let root_mark = rt.push_root(val);
        rt.push_root(reviver);
        let res = apply_reviver(rt, realm, reviver, JsValue::EMPTY_STR, val);
        rt.pop_roots(root_mark);
        return res;
    }
    Ok(val)
}

fn apply_reviver(
    rt: &mut Runtime,
    realm: RealmId,
    reviver: JsValue,
    key: JsValue,
    val: JsValue,
) -> Result<JsValue, VmError> {
    if let Some(arr_id) = val.as_array() {
        let len = rt.heap.arrays.get(arr_id.0).elements.len();
        for i in 0..len {
            let elem = rt.heap.arrays.get(arr_id.0).elements[i];
            let k = rt.alloc_string_value(&i.to_string());
            let new_elem = apply_reviver(rt, realm, reviver, k, elem)?;
            rt.heap.arrays.get_mut(arr_id.0).elements[i] = new_elem;
        }
    } else if let Some(obj_id) = val.as_object() {
        let keys = rt.heap.own_enumerable_atoms(obj_id);
        for a in keys {
            let prop_val = rt.heap.get_property(obj_id, a);
            let k_str = rt.atoms.get(a).to_string();
            let k = rt.alloc_string_value(&k_str);
            let new_val = apply_reviver(rt, realm, reviver, k, prop_val)?;
            if new_val.is_undefined() {
                rt.heap.delete_own_property(obj_id, a.into());
            } else {
                rt.heap.set_own_property(obj_id, a, new_val);
            }
        }
    }
    rt.call_value(realm, reviver, JsValue::UNDEFINED, &[key, val])
}

struct JsonParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    work: usize,
}

impl<'a> JsonParser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn tick(&mut self, rt: &mut Runtime) -> Result<(), VmError> {
        rt.work_step(&mut self.work)
    }

    fn skip_ws(&mut self, rt: &mut Runtime) -> Result<(), VmError> {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
                self.tick(rt)?;
            } else {
                break;
            }
        }
        Ok(())
    }

    fn parse_value(
        &mut self,
        rt: &mut Runtime,
        realm: RealmId,
        depth: usize,
    ) -> Result<JsValue, VmError> {
        if depth > MAX_JSON_DEPTH {
            return Err(VmError::SyntaxError(
                "JSON nesting depth limit exceeded".into(),
            ));
        }
        self.tick(rt)?;
        self.skip_ws(rt)?;
        let Some(b) = self.peek() else {
            return Err(VmError::SyntaxError("unexpected end of JSON input".into()));
        };
        match b {
            b'"' => {
                let units = self.parse_string(rt)?;
                ensure_json_output(rt, units.len().saturating_mul(2))?;
                Ok(alloc_js_string_utf16(rt, &units))
            }
            b'{' => self.parse_object(rt, realm, depth),
            b'[' => self.parse_array(rt, realm, depth),
            b't' => {
                self.expect_bytes(b"true")?;
                Ok(JsValue::TRUE)
            }
            b'f' => {
                self.expect_bytes(b"false")?;
                Ok(JsValue::FALSE)
            }
            b'n' => {
                self.expect_bytes(b"null")?;
                Ok(JsValue::NULL)
            }
            b'-' | b'0'..=b'9' => self.parse_number(rt),
            other => Err(VmError::SyntaxError(format!(
                "unexpected token '{}' in JSON at position {}",
                other as char, self.pos
            ))),
        }
    }

    fn expect_bytes(&mut self, expected: &[u8]) -> Result<(), VmError> {
        if self.bytes.get(self.pos..self.pos + expected.len()) == Some(expected) {
            self.pos += expected.len();
            Ok(())
        } else {
            Err(VmError::SyntaxError(format!(
                "invalid literal in JSON at position {}",
                self.pos
            )))
        }
    }

    fn parse_string(&mut self, rt: &mut Runtime) -> Result<Vec<u16>, VmError> {
        self.pos += 1; // opening quote
        let mut out: Vec<u16> = Vec::new();
        while let Some(b) = self.peek() {
            self.tick(rt)?;
            if out.len().saturating_mul(2) > crate::vm::MAX_SINGLE_ALLOC_BYTES {
                return Err(VmError::RangeError("JSON string too long".into()));
            }
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self
                    .bytes
                    .get(self.pos)
                    .ok_or_else(|| VmError::SyntaxError("unterminated escape in JSON".into()))?;
                self.pos += 1;
                match esc {
                    b'"' => out.push(b'"' as u16),
                    b'\\' => out.push(b'\\' as u16),
                    b'/' => out.push(b'/' as u16),
                    b'b' => out.push(0x08),
                    b'f' => out.push(0x0C),
                    b'n' => out.push(b'\n' as u16),
                    b'r' => out.push(b'\r' as u16),
                    b't' => out.push(b'\t' as u16),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        out.push(code);
                    }
                    _ => return Err(VmError::SyntaxError("invalid escape in JSON string".into())),
                }
            } else if b < 0x20 {
                return Err(VmError::SyntaxError("control char in JSON string".into()));
            } else {
                let ch = self.src[self.pos..].chars().next().unwrap();
                self.pos += ch.len_utf8();
                let mut buf = [0u16; 2];
                out.extend_from_slice(ch.encode_utf16(&mut buf));
            }
        }
        Err(VmError::SyntaxError("unterminated string in JSON".into()))
    }

    fn parse_hex4(&mut self) -> Result<u16, VmError> {
        if self.pos + 4 > self.bytes.len() {
            return Err(VmError::SyntaxError("incomplete \\u escape in JSON".into()));
        }
        let hex = &self.src[self.pos..self.pos + 4];
        self.pos += 4;
        u16::from_str_radix(hex, 16)
            .map_err(|_| VmError::SyntaxError("invalid \\u escape in JSON".into()))
    }

    fn parse_number(&mut self, rt: &mut Runtime) -> Result<JsValue, VmError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
            self.tick(rt)?;
        }
        if self.pos == digits_start {
            return Err(VmError::SyntaxError("invalid number in JSON".into()));
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let frac_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
                self.tick(rt)?;
            }
            if self.pos == frac_start {
                return Err(VmError::SyntaxError(
                    "invalid fraction in JSON number".into(),
                ));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
                self.tick(rt)?;
            }
            if self.pos == exp_start {
                return Err(VmError::SyntaxError(
                    "invalid exponent in JSON number".into(),
                ));
            }
        }
        let raw = &self.src[start..self.pos];
        let n = raw
            .parse::<f64>()
            .map_err(|_| VmError::SyntaxError("invalid number in JSON".into()))?;
        Ok(JsValue::from_number(n))
    }

    fn parse_array(
        &mut self,
        rt: &mut Runtime,
        realm: RealmId,
        depth: usize,
    ) -> Result<JsValue, VmError> {
        if depth >= MAX_JSON_DEPTH {
            return Err(VmError::SyntaxError(
                "JSON nesting depth limit exceeded".into(),
            ));
        }
        self.pos += 1; // '['
        let arr = rt.heap.alloc_array(Vec::new());
        let arr_val = JsValue::from_array(arr);
        let root_mark = rt.push_root(arr_val);
        if let Err(e) = self.skip_ws(rt) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
        if self.peek() == Some(b']') {
            self.pos += 1;
            rt.pop_roots(root_mark);
            return Ok(arr_val);
        }
        loop {
            if let Err(e) = rt.alloc_work_step(&mut self.work) {
                rt.pop_roots(root_mark);
                return Err(e);
            }
            let elem = match self.parse_value(rt, realm, depth + 1) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root_mark);
                    return Err(e);
                }
            };
            rt.heap.write_barrier(elem);
            rt.heap.arrays.get_mut(arr.0).elements.push(elem);
            if let Err(e) = self.skip_ws(rt) {
                rt.pop_roots(root_mark);
                return Err(e);
            }
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    rt.pop_roots(root_mark);
                    return Ok(arr_val);
                }
                _ => {
                    rt.pop_roots(root_mark);
                    return Err(VmError::SyntaxError(
                        "expected ',' or ']' in JSON array".into(),
                    ));
                }
            }
        }
    }

    fn parse_object(
        &mut self,
        rt: &mut Runtime,
        realm: RealmId,
        depth: usize,
    ) -> Result<JsValue, VmError> {
        if depth >= MAX_JSON_DEPTH {
            return Err(VmError::SyntaxError(
                "JSON nesting depth limit exceeded".into(),
            ));
        }
        self.pos += 1; // '{'
        let proto = rt.realms[realm.0 as usize].object_proto;
        let obj = rt.heap.alloc_object(Some(proto));
        let obj_val = JsValue::from_object(obj);
        let root_mark = rt.push_root(obj_val);
        if let Err(e) = self.skip_ws(rt) {
            rt.pop_roots(root_mark);
            return Err(e);
        }
        if self.peek() == Some(b'}') {
            self.pos += 1;
            rt.pop_roots(root_mark);
            return Ok(obj_val);
        }
        loop {
            if let Err(e) = rt.alloc_work_step(&mut self.work) {
                rt.pop_roots(root_mark);
                return Err(e);
            }
            if let Err(e) = self.skip_ws(rt) {
                rt.pop_roots(root_mark);
                return Err(e);
            }
            if self.peek() != Some(b'"') {
                rt.pop_roots(root_mark);
                return Err(VmError::SyntaxError(
                    "expected string key in JSON object".into(),
                ));
            }
            let key_s = match self.parse_string(rt) {
                Ok(s) => s,
                Err(e) => {
                    rt.pop_roots(root_mark);
                    return Err(e);
                }
            };
            if let Err(e) = self.skip_ws(rt) {
                rt.pop_roots(root_mark);
                return Err(e);
            }
            if self.peek() != Some(b':') {
                rt.pop_roots(root_mark);
                return Err(VmError::SyntaxError("expected ':' in JSON object".into()));
            }
            self.pos += 1;
            let val = match self.parse_value(rt, realm, depth + 1) {
                Ok(v) => v,
                Err(e) => {
                    rt.pop_roots(root_mark);
                    return Err(e);
                }
            };
            let key_atom = rt.atoms.intern_utf16(&key_s);
            rt.heap.set_own_property(obj, key_atom, val);
            if let Err(e) = self.skip_ws(rt) {
                rt.pop_roots(root_mark);
                return Err(e);
            }
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    rt.pop_roots(root_mark);
                    return Ok(obj_val);
                }
                _ => {
                    rt.pop_roots(root_mark);
                    return Err(VmError::SyntaxError(
                        "expected ',' or '}' in JSON object".into(),
                    ));
                }
            }
        }
    }
}

fn json_stringify(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let value = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let indent = match args.get(2).copied() {
        Some(v) if v.is_number() => {
            let n = (v.to_number_lossy() as i32).clamp(0, 10) as usize;
            " ".repeat(n)
        }
        Some(v) if v.is_string() => {
            let s = rt.format_value(v);
            s.chars().take(10).collect()
        }
        _ => String::new(),
    };
    let mut visited = HashSet::new();
    let mut work = 0usize;
    let Some(out) = stringify_value(rt, realm, value, &indent, 0, &mut visited, &mut work)? else {
        return Ok(JsValue::UNDEFINED);
    };
    ensure_json_output(rt, out.len())?;
    Ok(rt.alloc_string_value(&out))
}

fn stringify_value(
    rt: &mut Runtime,
    realm: RealmId,
    mut val: JsValue,
    indent: &str,
    depth: usize,
    visited: &mut HashSet<u64>,
    work: &mut usize,
) -> Result<Option<String>, VmError> {
    if depth > MAX_JSON_DEPTH {
        return Err(VmError::RangeError(
            "JSON.stringify nesting depth limit exceeded".into(),
        ));
    }
    rt.work_step(work)?;
    if let Some(obj_id) = val.as_object() {
        let to_json = rt.get_object_prop_with_getter(realm, obj_id, AtomId::TO_JSON.into())?;
        if rt.is_callable_value(to_json) {
            let mark = rt.roots.len();
            rt.push_root(val);
            let converted = rt.call_value(realm, to_json, val, &[]);
            rt.pop_roots(mark);
            val = converted?;
        }
    } else if let Some(host_id) = val.as_host_object() {
        let to_json = rt.host_get_prop(realm, host_id, AtomId::TO_JSON.into())?;
        if rt.is_callable_value(to_json) {
            let mark = rt.roots.len();
            rt.push_root(val);
            let converted = rt.call_value(realm, to_json, val, &[]);
            rt.pop_roots(mark);
            val = converted?;
        }
    }

    if val.is_undefined() || val.is_function() || val.is_symbol() {
        return Ok(None);
    }
    if let Some(host_id) = val.as_host_object() {
        if rt.host_is_callable(host_id) {
            return Ok(None);
        }
    }
    if val.is_null() {
        return Ok(Some("null".into()));
    }
    if let Some(b) = val.as_bool() {
        return Ok(Some(if b { "true".into() } else { "false".into() }));
    }
    if let Some(n) = val.as_number() {
        return Ok(Some(if n.is_finite() {
            rt.format_value(val)
        } else {
            "null".into()
        }));
    }
    if val.is_string() {
        let units = js_string_utf16(rt, val).unwrap_or_default();
        return Ok(Some(escape_json_string_utf16(rt, work, &units)?));
    }
    if let Some(arr_id) = val.as_array() {
        let bits = val.raw_bits();
        if !visited.insert(bits) {
            return Err(VmError::TypeError(
                "Converting circular structure to JSON".into(),
            ));
        }
        let els = rt.heap.arrays.get(arr_id.0).elements.clone();
        if els.is_empty() {
            visited.remove(&bits);
            return Ok(Some("[]".into()));
        }
        let mut out = String::from("[");
        let next_depth = depth + 1;
        for (i, el) in els.into_iter().enumerate() {
            rt.work_step(work)?;
            if (i & 1023) == 0 {
                ensure_json_output(rt, out.len())?;
            }
            if i > 0 {
                out.push(',');
            }
            if !indent.is_empty() {
                out.push('\n');
                for _ in 0..next_depth {
                    out.push_str(indent);
                }
            }
            match stringify_value(rt, realm, el, indent, next_depth, visited, work)? {
                Some(s) => out.push_str(&s),
                None => out.push_str("null"),
            }
        }
        if !indent.is_empty() {
            out.push('\n');
            for _ in 0..depth {
                out.push_str(indent);
            }
        }
        out.push(']');
        visited.remove(&bits);
        ensure_json_output(rt, out.len())?;
        return Ok(Some(out));
    }
    if let Some(obj_id) = val.as_object() {
        let bits = val.raw_bits();
        if !visited.insert(bits) {
            return Err(VmError::TypeError(
                "Converting circular structure to JSON".into(),
            ));
        }
        let next_depth = depth + 1;
        if crate::builtins::proxy_reflect::get_proxy(rt, obj_id).is_some() {
            let mark = rt.roots.len();
            rt.push_root(val);
            let res = (|| -> Result<Option<String>, VmError> {
                let keys = crate::builtins::proxy_reflect::proxy_own_keys(rt, realm, obj_id)?;
                let mut pairs = Vec::new();
                for k in keys {
                    rt.work_step(work)?;
                    if k.is_symbol() {
                        continue;
                    }
                    rt.push_root(k);
                    let key = rt.value_to_prop_key(k);
                    let desc = crate::builtins::proxy_reflect::proxy_get_own_property_descriptor(
                        rt, realm, obj_id, key,
                    )?;
                    let Some(desc_obj) = desc.as_object() else {
                        continue;
                    };
                    if !rt.is_truthy(rt.heap.get_property(desc_obj, AtomId::ENUMERABLE)) {
                        continue;
                    }
                    let prop_val = rt.get_object_prop_with_getter(realm, obj_id, key)?;
                    rt.push_root(prop_val);
                    if let Some(s) =
                        stringify_value(rt, realm, prop_val, indent, next_depth, visited, work)?
                    {
                        let mut entry = match js_string_utf16(rt, k) {
                            Some(units) => escape_json_string_utf16(rt, work, &units)?,
                            None => {
                                let k = rt.format_value(k);
                                escape_json_string(rt, work, &k)?
                            }
                        };
                        if indent.is_empty() {
                            entry.push(':');
                        } else {
                            entry.push_str(": ");
                        }
                        entry.push_str(&s);
                        pairs.push(entry);
                    }
                }
                if pairs.is_empty() {
                    return Ok(Some("{}".into()));
                }
                let mut out = String::from("{");
                for (i, p) in pairs.into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    if !indent.is_empty() {
                        out.push('\n');
                        for _ in 0..next_depth {
                            out.push_str(indent);
                        }
                    }
                    out.push_str(&p);
                }
                if !indent.is_empty() {
                    out.push('\n');
                    for _ in 0..depth {
                        out.push_str(indent);
                    }
                }
                out.push('}');
                ensure_json_output(rt, out.len())?;
                Ok(Some(out))
            })();
            rt.pop_roots(mark);
            visited.remove(&bits);
            return res;
        }
        let keys = rt.heap.own_enumerable_atoms(obj_id);
        let mut pairs = Vec::new();
        for a in keys {
            rt.work_step(work)?;
            if rt.atoms.get(a).starts_with('\0') {
                continue;
            }
            let prop_val = rt.get_object_prop_with_getter(realm, obj_id, a.into())?;
            if let Some(s) =
                stringify_value(rt, realm, prop_val, indent, next_depth, visited, work)?
            {
                let mut entry = match rt.atoms.utf16_units(a) {
                    Some(units) => {
                        let units = units.to_vec();
                        escape_json_string_utf16(rt, work, &units)?
                    }
                    None => {
                        let k = rt.atoms.get(a).to_string();
                        escape_json_string(rt, work, &k)?
                    }
                };
                if indent.is_empty() {
                    entry.push(':');
                } else {
                    entry.push_str(": ");
                }
                entry.push_str(&s);
                pairs.push(entry);
            }
        }
        visited.remove(&bits);
        if pairs.is_empty() {
            return Ok(Some("{}".into()));
        }
        let mut out = String::from("{");
        for (i, p) in pairs.into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            if !indent.is_empty() {
                out.push('\n');
                for _ in 0..next_depth {
                    out.push_str(indent);
                }
            }
            out.push_str(&p);
        }
        if !indent.is_empty() {
            out.push('\n');
            for _ in 0..depth {
                out.push_str(indent);
            }
        }
        out.push('}');
        ensure_json_output(rt, out.len())?;
        return Ok(Some(out));
    }
    if let Some(host_id) = val.as_host_object() {
        let bits = val.raw_bits();
        if !visited.insert(bits) {
            return Err(VmError::TypeError(
                "Converting circular structure to JSON".into(),
            ));
        }
        let next_depth = depth + 1;
        let mark = rt.roots.len();
        rt.push_root(val);
        let res = (|| -> Result<Option<String>, VmError> {
            let keys = rt.host_enumerable_own_keys(realm, host_id, false)?;
            let mut pairs = Vec::new();
            for key in keys {
                rt.work_step(work)?;
                let PropKey::Atom(atom) = key else {
                    continue;
                };
                let item_mark = rt.roots.len();
                let prop_val = match rt.host_get_prop(realm, host_id, key) {
                    Ok(value) => value,
                    Err(err) => {
                        rt.pop_roots(item_mark);
                        return Err(err);
                    }
                };
                rt.push_root(prop_val);
                let out = stringify_value(rt, realm, prop_val, indent, next_depth, visited, work);
                rt.pop_roots(item_mark);
                if let Some(s) = out? {
                    let mut entry = match rt.atoms.utf16_units(atom) {
                        Some(units) => {
                            let units = units.to_vec();
                            escape_json_string_utf16(rt, work, &units)?
                        }
                        None => {
                            let k = rt.atoms.get(atom).to_string();
                            escape_json_string(rt, work, &k)?
                        }
                    };
                    if indent.is_empty() {
                        entry.push(':');
                    } else {
                        entry.push_str(": ");
                    }
                    entry.push_str(&s);
                    pairs.push(entry);
                }
            }
            if pairs.is_empty() {
                return Ok(Some("{}".into()));
            }
            let mut out = String::from("{");
            for (i, p) in pairs.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if !indent.is_empty() {
                    out.push('\n');
                    for _ in 0..next_depth {
                        out.push_str(indent);
                    }
                }
                out.push_str(&p);
            }
            if !indent.is_empty() {
                out.push('\n');
                for _ in 0..depth {
                    out.push_str(indent);
                }
            }
            out.push('}');
            ensure_json_output(rt, out.len())?;
            Ok(Some(out))
        })();
        rt.pop_roots(mark);
        visited.remove(&bits);
        return res;
    }
    Ok(None)
}

fn escape_json_string(rt: &mut Runtime, work: &mut usize, s: &str) -> Result<String, VmError> {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        rt.work_step(work)?;
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0C' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    ensure_json_output(rt, out.len())?;
    Ok(out)
}

fn escape_json_string_utf16(
    rt: &mut Runtime,
    work: &mut usize,
    units: &[u16],
) -> Result<String, VmError> {
    let mut out = String::with_capacity(units.len() + 2);
    out.push('"');
    let mut i = 0usize;
    while i < units.len() {
        rt.work_step(work)?;
        let unit = units[i];
        match unit {
            0x22 => out.push_str("\\\""),
            0x5C => out.push_str("\\\\"),
            0x08 => out.push_str("\\b"),
            0x0C => out.push_str("\\f"),
            0x0A => out.push_str("\\n"),
            0x0D => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x00..=0x1F => out.push_str(&format!("\\u{:04x}", unit)),
            0xD800..=0xDBFF => {
                if let Some(&low) = units.get(i + 1) {
                    if (0xDC00..=0xDFFF).contains(&low) {
                        let code =
                            0x1_0000 + (((unit - 0xD800) as u32) << 10) + (low - 0xDC00) as u32;
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                            i += 2;
                            continue;
                        }
                    }
                }
                out.push_str(&format!("\\u{:04x}", unit));
            }
            0xDC00..=0xDFFF => out.push_str(&format!("\\u{:04x}", unit)),
            other => out.push(char::from_u32(other as u32).unwrap()),
        }
        i += 1;
    }
    out.push('"');
    ensure_json_output(rt, out.len())?;
    Ok(out)
}
