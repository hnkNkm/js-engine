use js_common::AtomId;

use crate::arena::{ObjectId, ShapeId, SymbolId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropKey {
    Atom(AtomId),
    Symbol(SymbolId),
}

impl From<AtomId> for PropKey {
    #[inline]
    fn from(a: AtomId) -> Self {
        Self::Atom(a)
    }
}

impl From<SymbolId> for PropKey {
    #[inline]
    fn from(s: SymbolId) -> Self {
        Self::Symbol(s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropertyFlags(pub u8);

impl PropertyFlags {
    pub const WRITABLE: u8 = 1 << 0;
    pub const ENUMERABLE: u8 = 1 << 1;
    pub const CONFIGURABLE: u8 = 1 << 2;
    pub const ACCESSOR: u8 = 1 << 3;

    pub const DEFAULT_DATA: Self = Self(Self::WRITABLE | Self::ENUMERABLE | Self::CONFIGURABLE);
    pub const BUILTIN_METHOD: Self = Self(Self::WRITABLE | Self::CONFIGURABLE);
    /// Top-level `var`/function declaration on the global object: writable and
    /// enumerable, but not configurable.
    pub const GLOBAL_VAR: Self = Self(Self::WRITABLE | Self::ENUMERABLE);
    pub const NON_ENUM_CONST: Self = Self(0);
    pub const DEFAULT_ACCESSOR: Self = Self(Self::ENUMERABLE | Self::CONFIGURABLE | Self::ACCESSOR);

    #[inline]
    pub const fn is_writable(self) -> bool {
        (self.0 & Self::WRITABLE) != 0
    }

    #[inline]
    pub const fn is_enumerable(self) -> bool {
        (self.0 & Self::ENUMERABLE) != 0
    }

    #[inline]
    pub const fn is_configurable(self) -> bool {
        (self.0 & Self::CONFIGURABLE) != 0
    }

    #[inline]
    pub const fn is_accessor(self) -> bool {
        (self.0 & Self::ACCESSOR) != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PicEntry {
    pub expected_shape: ShapeId,
    pub slot_offset: u32,
}

impl PicEntry {
    pub const EMPTY: Self = Self {
        expected_shape: ShapeId::INVALID,
        slot_offset: 0,
    };
}

/// 4-way Polymorphic Inline Cache (PIC) slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedbackSlot {
    pub entries: [PicEntry; 4],
    pub len: u8,
}

impl FeedbackSlot {
    pub const EMPTY: Self = Self {
        entries: [PicEntry::EMPTY; 4],
        len: 0,
    };

    #[inline]
    pub fn lookup(&self, shape: ShapeId) -> Option<u32> {
        let count = self.len as usize;
        for entry in &self.entries[..count] {
            if entry.expected_shape == shape {
                return Some(entry.slot_offset);
            }
        }
        None
    }

    #[inline]
    pub fn insert(&mut self, shape: ShapeId, slot_offset: u32) {
        let count = self.len as usize;
        for entry in &mut self.entries[..count] {
            if entry.expected_shape == shape {
                entry.slot_offset = slot_offset;
                return;
            }
        }
        if count < 4 {
            self.entries[count] = PicEntry {
                expected_shape: shape,
                slot_offset,
            };
            self.len += 1;
        } else {
            // Simple FIFO overwrite when megamorphic
            self.entries[0] = self.entries[1];
            self.entries[1] = self.entries[2];
            self.entries[2] = self.entries[3];
            self.entries[3] = PicEntry {
                expected_shape: shape,
                slot_offset,
            };
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeEntry {
    pub key: PropKey,
    pub offset: u32,
    pub flags: PropertyFlags,
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub prototype: Option<ObjectId>,
    pub extensible: bool,
    pub entries: Vec<ShapeEntry>,
    pub transitions: Vec<(PropKey, PropertyFlags, ShapeId)>,
}

impl Shape {
    #[inline]
    pub fn lookup_entry(&self, key: PropKey) -> Option<ShapeEntry> {
        self.entries
            .iter()
            .find(|&&entry| entry.key == key)
            .copied()
    }

    #[inline]
    pub fn lookup(&self, key: PropKey) -> Option<u32> {
        self.lookup_entry(key).map(|e| e.offset)
    }

    #[inline]
    pub fn property_count(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Debug, Default)]
pub struct ShapeTree {
    shapes: Vec<Shape>,
    roots: Vec<(Option<ObjectId>, ShapeId)>,
}

impl ShapeTree {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn root_shape(&mut self, prototype: Option<ObjectId>) -> ShapeId {
        for &(proto, sid) in &self.roots {
            if proto == prototype {
                return sid;
            }
        }
        let id = ShapeId(u32::try_from(self.shapes.len()).expect("ShapeTree overflow"));
        self.shapes.push(Shape {
            prototype,
            extensible: true,
            entries: Vec::new(),
            transitions: Vec::new(),
        });
        self.roots.push((prototype, id));
        id
    }

    #[inline]
    pub fn get(&self, id: ShapeId) -> &Shape {
        &self.shapes[id.0 as usize]
    }

    pub fn shape_count(&self) -> usize {
        self.shapes.len()
    }

    #[inline]
    pub fn lookup(&self, id: ShapeId, key: PropKey) -> Option<u32> {
        self.shapes[id.0 as usize].lookup(key)
    }

    #[inline]
    pub fn lookup_entry(&self, id: ShapeId, key: PropKey) -> Option<ShapeEntry> {
        self.shapes[id.0 as usize].lookup_entry(key)
    }

    pub fn transition(&mut self, from: ShapeId, key: PropKey) -> (ShapeId, u32) {
        self.transition_with_flags(from, key, PropertyFlags::DEFAULT_DATA)
    }

    pub fn transition_with_flags(
        &mut self,
        from: ShapeId,
        key: PropKey,
        flags: PropertyFlags,
    ) -> (ShapeId, u32) {
        if let Some(existing) = self.shapes[from.0 as usize].lookup_entry(key) {
            if existing.flags == flags {
                return (from, existing.offset);
            }
            let mut entries = self.shapes[from.0 as usize].entries.clone();
            for e in &mut entries {
                if e.key == key {
                    e.flags = flags;
                }
            }
            let prototype = self.shapes[from.0 as usize].prototype;
            let extensible = self.shapes[from.0 as usize].extensible;
            let next_id = ShapeId(u32::try_from(self.shapes.len()).expect("ShapeTree overflow"));
            self.shapes.push(Shape {
                prototype,
                extensible,
                entries,
                transitions: Vec::new(),
            });
            return (next_id, existing.offset);
        }
        // Symbol IDs are GC-managed and may be reused. Cache transitions only
        // for interned atom keys so a stale SymbolId in the transition tree can
        // never alias a newly allocated symbol. Symbol-keyed shapes remain
        // reachable through live ObjectRecord.shape references and their keys
        // are traced from there.
        if let PropKey::Atom(_) = key {
            for &(edge_key, edge_flags, target) in &self.shapes[from.0 as usize].transitions {
                if edge_key == key && edge_flags == flags {
                    let slot = self.shapes[target.0 as usize].lookup(key).unwrap();
                    return (target, slot);
                }
            }
        }
        let prototype = self.shapes[from.0 as usize].prototype;
        let extensible = self.shapes[from.0 as usize].extensible;
        let mut entries = self.shapes[from.0 as usize].entries.clone();
        let slot_offset = entries.len() as u32;
        entries.push(ShapeEntry {
            key,
            offset: slot_offset,
            flags,
        });

        let next_id = ShapeId(u32::try_from(self.shapes.len()).expect("ShapeTree overflow"));
        self.shapes.push(Shape {
            prototype,
            extensible,
            entries,
            transitions: Vec::new(),
        });
        if let PropKey::Atom(_) = key {
            self.shapes[from.0 as usize]
                .transitions
                .push((key, flags, next_id));
        }
        (next_id, slot_offset)
    }

    pub fn with_prototype(&mut self, from: ShapeId, prototype: Option<ObjectId>) -> ShapeId {
        let base = &self.shapes[from.0 as usize];
        if base.prototype == prototype {
            return from;
        }
        let next_id = ShapeId(u32::try_from(self.shapes.len()).expect("ShapeTree overflow"));
        self.shapes.push(Shape {
            prototype,
            extensible: base.extensible,
            entries: base.entries.clone(),
            transitions: Vec::new(),
        });
        next_id
    }

    pub fn remove_key(&mut self, from: ShapeId, key: PropKey) -> ShapeId {
        let base = &self.shapes[from.0 as usize];
        let entries: Vec<ShapeEntry> = base
            .entries
            .iter()
            .copied()
            .filter(|e| e.key != key)
            .collect();
        let next_id = ShapeId(u32::try_from(self.shapes.len()).expect("ShapeTree overflow"));
        self.shapes.push(Shape {
            prototype: base.prototype,
            extensible: base.extensible,
            entries,
            transitions: Vec::new(),
        });
        next_id
    }

    pub fn freeze_shape(&mut self, from: ShapeId) -> ShapeId {
        let base = &self.shapes[from.0 as usize];
        let entries: Vec<ShapeEntry> = base
            .entries
            .iter()
            .map(|e| {
                let mut f = e.flags.0 & !PropertyFlags::CONFIGURABLE;
                if !e.flags.is_accessor() {
                    f &= !PropertyFlags::WRITABLE;
                }
                ShapeEntry {
                    key: e.key,
                    offset: e.offset,
                    flags: PropertyFlags(f),
                }
            })
            .collect();
        let next_id = ShapeId(u32::try_from(self.shapes.len()).expect("ShapeTree overflow"));
        self.shapes.push(Shape {
            prototype: base.prototype,
            extensible: false,
            entries,
            transitions: Vec::new(),
        });
        next_id
    }

    pub fn is_frozen(&self, id: ShapeId) -> bool {
        let shape = &self.shapes[id.0 as usize];
        if shape.extensible {
            return false;
        }
        for e in &shape.entries {
            if e.flags.is_configurable() || (!e.flags.is_accessor() && e.flags.is_writable()) {
                return false;
            }
        }
        true
    }

    pub fn prevent_extensions_shape(&mut self, from: ShapeId) -> ShapeId {
        let base = &self.shapes[from.0 as usize];
        if !base.extensible {
            return from;
        }
        let next_id = ShapeId(u32::try_from(self.shapes.len()).expect("ShapeTree overflow"));
        self.shapes.push(Shape {
            prototype: base.prototype,
            extensible: false,
            entries: base.entries.clone(),
            transitions: Vec::new(),
        });
        next_id
    }

    pub fn is_extensible(&self, id: ShapeId) -> bool {
        self.shapes[id.0 as usize].extensible
    }

    pub fn seal_shape(&mut self, from: ShapeId) -> ShapeId {
        let base = &self.shapes[from.0 as usize];
        let entries: Vec<ShapeEntry> = base
            .entries
            .iter()
            .map(|e| ShapeEntry {
                key: e.key,
                offset: e.offset,
                flags: PropertyFlags(e.flags.0 & !PropertyFlags::CONFIGURABLE),
            })
            .collect();
        let next_id = ShapeId(u32::try_from(self.shapes.len()).expect("ShapeTree overflow"));
        self.shapes.push(Shape {
            prototype: base.prototype,
            extensible: false,
            entries,
            transitions: Vec::new(),
        });
        next_id
    }

    pub fn is_sealed(&self, id: ShapeId) -> bool {
        let shape = &self.shapes[id.0 as usize];
        if shape.extensible {
            return false;
        }
        for e in &shape.entries {
            if e.flags.is_configurable() {
                return false;
            }
        }
        true
    }
}
