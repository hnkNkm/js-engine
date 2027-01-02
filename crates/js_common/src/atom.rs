use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AtomId(pub u32);

impl AtomId {
    pub const EMPTY: Self = Self(0);
    pub const UNDEFINED: Self = Self(1);
    pub const OBJECT: Self = Self(2);
    pub const BOOLEAN: Self = Self(3);
    pub const NUMBER: Self = Self(4);
    pub const STRING: Self = Self(5);
    pub const FUNCTION: Self = Self(6);
    pub const SYMBOL: Self = Self(7);
    pub const LENGTH: Self = Self(8);
    pub const PROTOTYPE: Self = Self(9);
    pub const CONSTRUCTOR: Self = Self(10);
    pub const CONSOLE: Self = Self(11);
    pub const LOG: Self = Self(12);
    pub const MATH: Self = Self(13);
    pub const ABS: Self = Self(14);
    pub const FLOOR: Self = Self(15);
    pub const MAX: Self = Self(16);
    pub const MIN: Self = Self(17);
    pub const ARRAY: Self = Self(18);
    pub const IS_ARRAY: Self = Self(19);
    pub const PUSH: Self = Self(20);
    pub const POP: Self = Self(21);
    pub const THIS: Self = Self(22);
    pub const ARGUMENTS: Self = Self(23);
    pub const GLOBAL_THIS: Self = Self(24);
    pub const TO_STRING: Self = Self(25);
    pub const VALUE_OF: Self = Self(26);
    pub const NAME: Self = Self(27);
    pub const MESSAGE: Self = Self(28);
    pub const TRUE: Self = Self(29);
    pub const FALSE: Self = Self(30);
    pub const NULL: Self = Self(31);
    pub const NAN: Self = Self(32);
    pub const INFINITY: Self = Self(33);
    // Stage 1-3 well-known atoms
    pub const ERROR: Self = Self(34);
    pub const TYPE_ERROR: Self = Self(35);
    pub const REFERENCE_ERROR: Self = Self(36);
    pub const SYNTAX_ERROR: Self = Self(37);
    pub const RANGE_ERROR: Self = Self(38);
    pub const STACK: Self = Self(39);
    pub const CAUSE: Self = Self(40);
    pub const PROMISE: Self = Self(41);
    pub const THEN: Self = Self(42);
    pub const CATCH: Self = Self(43);
    pub const FINALLY: Self = Self(44);
    pub const RESOLVE: Self = Self(45);
    pub const REJECT: Self = Self(46);
    pub const ALL: Self = Self(47);
    pub const RACE: Self = Self(48);
    pub const JSON: Self = Self(49);
    pub const PARSE: Self = Self(50);
    pub const STRINGIFY: Self = Self(51);
    pub const MAP: Self = Self(52);
    pub const SET: Self = Self(53);
    pub const SIZE: Self = Self(54);
    pub const REGEXP: Self = Self(55);
    pub const SOURCE: Self = Self(56);
    pub const FLAGS: Self = Self(57);
    pub const LAST_INDEX: Self = Self(58);
    pub const TEST: Self = Self(59);
    pub const EXEC: Self = Self(60);
    pub const ITERATOR: Self = Self(61);
    pub const TO_STRING_TAG: Self = Self(62);
    pub const NEXT: Self = Self(63);
    pub const DONE: Self = Self(64);
    pub const VALUE: Self = Self(65);
    pub const DEFAULT: Self = Self(66);
    pub const ARRAY_BUFFER: Self = Self(67);
    pub const BYTE_LENGTH: Self = Self(68);
    pub const BYTE_OFFSET: Self = Self(69);
    pub const BUFFER: Self = Self(70);
    pub const TO_JSON: Self = Self(71);
    pub const GET: Self = Self(72);
    pub const WRITABLE: Self = Self(73);
    pub const ENUMERABLE: Self = Self(74);
    pub const CONFIGURABLE: Self = Self(75);
    // Stage 4+ well-known atoms
    pub const URI_ERROR: Self = Self(76);
    pub const EVAL_ERROR: Self = Self(77);
    pub const FUNCTION_CTOR: Self = Self(78);
    pub const DATE: Self = Self(79);
    pub const BIGINT: Self = Self(80);
    pub const TO_PRIMITIVE: Self = Self(81);
    pub const HAS_INSTANCE: Self = Self(82);
    pub const IS_CONCAT_SPREADABLE: Self = Self(83);
    pub const ASYNC_ITERATOR: Self = Self(84);
    pub const CELL_VALUE: Self = Self(85);
    pub const RETURN: Self = Self(86);
    pub const THROW: Self = Self(87);
    pub const SPECIES: Self = Self(88);
    // RegExp well-known symbol names
    pub const MATCH: Self = Self(89);
    pub const REPLACE: Self = Self(90);
    pub const SEARCH: Self = Self(91);
    pub const SPLIT: Self = Self(92);
    pub const MATCH_ALL: Self = Self(93);
    pub const UNSCOPABLES: Self = Self(94);
    pub const EVAL: Self = Self(95);
}

