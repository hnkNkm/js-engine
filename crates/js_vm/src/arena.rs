#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ObjectId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PropStorageId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExoticId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BufferId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AsyncFrameId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AccessorId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ArrayId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FunctionId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeFnId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostObjectId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StringId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BigIntId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UpvalueId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShapeId(pub u32);

impl ShapeId {
    pub const INVALID: Self = Self(u32::MAX);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SymbolId(pub u32);

impl SymbolId {
    pub const ITERATOR: Self = Self(0);
    pub const TO_STRING_TAG: Self = Self(1);
    pub const TO_PRIMITIVE: Self = Self(2);
    pub const HAS_INSTANCE: Self = Self(3);
    pub const IS_CONCAT_SPREADABLE: Self = Self(4);
    pub const ASYNC_ITERATOR: Self = Self(5);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RealmId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkColor {
    White,
    Gray,
    Black,
}

#[derive(Debug)]
struct ArenaSlot<T> {
    color: MarkColor,
    generation: u32,
    value: Option<T>,
}

#[derive(Debug)]
pub struct TypedArena<T> {
    slots: Vec<ArenaSlot<T>>,
    free_list: Vec<u32>,
    live_count: usize,
}

impl<T> Default for TypedArena<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> TypedArena<T> {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            free_list: Vec::new(),
            live_count: 0,
        }
    }

    pub fn alloc(&mut self, value: T) -> u32 {
        self.live_count += 1;
        if let Some(idx) = self.free_list.pop() {
            let slot = &mut self.slots[idx as usize];
            debug_assert!(slot.value.is_none());
            slot.color = MarkColor::White;
            slot.generation = slot.generation.wrapping_add(1);
            slot.value = Some(value);
            idx
        } else {
            let idx = u32::try_from(self.slots.len()).expect("TypedArena overflow");
            self.slots.push(ArenaSlot {
                color: MarkColor::White,
                generation: 1,
                value: Some(value),
            });
            idx
        }
    }

    #[inline]
    pub fn get(&self, id: u32) -> &T {
        self.slots[id as usize]
            .value
            .as_ref()
            .expect("dangling arena id access")
    }

    #[inline]
    pub fn get_mut(&mut self, id: u32) -> &mut T {
        self.slots[id as usize]
            .value
            .as_mut()
            .expect("dangling arena id access")
    }

    #[inline]
    pub fn is_live(&self, id: u32) -> bool {
        self.slots
            .get(id as usize)
            .and_then(|s| s.value.as_ref())
            .is_some()
    }

    #[inline]
    pub fn live_count(&self) -> usize {
        self.live_count
    }

    #[inline]
    pub fn generation(&self, id: u32) -> u32 {
        self.slots[id as usize].generation
    }

    #[inline]
    pub fn color(&self, id: u32) -> MarkColor {
        self.slots[id as usize].color
    }

    #[inline]
    pub fn set_color(&mut self, id: u32, color: MarkColor) {
        self.slots[id as usize].color = color;
    }

    pub fn sweep_white(&mut self) -> usize {
        let mut swept = 0usize;
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if slot.value.is_some() {
                if slot.color == MarkColor::White {
                    slot.value = None;
                    slot.color = MarkColor::White;
                    self.free_list.push(idx as u32);
                    self.live_count -= 1;
                    swept += 1;
                } else {
                    slot.color = MarkColor::White;
                }
            }
        }
        swept
    }

    pub fn iter_live_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.slots.iter().enumerate().filter_map(|(i, s)| {
            if s.value.is_some() {
                Some(i as u32)
            } else {
                None
            }
        })
    }
}
