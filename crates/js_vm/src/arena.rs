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
    pub const SPECIES: Self = Self(6);
    pub const MATCH: Self = Self(7);
    pub const REPLACE: Self = Self(8);
    pub const SEARCH: Self = Self(9);
    pub const SPLIT: Self = Self(10);
    pub const MATCH_ALL: Self = Self(11);
    pub const UNSCOPABLES: Self = Self(12);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RealmId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkColor {
    White,
    Gray,
    Black,
}

/// Per-arena sweep progress used to keep allocations made while an
/// incremental sweep is in flight from being collected in the current cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum SweepMode {
    #[default]
    Normal,
    Pending,
    InProgress(usize),
    Done,
}

impl SweepMode {
    #[inline]
    pub(crate) fn alloc_color(self, slot_idx: usize) -> MarkColor {
        match self {
            Self::Pending => MarkColor::Black,
            Self::InProgress(cursor) if slot_idx >= cursor => MarkColor::Black,
            Self::Normal | Self::InProgress(_) | Self::Done => MarkColor::White,
        }
    }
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
    sweep_mode: SweepMode,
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
            sweep_mode: SweepMode::Normal,
        }
    }

    pub fn alloc(&mut self, value: T) -> u32 {
        self.live_count += 1;
        if let Some(idx) = self.free_list.pop() {
            let slot = &mut self.slots[idx as usize];
            debug_assert!(slot.value.is_none());
            slot.color = self.sweep_mode.alloc_color(idx as usize);
            slot.generation = slot.generation.wrapping_add(1);
            slot.value = Some(value);
            idx
        } else {
            let idx = u32::try_from(self.slots.len()).expect("TypedArena overflow");
            let color = self.sweep_mode.alloc_color(idx as usize);
            self.slots.push(ArenaSlot {
                color,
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
        self.sweep_mode = SweepMode::Normal;
        swept
    }

    /// Marks every currently allocated slot with the appropriate sweep mode:
    /// unmarked (White) slots are dead and collectible, Black slots survive.
    pub(crate) fn begin_sweep(&mut self) {
        self.sweep_mode = SweepMode::Pending;
    }

    pub(crate) fn finish_sweep(&mut self) {
        self.sweep_mode = SweepMode::Normal;
    }

    /// Sweeps up to `max_slots` slots starting at `cursor`.
    /// Returns `(slots_scanned, arena_finished)`.
    pub(crate) fn sweep_white_prefix(
        &mut self,
        cursor: &mut usize,
        max_slots: usize,
    ) -> (usize, bool) {
        let len = self.slots.len();
        if *cursor >= len {
            *cursor = 0;
            self.sweep_mode = SweepMode::Done;
            return (0, true);
        }
        let start = *cursor;
        let max_slots = max_slots.max(1);
        let end = start.saturating_add(max_slots).min(len);
        self.sweep_mode = SweepMode::InProgress(start);
        for idx in start..end {
            let slot = &mut self.slots[idx];
            if slot.value.is_some() {
                if slot.color == MarkColor::White {
                    slot.value = None;
                    slot.color = MarkColor::White;
                    self.free_list.push(idx as u32);
                    self.live_count -= 1;
                } else {
                    slot.color = MarkColor::White;
                }
            }
        }
        if end >= len {
            *cursor = 0;
            self.sweep_mode = SweepMode::Done;
            (end - start, true)
        } else {
            *cursor = end;
            self.sweep_mode = SweepMode::InProgress(end);
            (end - start, false)
        }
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