pub struct WellKnownAtoms;

impl WellKnownAtoms {
    const LIST: &'static [(AtomId, &'static str)] = &[
        (AtomId::EMPTY, ""),
        (AtomId::UNDEFINED, "undefined"),
        (AtomId::OBJECT, "object"),
        (AtomId::BOOLEAN, "boolean"),
        (AtomId::NUMBER, "number"),
        (AtomId::STRING, "string"),
        (AtomId::FUNCTION, "function"),
        (AtomId::SYMBOL, "symbol"),
        (AtomId::LENGTH, "length"),
        (AtomId::PROTOTYPE, "prototype"),
        (AtomId::CONSTRUCTOR, "constructor"),
        (AtomId::CONSOLE, "console"),
        (AtomId::LOG, "log"),
        (AtomId::MATH, "Math"),
        (AtomId::ABS, "abs"),
        (AtomId::FLOOR, "floor"),
        (AtomId::MAX, "max"),
        (AtomId::MIN, "min"),
        (AtomId::ARRAY, "Array"),
        (AtomId::IS_ARRAY, "isArray"),
        (AtomId::PUSH, "push"),
        (AtomId::POP, "pop"),
        (AtomId::THIS, "this"),
        (AtomId::ARGUMENTS, "arguments"),
        (AtomId::GLOBAL_THIS, "globalThis"),
        (AtomId::TO_STRING, "toString"),
        (AtomId::VALUE_OF, "valueOf"),
        (AtomId::NAME, "name"),
        (AtomId::MESSAGE, "message"),
        (AtomId::TRUE, "true"),
        (AtomId::FALSE, "false"),
        (AtomId::NULL, "null"),
        (AtomId::NAN, "NaN"),
        (AtomId::INFINITY, "Infinity"),
        (AtomId::ERROR, "Error"),
        (AtomId::TYPE_ERROR, "TypeError"),
        (AtomId::REFERENCE_ERROR, "ReferenceError"),
        (AtomId::SYNTAX_ERROR, "SyntaxError"),
        (AtomId::RANGE_ERROR, "RangeError"),
        (AtomId::STACK, "stack"),
        (AtomId::CAUSE, "cause"),
        (AtomId::PROMISE, "Promise"),
        (AtomId::THEN, "then"),
        (AtomId::CATCH, "catch"),
        (AtomId::FINALLY, "finally"),
        (AtomId::RESOLVE, "resolve"),
        (AtomId::REJECT, "reject"),
        (AtomId::ALL, "all"),
        (AtomId::RACE, "race"),
        (AtomId::JSON, "JSON"),
        (AtomId::PARSE, "parse"),
        (AtomId::STRINGIFY, "stringify"),
        (AtomId::MAP, "Map"),
        (AtomId::SET, "Set"),
        (AtomId::SIZE, "size"),
        (AtomId::REGEXP, "RegExp"),
        (AtomId::SOURCE, "source"),
        (AtomId::FLAGS, "flags"),
        (AtomId::LAST_INDEX, "lastIndex"),
        (AtomId::TEST, "test"),
        (AtomId::EXEC, "exec"),
        (AtomId::ITERATOR, "iterator"),
        (AtomId::TO_STRING_TAG, "toStringTag"),
        (AtomId::NEXT, "next"),
        (AtomId::DONE, "done"),
        (AtomId::VALUE, "value"),
        (AtomId::DEFAULT, "default"),
        (AtomId::ARRAY_BUFFER, "ArrayBuffer"),
        (AtomId::BYTE_LENGTH, "byteLength"),
        (AtomId::BYTE_OFFSET, "byteOffset"),
        (AtomId::BUFFER, "buffer"),
        (AtomId::TO_JSON, "toJSON"),
        (AtomId::GET, "get"),
        (AtomId::WRITABLE, "writable"),
        (AtomId::ENUMERABLE, "enumerable"),
        (AtomId::CONFIGURABLE, "configurable"),
        (AtomId::URI_ERROR, "URIError"),
        (AtomId::EVAL_ERROR, "EvalError"),
        (AtomId::FUNCTION_CTOR, "Function"),
        (AtomId::DATE, "Date"),
        (AtomId::BIGINT, "bigint"),
        (AtomId::TO_PRIMITIVE, "toPrimitive"),
        (AtomId::HAS_INSTANCE, "hasInstance"),
        (AtomId::IS_CONCAT_SPREADABLE, "isConcatSpreadable"),
        (AtomId::ASYNC_ITERATOR, "asyncIterator"),
        (AtomId::CELL_VALUE, "\0cell"),
        (AtomId::RETURN, "return"),
        (AtomId::THROW, "throw"),
        (AtomId::SPECIES, "species"),
        (AtomId::MATCH, "match"),
        (AtomId::REPLACE, "replace"),
        (AtomId::SEARCH, "search"),
        (AtomId::SPLIT, "split"),
        (AtomId::MATCH_ALL, "matchAll"),
        (AtomId::UNSCOPABLES, "unscopables"),
        (AtomId::EVAL, "eval"),
    ];
}

#[derive(Debug)]
pub struct AtomTable {
    strings: Vec<Box<str>>,
    map: HashMap<Box<str>, AtomId>,
    utf16_strings: HashMap<AtomId, Box<[u16]>>,
    utf16_map: HashMap<Box<[u16]>, AtomId>,
}

impl Default for AtomTable {
    fn default() -> Self {
        Self::new()
    }
}

impl AtomTable {
    pub fn new() -> Self {
        let mut table = Self {
            strings: Vec::with_capacity(128),
            map: HashMap::with_capacity(128),
            utf16_strings: HashMap::new(),
            utf16_map: HashMap::new(),
        };
        for &(expected, s) in WellKnownAtoms::LIST {
            let id = table.intern(s);
            debug_assert_eq!(id, expected, "well-known atom id mismatch for {s:?}");
        }
        table
    }

    pub fn intern(&mut self, s: &str) -> AtomId {
        if let Some(&id) = self.map.get(s) {
            return id;
        }
        let id =
            AtomId(u32::try_from(self.strings.len()).expect("AtomTable exceeded u32::MAX entries"));
        let boxed: Box<str> = Box::from(s);
        self.strings.push(boxed.clone());
        self.map.insert(boxed, id);
        id
    }

    #[inline]
    pub fn get(&self, id: AtomId) -> &str {
        &self.strings[id.0 as usize]
    }

    /// Interns a UTF-16 code unit sequence. Valid Unicode scalar sequences are
    /// interned as ordinary UTF-8 atoms; sequences containing lone surrogates
    /// keep their exact code units in a side table (the `&str` view is lossy).
    pub fn intern_utf16(&mut self, units: &[u16]) -> AtomId {
        if let Ok(s) = String::from_utf16(units) {
            return self.intern(&s);
        }
        if let Some(&id) = self.utf16_map.get(units) {
            return id;
        }
        let id =
            AtomId(u32::try_from(self.strings.len()).expect("AtomTable exceeded u32::MAX entries"));
        let lossy: Box<str> = String::from_utf16_lossy(units).into_boxed_str();
        self.strings.push(lossy);
        let boxed: Box<[u16]> = units.into();
        self.utf16_strings.insert(id, boxed.clone());
        self.utf16_map.insert(boxed, id);
        id
    }

    /// Returns the exact UTF-16 code units for an atom interned through
    /// [`AtomTable::intern_utf16`] with lone surrogates.
    #[inline]
    pub fn utf16_units(&self, id: AtomId) -> Option<&[u16]> {
        self.utf16_strings.get(&id).map(|units| &units[..])
    }

    #[inline]
    pub fn lookup(&self, s: &str) -> Option<AtomId> {
        self.map.get(s).copied()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.strings.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_table_contains_all_well_known_atoms() {
        let table = AtomTable::new();
        for &(id, s) in WellKnownAtoms::LIST {
            assert_eq!(table.get(id), s);
            assert_eq!(table.lookup(s), Some(id));
        }
        assert_eq!(table.lookup("length"), Some(AtomId::LENGTH));
        assert_eq!(table.lookup("nope"), None);
        assert_eq!(table.len(), WellKnownAtoms::LIST.len());
    }

    #[test]
    fn intern_assigns_sequential_ids_and_deduplicates() {
        let mut table = AtomTable::new();
        let base = table.len();

        let first = table.intern("hello");
        assert_eq!(first, AtomId(base as u32));
        assert_eq!(table.len(), base + 1);

        let second = table.intern("world");
        assert_eq!(second, AtomId((base + 1) as u32));
        assert_eq!(table.len(), base + 2);

        assert_eq!(table.intern("hello"), first);
        assert_eq!(table.intern("world"), second);
        assert_eq!(table.len(), base + 2);

        assert_eq!(table.get(first), "hello");
        assert_eq!(table.get(second), "world");
        assert_eq!(table.lookup("hello"), Some(first));
    }

    #[test]
    fn interns_utf16_lone_surrogates_preserving_code_units() {
        let mut table = AtomTable::new();
        let units = [0xD801u16, 0x0061];
        let id = table.intern_utf16(&units);
        assert_eq!(table.utf16_units(id), Some(&units[..]));
        assert_eq!(table.intern_utf16(&units), id);
        assert!(table.utf16_units(AtomId::EMPTY).is_none());

        // Valid UTF-16 sequences are canonicalized into ordinary UTF-8 atoms.
        let astral = table.intern_utf16(&[0xD83D, 0xDE00]);
        assert_eq!(table.get(astral), "😀");
        assert!(table.utf16_units(astral).is_none());
        assert_eq!(table.lookup("😀"), Some(astral));
    }

    #[test]
    fn empty_string_maps_to_empty_atom() {
        let mut table = AtomTable::new();
        assert_eq!(table.intern(""), AtomId::EMPTY);
        assert_eq!(table.get(AtomId::EMPTY), "");
        assert_eq!(table.lookup(""), Some(AtomId::EMPTY));
    }
}
