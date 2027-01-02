/// Zero-dependency regular expression engine.
///
/// Ordinary patterns run on a Thompson NFA / PikeVM in O(pattern_len * input_len)
/// worst-case time (ReDoS-resistant). Patterns using backreferences or
/// lookbehind use a bounded backtracking engine guarded by a step limit.
/// Character-class set expression used by both classic classes and
/// unicodeSets (`v` flag) classes. Set operations are evaluated per code point.
#[derive(Clone, Debug)]
pub enum ClassSet {
    Empty,
    Single(char),
    Range(char, char),
    CodeUnit(u16),
    CodeUnitRange(u16, u16),
    Digit,
    NotDigit,
    Word,
    NotWord,
    Space,
    NotSpace,
    Property {
        table: &'static [(u32, u32)],
        negated: bool,
    },
    Union(Vec<ClassSet>),
    Intersection(Vec<ClassSet>),
    Difference(Box<ClassSet>, Box<ClassSet>),
    Negated(Box<ClassSet>),
}

#[derive(Clone, Debug)]
pub enum RegInst {
    Char(char),
    CharCI(char),
    Any {
        dot_all: bool,
    },
    Class {
        set: ClassSet,
    },
    AssertStart,
    AssertEnd,
    WordBoundary {
        negated: bool,
    },
    Lookahead {
        sub: Box<CompiledRegExp>,
        negated: bool,
        group_start: usize,
        group_end: usize,
    },
    Lookbehind {
        sub: Box<CompiledRegExp>,
        negated: bool,
        group_start: usize,
        group_end: usize,
        min_len: usize,
        max_len: Option<usize>,
    },
    Backref {
        group: usize,
        ignore_case: bool,
    },
    Split(usize, usize),
    Jmp(usize),
    Save(usize),
    Match,
}

#[derive(Clone, Debug)]
enum RegNode {
    Empty,
    Inst(RegInst),
    Seq(Vec<RegNode>),
    Alt(Vec<RegNode>),
    Repeat {
        node: Box<RegNode>,
        min: usize,
        max: Option<usize>,
        lazy: bool,
    },
    Group {
        group_idx: Option<usize>,
        node: Box<RegNode>,
    },
    Backref(usize),
    NamedBackref(String),
    Lookaround {
        behind: bool,
        negated: bool,
        node: Box<RegNode>,
        group_start: usize,
        group_end: usize,
    },
}

const MAX_QUANTIFIER: usize = 1024;
const MAX_PIKE_STEPS: usize = 50_000_000;
const MAX_BACKTRACK_STEPS: usize = 500_000;
const TICK_STEP_INTERVAL: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegExpExecError {
    StepLimit,
    Interrupted,
}

struct StepLimiter<'a> {
    steps: usize,
    limit: usize,
    tick: &'a mut dyn FnMut() -> bool,
}

impl StepLimiter<'_> {
    #[inline]
    fn step(&mut self) -> Result<(), RegExpExecError> {
        self.steps += 1;
        if self.steps > self.limit {
            return Err(RegExpExecError::StepLimit);
        }
        if self.steps & (TICK_STEP_INTERVAL - 1) == 0 && (self.tick)() {
            return Err(RegExpExecError::Interrupted);
        }
        Ok(())
    }

    #[inline]
    fn check_limit(&self) -> Result<(), RegExpExecError> {
        if self.steps > self.limit {
            Err(RegExpExecError::StepLimit)
        } else {
            Ok(())
        }
    }
}

pub type CaptureGroups = Vec<Option<(usize, usize)>>;
type SaveSlots = Vec<Option<usize>>;
type SavesResult = Result<Option<SaveSlots>, RegExpExecError>;
type BtMatchResult = Result<Option<(SaveSlots, usize)>, RegExpExecError>;

#[derive(Clone, Debug)]
pub struct CompiledRegExp {
    pub pattern: String,
    pub source_units: Vec<u16>,
    pub flags: String,
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub sticky: bool,
    pub unicode: bool,
    pub unicode_sets: bool,
    pub has_indices: bool,
    pub num_groups: usize,
    named_groups: Vec<(String, usize)>,
    needs_backtrack: bool,
    code: Vec<RegInst>,
}

impl CompiledRegExp {
    pub fn compile(pattern: &str, flags: &str) -> Result<Self, String> {
        let mut global = false;
        let mut ignore_case = false;
        let mut multiline = false;
        let mut dot_all = false;
        let mut sticky = false;
        let mut unicode = false;
        let mut unicode_sets = false;
        let mut has_indices = false;
        let mut seen_flags: Vec<char> = Vec::new();
        for ch in flags.chars() {
            if seen_flags.contains(&ch) {
                return Err(format!("duplicate RegExp flag '{ch}'"));
            }
            seen_flags.push(ch);
            match ch {
                'g' => global = true,
                'i' => ignore_case = true,
                'm' => multiline = true,
                's' => dot_all = true,
                'y' => sticky = true,
                'u' => unicode = true,
                'v' => unicode_sets = true,
                'd' => has_indices = true,
                other => return Err(format!("invalid RegExp flag '{other}'")),
            }
        }
        if unicode && unicode_sets {
            return Err("invalid RegExp flags: 'u' and 'v' cannot be combined".into());
        }
        let mut canonical = String::with_capacity(8);
        if has_indices {
            canonical.push('d');
        }
        if global {
            canonical.push('g');
        }
        if ignore_case {
            canonical.push('i');
        }
        if multiline {
            canonical.push('m');
        }
        if dot_all {
            canonical.push('s');
        }
        if unicode {
            canonical.push('u');
        }
        if unicode_sets {
            canonical.push('v');
        }
        if sticky {
            canonical.push('y');
        }

        let mut compiler = RegCompiler {
            chars: pattern.chars().collect(),
            pos: 0,
            ignore_case,
            dot_all,
            unicode,
            unicode_sets,
            next_group: 1,
            named_groups: Vec::new(),
            has_backtrack: false,
        };
        let root = compiler.parse_alt()?;
        if compiler.pos < compiler.chars.len() {
            return Err(format!(
                "unexpected '{}' in regular expression",
                compiler.chars[compiler.pos]
            ));
        }
        let num_groups = compiler.next_group;
        let named_groups = compiler.named_groups;
        let needs_backtrack = compiler.has_backtrack;
        let ctx = EmitCtx {
            ignore_case,
            multiline,
            dot_all,
            unicode,
            unicode_sets,
            num_groups,
            named_groups: &named_groups,
        };
        let mut code = Vec::new();
        code.push(RegInst::Save(0));
        emit_node(&root, &mut code, &ctx)?;
        code.push(RegInst::Save(1));
        code.push(RegInst::Match);
        Ok(Self {
            pattern: pattern.to_string(),
            source_units: pattern.encode_utf16().collect(),
            flags: canonical,
            global,
            ignore_case,
            multiline,
            dot_all,
            sticky,
            unicode,
            unicode_sets,
            has_indices,
            num_groups,
            named_groups,
            needs_backtrack,
            code,
        })
    }

    pub fn named_groups(&self) -> &[(String, usize)] {
        &self.named_groups
    }

    pub fn has_named_groups(&self) -> bool {
        !self.named_groups.is_empty()
    }

    /// Executes the pattern from `start_u16` (UTF-16 code unit offset).
    /// Returns byte-offset `(start, end)` pairs for group 0 and each capture.
    /// The byte offsets are valid for UTF-8 `input`; use
    /// [`CompiledRegExp::exec_units`] for exact UTF-16 unit offsets.
    pub fn exec(
        &self,
        input: &str,
        start_u16: usize,
    ) -> Result<Option<CaptureGroups>, RegExpExecError> {
        let units: Vec<u16> = input.encode_utf16().collect();
        let groups = self.exec_units(&units, start_u16)?;
        Ok(groups.map(|groups| {
            groups
                .into_iter()
                .map(|group| {
                    group.map(|(start, end)| {
                        (
                            unit_to_byte_offset(input, start),
                            unit_to_byte_offset(input, end),
                        )
                    })
                })
                .collect()
        }))
    }

    /// Executes the pattern on exact UTF-16 code units and returns UTF-16
    /// unit-offset `(start, end)` pairs for group 0 and each capture.
    pub(crate) fn exec_units(
        &self,
        input: &[u16],
        start_u16: usize,
    ) -> Result<Option<CaptureGroups>, RegExpExecError> {
        let mut never_interrupt = || false;
        self.exec_with_tick(input, start_u16, &mut never_interrupt)
    }

    /// Like `exec_units`, but polls `tick` periodically (roughly every 4096 VM
    /// steps); returning `true` from `tick` aborts with `Interrupted`.
    pub(crate) fn exec_with_tick(
        &self,
        input: &[u16],
        start_u16: usize,
        tick: &mut dyn FnMut() -> bool,
    ) -> Result<Option<CaptureGroups>, RegExpExecError> {
        let chars = tokenize_input(input, self.unicode);
        let Some(start_idx) = u16_to_char_index(&chars, input.len(), start_u16) else {
            return Ok(None);
        };
        let saves = if self.needs_backtrack {
            self.exec_backtrack(&chars, start_idx, tick)?
        } else {
            self.exec_pike(&chars, start_idx, tick)?
        };
        Ok(saves.map(|saves| self.saves_to_groups(&saves)))
    }

    fn saves_to_groups(&self, saves: &[Option<usize>]) -> CaptureGroups {
        let mut groups = Vec::with_capacity(self.num_groups);
        for g in 0..self.num_groups {
            let start = saves.get(g * 2).copied().flatten();
            let end = saves.get(g * 2 + 1).copied().flatten();
            match (start, end) {
                (Some(s), Some(e)) => groups.push(Some((s, e))),
                _ => groups.push(None),
            }
        }
        groups
    }

    fn exec_pike(
        &self,
        chars: &[(usize, RegChar)],
        start_idx: usize,
        tick: &mut dyn FnMut() -> bool,
    ) -> SavesResult {
        let num_slots = self.num_groups * 2;
        let mut current: Vec<(usize, Vec<Option<usize>>)> = Vec::new();
        let mut next: Vec<(usize, Vec<Option<usize>>)> = Vec::new();
        let mut best: Option<Vec<Option<usize>>> = None;
        let mut seen = vec![usize::MAX; self.code.len()];
        let end_start = if self.sticky { start_idx } else { chars.len() };
        let mut steps = StepLimiter {
            steps: 0,
            limit: MAX_PIKE_STEPS,
            tick,
        };

        for idx in start_idx..=chars.len() {
            let gen = idx - start_idx;
            if best.is_none() && idx <= end_start {
                self.add_thread(
                    &mut current,
                    0,
                    vec![None; num_slots],
                    chars,
                    idx,
                    &mut seen,
                    gen,
                    &mut steps,
                )?;
            }
            if current.is_empty() {
                if best.is_some() || idx >= end_start {
                    break;
                }
                continue;
            }
            let ch_opt = chars.get(idx).map(|&(_, c)| c);
            let next_gen = gen + 1;
            for (pc, saves) in current.drain(..) {
                steps.step()?;
                match &self.code[pc] {
                    RegInst::Match => {
                        best = Some(saves);
                        break;
                    }
                    RegInst::Char(c) => {
                        if ch_opt.is_some_and(|ch| reg_char_matches_char(ch, *c, false)) {
                            self.add_thread(
                                &mut next,
                                pc + 1,
                                saves,
                                chars,
                                idx + 1,
                                &mut seen,
                                next_gen,
                                &mut steps,
                            )?;
                        }
                    }
                    RegInst::CharCI(c) => {
                        if let Some(ch) = ch_opt {
                            if reg_char_matches_char(ch, *c, true) {
                                self.add_thread(
                                    &mut next,
                                    pc + 1,
                                    saves,
                                    chars,
                                    idx + 1,
                                    &mut seen,
                                    next_gen,
                                    &mut steps,
                                )?;
                            }
                        }
                    }
                    RegInst::Any { dot_all } => {
                        if let Some(ch) = ch_opt {
                            if *dot_all || !is_line_terminator(ch) {
                                self.add_thread(
                                    &mut next,
                                    pc + 1,
                                    saves,
                                    chars,
                                    idx + 1,
                                    &mut seen,
                                    next_gen,
                                    &mut steps,
                                )?;
                            }
                        }
                    }
                    RegInst::Class { set } => {
                        if let Some(ch) = ch_opt {
                            if class_matches(set, ch, self.ignore_case) {
                                self.add_thread(
                                    &mut next,
                                    pc + 1,
                                    saves,
                                    chars,
                                    idx + 1,
                                    &mut seen,
                                    next_gen,
                                    &mut steps,
                                )?;
                            }
                        }
                    }
                    _ => {}
                }
            }
            std::mem::swap(&mut current, &mut next);
            next.clear();
            if current.is_empty() && best.is_some() {
                break;
            }
        }
        Ok(best)
    }

    fn match_at_pike_with_saves(
        &self,
        chars: &[(usize, RegChar)],
        start_idx: usize,
        initial_saves: SaveSlots,
        steps: &mut StepLimiter<'_>,
    ) -> SavesResult {
        let mut current: Vec<(usize, Vec<Option<usize>>)> = Vec::new();
        let mut next: Vec<(usize, Vec<Option<usize>>)> = Vec::new();
        let mut best: Option<Vec<Option<usize>>> = None;
        let mut seen = vec![usize::MAX; self.code.len()];
        self.add_thread(
            &mut current,
            0,
            initial_saves,
            chars,
            start_idx,
            &mut seen,
            0,
            steps,
        )?;

        for idx in start_idx..=chars.len() {
            if current.is_empty() {
                break;
            }
            let ch_opt = chars.get(idx).map(|&(_, c)| c);
            let next_gen = (idx - start_idx) + 1;
            for (pc, saves) in current.drain(..) {
                steps.step()?;
                match &self.code[pc] {
                    RegInst::Match => {
                        best = Some(saves);
                        break;
                    }
                    RegInst::Char(c) => {
                        if ch_opt.is_some_and(|ch| reg_char_matches_char(ch, *c, false)) {
                            self.add_thread(
                                &mut next,
                                pc + 1,
                                saves,
                                chars,
                                idx + 1,
                                &mut seen,
                                next_gen,
                                steps,
                            )?;
                        }
                    }
                    RegInst::CharCI(c) => {
                        if let Some(ch) = ch_opt {
                            if reg_char_matches_char(ch, *c, true) {
                                self.add_thread(
                                    &mut next,
                                    pc + 1,
                                    saves,
                                    chars,
                                    idx + 1,
                                    &mut seen,
                                    next_gen,
                                    steps,
                                )?;
                            }
                        }
                    }
                    RegInst::Any { dot_all } => {
                        if let Some(ch) = ch_opt {
                            if *dot_all || !is_line_terminator(ch) {
                                self.add_thread(
                                    &mut next,
                                    pc + 1,
                                    saves,
                                    chars,
                                    idx + 1,
                                    &mut seen,
                                    next_gen,
                                    steps,
                                )?;
                            }
                        }
                    }
                    RegInst::Class { set } => {
                        if let Some(ch) = ch_opt {
                            if class_matches(set, ch, self.ignore_case) {
                                self.add_thread(
                                    &mut next,
                                    pc + 1,
                                    saves,
                                    chars,
                                    idx + 1,
                                    &mut seen,
                                    next_gen,
                                    steps,
                                )?;
                            }
                        }
                    }
                    _ => {}
                }
            }
            std::mem::swap(&mut current, &mut next);
            next.clear();
        }
        Ok(best)
    }

    #[allow(clippy::too_many_arguments)]
    fn add_thread(
        &self,
        list: &mut Vec<(usize, Vec<Option<usize>>)>,
        pc: usize,
        mut saves: Vec<Option<usize>>,
        chars: &[(usize, RegChar)],
        idx: usize,
        seen: &mut [usize],
        gen: usize,
        steps: &mut StepLimiter<'_>,
    ) -> Result<(), RegExpExecError> {
        steps.step()?;
        if pc >= self.code.len() || seen[pc] == gen {
            return Ok(());
        }
        seen[pc] = gen;
        let byte_pos = unit_offset(chars, idx);
        match &self.code[pc] {
            RegInst::Jmp(target) => {
                self.add_thread(list, *target, saves, chars, idx, seen, gen, steps)?;
            }
            RegInst::Split(a, b) => {
                self.add_thread(list, *a, saves.clone(), chars, idx, seen, gen, steps)?;
                self.add_thread(list, *b, saves, chars, idx, seen, gen, steps)?;
            }
            RegInst::Save(slot) => {
                if *slot < saves.len() {
                    saves[*slot] = Some(byte_pos);
                }
                self.add_thread(list, pc + 1, saves, chars, idx, seen, gen, steps)?;
            }
            RegInst::AssertStart => {
                let ok =
                    idx == 0 || (self.multiline && idx > 0 && is_line_terminator(chars[idx - 1].1));
                if ok {
                    self.add_thread(list, pc + 1, saves, chars, idx, seen, gen, steps)?;
                }
            }
            RegInst::AssertEnd => {
                let ok = idx == chars.len()
                    || (self.multiline && idx < chars.len() && is_line_terminator(chars[idx].1));
                if ok {
                    self.add_thread(list, pc + 1, saves, chars, idx, seen, gen, steps)?;
                }
            }
            RegInst::WordBoundary { negated } => {
                let prev_word = idx > 0 && is_word_char(chars[idx - 1].1);
                let next_word = idx < chars.len() && is_word_char(chars[idx].1);
                let is_boundary = prev_word != next_word;
                if is_boundary != *negated {
                    self.add_thread(list, pc + 1, saves, chars, idx, seen, gen, steps)?;
                }
            }
            RegInst::Lookahead {
                sub,
                negated,
                group_start,
                group_end,
            } => {
                let mut sub_saves = saves.clone();
                for slot in groups_slot_range(*group_start, *group_end) {
                    if slot < sub_saves.len() {
                        sub_saves[slot] = None;
                    }
                }
                let sub_result = sub.match_at_pike_with_saves(chars, idx, sub_saves, steps)?;
                let matched = sub_result.is_some();
                if matched != *negated {
                    if *negated {
                        for slot in groups_slot_range(*group_start, *group_end) {
                            if slot < saves.len() {
                                saves[slot] = None;
                            }
                        }
                    } else if let Some(new_saves) = sub_result {
                        for slot in groups_slot_range(*group_start, *group_end) {
                            if slot < saves.len() {
                                saves[slot] = new_saves.get(slot).copied().flatten();
                            }
                        }
                    }
                    self.add_thread(list, pc + 1, saves, chars, idx, seen, gen, steps)?;
                }
            }
            _ => list.push((pc, saves)),
        }
        Ok(())
    }

    fn exec_backtrack(
        &self,
        chars: &[(usize, RegChar)],
        start_idx: usize,
        tick: &mut dyn FnMut() -> bool,
    ) -> SavesResult {
        let num_slots = self.num_groups * 2;
        let end_start = if self.sticky { start_idx } else { chars.len() };
        let mut steps = StepLimiter {
            steps: 0,
            limit: MAX_BACKTRACK_STEPS,
            tick,
        };
        for start in start_idx..=end_start {
            let saves = vec![None; num_slots];
            if let Some((found, _end)) =
                self.bt_match(chars, start, saves, None, None, &mut steps)?
            {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn bt_match(
        &self,
        chars: &[(usize, RegChar)],
        start_idx: usize,
        initial_saves: SaveSlots,
        required_end: Option<usize>,
        max_end: Option<usize>,
        steps: &mut StepLimiter<'_>,
    ) -> BtMatchResult {
        struct BtFrame {
            pc: usize,
            idx: usize,
            saves: Vec<Option<usize>>,
        }

        let mut stack: Vec<BtFrame> = Vec::new();
        let mut pc = 0usize;
        let mut idx = start_idx;
        let mut saves = initial_saves;
        macro_rules! backtrack {
            () => {{
                if let Some(frame) = stack.pop() {
                    pc = frame.pc;
                    idx = frame.idx;
                    saves = frame.saves;
                    continue;
                } else {
                    return Ok(None);
                }
            }};
        }

        loop {
            steps.step()?;
            match &self.code[pc] {
                RegInst::Match => {
                    if required_end.is_none() || required_end == Some(idx) {
                        return Ok(Some((saves, idx)));
                    }
                    backtrack!();
                }
                RegInst::Char(c) => {
                    if max_end.is_none_or(|m| idx < m)
                        && chars
                            .get(idx)
                            .is_some_and(|&(_, ch)| reg_char_matches_char(ch, *c, false))
                    {
                        idx += 1;
                        pc += 1;
                    } else {
                        backtrack!();
                    }
                }
                RegInst::CharCI(c) => {
                    if max_end.is_some_and(|m| idx >= m) {
                        backtrack!();
                    }
                    if let Some(&(_, ch)) = chars.get(idx) {
                        if reg_char_matches_char(ch, *c, true) {
                            idx += 1;
                            pc += 1;
                        } else {
                            backtrack!();
                        }
                    } else {
                        backtrack!();
                    }
                }
                RegInst::Any { dot_all } => {
                    if max_end.is_some_and(|m| idx >= m) {
                        backtrack!();
                    }
                    if let Some(&(_, ch)) = chars.get(idx) {
                        if *dot_all || !is_line_terminator(ch) {
                            idx += 1;
                            pc += 1;
                        } else {
                            backtrack!();
                        }
                    } else {
                        backtrack!();
                    }
                }
                RegInst::Class { set } => {
                    if max_end.is_some_and(|m| idx >= m) {
                        backtrack!();
                    }
                    if let Some(&(_, ch)) = chars.get(idx) {
                        if class_matches(set, ch, self.ignore_case) {
                            idx += 1;
                            pc += 1;
                        } else {
                            backtrack!();
                        }
                    } else {
                        backtrack!();
                    }
                }
                RegInst::AssertStart => {
                    let ok = idx == 0
                        || (self.multiline && idx > 0 && is_line_terminator(chars[idx - 1].1));
                    if ok {
                        pc += 1;
                    } else {
                        backtrack!();
                    }
                }
                RegInst::AssertEnd => {
                    let ok = idx == chars.len()
                        || (self.multiline
                            && idx < chars.len()
                            && is_line_terminator(chars[idx].1));
                    if ok {
                        pc += 1;
                    } else {
                        backtrack!();
                    }
                }
                RegInst::WordBoundary { negated } => {
                    let prev_word = idx > 0 && is_word_char(chars[idx - 1].1);
                    let next_word = idx < chars.len() && is_word_char(chars[idx].1);
                    let is_boundary = prev_word != next_word;
                    if is_boundary != *negated {
                        pc += 1;
                    } else {
                        backtrack!();
                    }
                }
                RegInst::Split(a, b) => {
                    let (left, right) = (*a, *b);
                    stack.push(BtFrame {
                        pc: right,
                        idx,
                        saves: saves.clone(),
                    });
                    pc = left;
                }
                RegInst::Jmp(target) => {
                    pc = *target;
                }
                RegInst::Save(slot) => {
                    if *slot < saves.len() {
                        saves[*slot] = Some(unit_offset(chars, idx));
                    }
                    pc += 1;
                }
                RegInst::Backref { group, ignore_case } => {
                    let (Some(bs), Some(be)) = (
                        saves.get(group * 2).copied().flatten(),
                        saves.get(group * 2 + 1).copied().flatten(),
                    ) else {
                        backtrack!();
                    };
                    let total_units = unit_offset(chars, chars.len());
                    if bs > be || be > total_units {
                        backtrack!();
                    }
                    let (Some(start_i), Some(end_i)) =
                        (unit_to_char_index(chars, bs), unit_to_char_index(chars, be))
                    else {
                        backtrack!();
                    };
                    let count = end_i - start_i;
                    let consume_limit = max_end.unwrap_or(chars.len());
                    if idx + count > consume_limit || idx + count > chars.len() {
                        backtrack!();
                    }
                    let matches = chars[idx..idx + count]
                        .iter()
                        .zip(chars[start_i..end_i].iter())
                        .all(|(&(_, a), &(_, b))| input_chars_eq_ci(a, b, *ignore_case));
                    if matches {
                        idx += count;
                        pc += 1;
                    } else {
                        backtrack!();
                    }
                }
                RegInst::Lookahead {
                    sub,
                    negated,
                    group_start,
                    group_end,
                } => {
                    let mut sub_saves = saves.clone();
                    for slot in groups_slot_range(*group_start, *group_end) {
                        if slot < sub_saves.len() {
                            sub_saves[slot] = None;
                        }
                    }
                    let sub_result = sub.bt_match(chars, idx, sub_saves, None, None, steps)?;
                    let matched = sub_result.is_some();
                    if matched == *negated {
                        backtrack!();
                    }
                    if *negated {
                        for slot in groups_slot_range(*group_start, *group_end) {
                            if slot < saves.len() {
                                saves[slot] = None;
                            }
                        }
                    } else if let Some((new_saves, _)) = sub_result {
                        for slot in groups_slot_range(*group_start, *group_end) {
                            if slot < saves.len() {
                                saves[slot] = new_saves.get(slot).copied().flatten();
                            }
                        }
                    }
                    pc += 1;
                }
                RegInst::Lookbehind {
                    sub,
                    negated,
                    group_start,
                    group_end,
                    min_len,
                    max_len,
                } => {
                    let mut found: Option<Vec<Option<usize>>> = None;
                    if let Some(hi) = idx.checked_sub(*min_len) {
                        let lo = match *max_len {
                            Some(max_len) => idx.saturating_sub(max_len),
                            None => 0,
                        };
                        if lo <= hi {
                            for candidate in lo..=hi {
                                steps.check_limit()?;
                                let mut sub_saves = saves.clone();
                                for slot in groups_slot_range(*group_start, *group_end) {
                                    if slot < sub_saves.len() {
                                        sub_saves[slot] = None;
                                    }
                                }
                                if let Some((new_saves, end)) = sub.bt_match(
                                    chars,
                                    candidate,
                                    sub_saves,
                                    Some(idx),
                                    Some(idx),
                                    steps,
                                )? {
                                    if end == idx {
                                        found = Some(new_saves);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    let matched = found.is_some();
                    if matched == *negated {
                        backtrack!();
                    }
                    if *negated {
                        for slot in groups_slot_range(*group_start, *group_end) {
                            if slot < saves.len() {
                                saves[slot] = None;
                            }
                        }
                    } else if let Some(new_saves) = found {
                        for slot in groups_slot_range(*group_start, *group_end) {
                            if slot < saves.len() {
                                saves[slot] = new_saves.get(slot).copied().flatten();
                            }
                        }
                    }
                    pc += 1;
                }
            }
        }
    }
}

struct EmitCtx<'a> {
    ignore_case: bool,
    multiline: bool,
    dot_all: bool,
    unicode: bool,
    unicode_sets: bool,
    num_groups: usize,
    named_groups: &'a [(String, usize)],
}

fn emit_node(node: &RegNode, code: &mut Vec<RegInst>, ctx: &EmitCtx) -> Result<(), String> {
    match node {
        RegNode::Empty => {}
        RegNode::Inst(inst) => code.push(inst.clone()),
        RegNode::Seq(nodes) => {
            for n in nodes {
                emit_node(n, code, ctx)?;
            }
        }
        RegNode::Alt(branches) => {
            if branches.is_empty() {
                return Ok(());
            }
            if branches.len() == 1 {
                emit_node(&branches[0], code, ctx)?;
                return Ok(());
            }
            let mut end_jumps = Vec::with_capacity(branches.len() - 1);
            for branch in &branches[..branches.len() - 1] {
                let split_pos = code.len();
                code.push(RegInst::Split(0, 0));
                let left_pos = code.len();
                emit_node(branch, code, ctx)?;
                let jmp_pos = code.len();
                code.push(RegInst::Jmp(0));
                end_jumps.push(jmp_pos);
                let right_pos = code.len();
                code[split_pos] = RegInst::Split(left_pos, right_pos);
            }
            emit_node(branches.last().unwrap(), code, ctx)?;
            let end_pos = code.len();
            for j in end_jumps {
                code[j] = RegInst::Jmp(end_pos);
            }
        }
        RegNode::Repeat {
            node: inner,
            min,
            max,
            lazy,
        } => {
            for _ in 0..*min {
                emit_node(inner, code, ctx)?;
            }
            match *max {
                Some(mx) => {
                    for _ in *min..mx {
                        let split_pos = code.len();
                        code.push(RegInst::Split(0, 0));
                        let body_pos = code.len();
                        emit_node(inner, code, ctx)?;
                        let after = code.len();
                        code[split_pos] = if *lazy {
                            RegInst::Split(after, body_pos)
                        } else {
                            RegInst::Split(body_pos, after)
                        };
                    }
                }
                None => {
                    let split_pos = code.len();
                    code.push(RegInst::Split(0, 0));
                    let body_pos = code.len();
                    emit_node(inner, code, ctx)?;
                    code.push(RegInst::Jmp(split_pos));
                    let after = code.len();
                    code[split_pos] = if *lazy {
                        RegInst::Split(after, body_pos)
                    } else {
                        RegInst::Split(body_pos, after)
                    };
                }
            }
        }
        RegNode::Group { group_idx, node } => {
            if let Some(g) = *group_idx {
                code.push(RegInst::Save(g * 2));
                emit_node(node, code, ctx)?;
                code.push(RegInst::Save(g * 2 + 1));
            } else {
                emit_node(node, code, ctx)?;
            }
        }
        RegNode::Backref(group) => {
            if *group == 0 || *group >= ctx.num_groups {
                return Err(format!("invalid backreference '\\{group}'"));
            }
            code.push(RegInst::Backref {
                group: *group,
                ignore_case: ctx.ignore_case,
            });
        }
        RegNode::NamedBackref(name) => {
            let Some((_, group)) = ctx.named_groups.iter().find(|(n, _)| n == name) else {
                return Err(format!("invalid named capture referenced '{name}'"));
            };
            code.push(RegInst::Backref {
                group: *group,
                ignore_case: ctx.ignore_case,
            });
        }
        RegNode::Lookaround {
            behind,
            negated,
            node,
            group_start,
            group_end,
        } => {
            let mut sub_code = Vec::new();
            emit_node(node, &mut sub_code, ctx)?;
            sub_code.push(RegInst::Match);
            let sub = CompiledRegExp {
                pattern: String::new(),
                source_units: Vec::new(),
                flags: String::new(),
                global: false,
                ignore_case: ctx.ignore_case,
                multiline: ctx.multiline,
                dot_all: ctx.dot_all,
                sticky: true,
                unicode: ctx.unicode,
                unicode_sets: ctx.unicode_sets,
                has_indices: false,
                num_groups: ctx.num_groups,
                named_groups: Vec::new(),
                needs_backtrack: false,
                code: sub_code,
            };
            if *behind {
                let (min_len, max_len) = length_bounds(node);
                code.push(RegInst::Lookbehind {
                    sub: Box::new(sub),
                    negated: *negated,
                    group_start: *group_start,
                    group_end: *group_end,
                    min_len,
                    max_len,
                });
            } else {
                code.push(RegInst::Lookahead {
                    sub: Box::new(sub),
                    negated: *negated,
                    group_start: *group_start,
                    group_end: *group_end,
                });
            }
        }
    }
    Ok(())
}

fn length_bounds(node: &RegNode) -> (usize, Option<usize>) {
    match node {
        RegNode::Empty => (0, Some(0)),
        RegNode::Inst(inst) => match inst {
            RegInst::Char(_) | RegInst::CharCI(_) | RegInst::Any { .. } | RegInst::Class { .. } => {
                (1, Some(1))
            }
            RegInst::Backref { .. } => (0, None),
            _ => (0, Some(0)),
        },
        RegNode::Seq(nodes) => {
            let mut min_len = 0usize;
            let mut max_len = Some(0usize);
            for n in nodes {
                let (mn, mx) = length_bounds(n);
                min_len = min_len.saturating_add(mn);
                max_len = match (max_len, mx) {
                    (Some(a), Some(b)) => a.checked_add(b),
                    _ => None,
                };
            }
            (min_len, max_len)
        }
        RegNode::Alt(branches) => {
            if branches.is_empty() {
                return (0, Some(0));
            }
            let mut min_len = usize::MAX;
            let mut max_len = Some(0usize);
            for b in branches {
                let (mn, mx) = length_bounds(b);
                min_len = min_len.min(mn);
                max_len = match (max_len, mx) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    _ => None,
                };
            }
            (min_len, max_len)
        }
        RegNode::Repeat { node, min, max, .. } => {
            let (inner_min, inner_max) = length_bounds(node);
            let min_len = min.saturating_mul(inner_min);
            let max_len = match (max, inner_max) {
                (Some(count), Some(inner)) => count.checked_mul(inner),
                (None, Some(0)) => Some(0),
                _ => None,
            };
            (min_len, max_len)
        }
        RegNode::Group { node, .. } => length_bounds(node),
        RegNode::Backref(_) | RegNode::NamedBackref(_) => (0, None),
        RegNode::Lookaround { .. } => (0, Some(0)),
    }
}

fn groups_slot_range(group_start: usize, group_end: usize) -> std::ops::Range<usize> {
    (group_start * 2)..(group_end * 2)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RegChar {
    Scalar(char),
    Surrogate(u16),
}

impl RegChar {
    #[inline]
    fn code_point(self) -> u32 {
        match self {
            RegChar::Scalar(c) => c as u32,
            RegChar::Surrogate(u) => u as u32,
        }
    }

    #[inline]
    fn as_char(self) -> Option<char> {
        match self {
            RegChar::Scalar(c) => Some(c),
            RegChar::Surrogate(_) => None,
        }
    }

    #[inline]
    fn len_utf16(self) -> usize {
        match self {
            RegChar::Scalar(c) => c.len_utf16(),
            RegChar::Surrogate(_) => 1,
        }
    }
}

/// Escapes a RegExp pattern for the `source` property / `toString`, matching
/// `EscapeRegExpPattern`: empty patterns become `(?:)`, unescaped `/` is
/// escaped, line terminators are escaped, and lone surrogates remain raw.
pub(crate) fn escape_regexp_source(units: &[u16]) -> Vec<u16> {
    if units.is_empty() {
        return "(?:)".encode_utf16().collect();
    }
    let mut out = Vec::with_capacity(units.len());
    let mut backslashes = 0usize;
    for &unit in units {
        match unit {
            0x5C => {
                out.push(unit);
                backslashes += 1;
            }
            0x2F => {
                if backslashes.is_multiple_of(2) {
                    out.push(0x5C);
                }
                out.push(unit);
                backslashes = 0;
            }
            0x0A => {
                out.extend("\\n".encode_utf16());
                backslashes = 0;
            }
            0x0D => {
                out.extend("\\r".encode_utf16());
                backslashes = 0;
            }
            0x2028 => {
                out.extend("\\u2028".encode_utf16());
                backslashes = 0;
            }
            0x2029 => {
                out.extend("\\u2029".encode_utf16());
                backslashes = 0;
            }
            _ => {
                out.push(unit);
                backslashes = 0;
            }
        }
    }
    out
}

/// Converts exact UTF-16 pattern units into a valid UTF-8 pattern source by
/// escaping lone surrogates as `\uXXXX`; valid surrogate pairs stay as scalar
/// characters.
pub(crate) fn escape_lone_surrogates(units: &[u16]) -> String {
    let mut out = String::new();
    let mut i = 0usize;
    while i < units.len() {
        let unit = units[i];
        if (0xD800..=0xDBFF).contains(&unit)
            && i + 1 < units.len()
            && (0xDC00..=0xDFFF).contains(&units[i + 1])
        {
            let cp = 0x10000 + (((unit - 0xD800) as u32) << 10) + (units[i + 1] - 0xDC00) as u32;
            if let Some(ch) = char::from_u32(cp) {
                out.push(ch);
                i += 2;
                continue;
            }
        }
        if (0xD800..=0xDFFF).contains(&unit) {
            out.push_str(&format!("\\u{unit:04X}"));
        } else if let Some(ch) = char::from_u32(unit as u32) {
            out.push(ch);
        }
        i += 1;
    }
    out
}

fn tokenize_input(input: &[u16], unicode: bool) -> Vec<(usize, RegChar)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < input.len() {
        let unit = input[i];
        if unicode
            && (0xD800..=0xDBFF).contains(&unit)
            && i + 1 < input.len()
            && (0xDC00..=0xDFFF).contains(&input[i + 1])
        {
            let cp = 0x10000 + (((unit - 0xD800) as u32) << 10) + (input[i + 1] - 0xDC00) as u32;
            let ch = char::from_u32(cp).expect("valid surrogate pair");
            out.push((i, RegChar::Scalar(ch)));
            i += 2;
        } else if (0xD800..=0xDFFF).contains(&unit) {
            out.push((i, RegChar::Surrogate(unit)));
            i += 1;
        } else {
            let ch = char::from_u32(unit as u32).expect("valid BMP scalar");
            out.push((i, RegChar::Scalar(ch)));
            i += 1;
        }
    }
    out
}

#[inline]
fn is_word_char(c: RegChar) -> bool {
    c.as_char()
        .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

#[inline]
fn is_line_terminator(c: RegChar) -> bool {
    matches!(c.as_char(), Some('\n' | '\r' | '\u{2028}' | '\u{2029}'))
}

fn chars_eq_ci(a: char, b: char, ignore_case: bool) -> bool {
    if !ignore_case {
        return a == b;
    }
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

#[inline]
fn reg_char_matches_char(ch: RegChar, pattern: char, ignore_case: bool) -> bool {
    match ch {
        RegChar::Scalar(scalar) => chars_eq_ci(pattern, scalar, ignore_case),
        RegChar::Surrogate(_) => false,
    }
}

#[inline]
fn input_chars_eq_ci(a: RegChar, b: RegChar, ignore_case: bool) -> bool {
    match (a, b) {
        (RegChar::Scalar(x), RegChar::Scalar(y)) => chars_eq_ci(x, y, ignore_case),
        (RegChar::Surrogate(x), RegChar::Surrogate(y)) => x == y,
        _ => false,
    }
}

fn char_in_range(ch: char, start: char, end: char, ignore_case: bool) -> bool {
    if ch >= start && ch <= end {
        return true;
    }
    if !ignore_case {
        return false;
    }
    let ch_lower = ch.to_lowercase().next().unwrap_or(ch);
    let start_lower = start.to_lowercase().next().unwrap_or(start);
    let end_lower = end.to_lowercase().next().unwrap_or(end);
    ch_lower >= start_lower && ch_lower <= end_lower
}

fn class_matches(set: &ClassSet, ch: RegChar, ignore_case: bool) -> bool {
    match set {
        ClassSet::Empty => false,
        ClassSet::Single(c) => reg_char_matches_char(ch, *c, ignore_case),
        ClassSet::Range(a, b) => ch
            .as_char()
            .is_some_and(|scalar| char_in_range(scalar, *a, *b, ignore_case)),
        ClassSet::CodeUnit(unit) => match ch {
            RegChar::Surrogate(u) => u == *unit,
            RegChar::Scalar(c) => c as u32 == *unit as u32,
        },
        ClassSet::CodeUnitRange(start, end) => match ch {
            RegChar::Surrogate(u) => *start <= u && u <= *end,
            RegChar::Scalar(c) => {
                let unit = c as u32;
                unit <= 0xFFFF && *start <= unit as u16 && unit as u16 <= *end
            }
        },
        ClassSet::Digit => ch.as_char().is_some_and(|c| c.is_ascii_digit()),
        ClassSet::NotDigit => !ch.as_char().is_some_and(|c| c.is_ascii_digit()),
        ClassSet::Word => is_word_char(ch),
        ClassSet::NotWord => !is_word_char(ch),
        ClassSet::Space => ch.as_char().is_some_and(|c| c.is_whitespace()),
        ClassSet::NotSpace => !ch.as_char().is_some_and(|c| c.is_whitespace()),
        ClassSet::Property { table, negated } => {
            crate::unicode_props::table_contains(table, ch.code_point()) != *negated
        }
        ClassSet::Union(sets) => sets.iter().any(|s| class_matches(s, ch, ignore_case)),
        ClassSet::Intersection(sets) => sets.iter().all(|s| class_matches(s, ch, ignore_case)),
        ClassSet::Difference(a, b) => {
            class_matches(a, ch, ignore_case) && !class_matches(b, ch, ignore_case)
        }
        ClassSet::Negated(inner) => !class_matches(inner, ch, ignore_case),
    }
}

fn unit_offset(chars: &[(usize, RegChar)], idx: usize) -> usize {
    if let Some(&(unit, _)) = chars.get(idx) {
        unit
    } else {
        chars.last().map_or(0, |&(unit, ch)| unit + ch.len_utf16())
    }
}

fn unit_to_char_index(chars: &[(usize, RegChar)], unit: usize) -> Option<usize> {
    for (idx, &(start, _)) in chars.iter().enumerate() {
        if start == unit {
            return Some(idx);
        }
        if start > unit {
            return None;
        }
    }
    if unit == unit_offset(chars, chars.len()) {
        Some(chars.len())
    } else {
        None
    }
}

fn u16_to_char_index(
    chars: &[(usize, RegChar)],
    total_units: usize,
    start_u16: usize,
) -> Option<usize> {
    if start_u16 > total_units {
        return None;
    }
    if start_u16 == total_units {
        return Some(chars.len());
    }
    unit_to_char_index(chars, start_u16)
}

fn unit_to_byte_offset(input: &str, target_unit: usize) -> usize {
    let mut units = 0usize;
    for (byte, ch) in input.char_indices() {
        if units == target_unit {
            return byte;
        }
        let next = units + ch.len_utf16();
        if target_unit < next {
            return byte;
        }
        units = next;
    }
    input.len()
}

#[derive(Clone, Debug)]
struct ClassExpr {
    set: ClassSet,
    strings: Vec<Vec<char>>,
}

impl ClassExpr {
    fn empty() -> Self {
        Self {
            set: ClassSet::Empty,
            strings: Vec::new(),
        }
    }

    fn from_set(set: ClassSet) -> Self {
        Self {
            set,
            strings: Vec::new(),
        }
    }

    fn union(mut self, other: Self) -> Self {
        self.set = union_sets(std::mem::replace(&mut self.set, ClassSet::Empty), other.set);
        self.strings.extend(other.strings);
        self
    }

    fn intersect(self, other: Self, ignore_case: bool) -> Result<Self, String> {
        let set = ClassSet::Intersection(vec![class_expr_chars(&self), class_expr_chars(&other)]);
        let mut strings: Vec<Vec<char>> = Vec::new();
        for candidate in self.strings.iter().chain(other.strings.iter()) {
            if string_matches_class_expr(&self, candidate, ignore_case)
                && string_matches_class_expr(&other, candidate, ignore_case)
                && !strings
                    .iter()
                    .any(|existing| string_eq_ci(existing, candidate, ignore_case))
            {
                strings.push(candidate.clone());
            }
        }
        Ok(Self { set, strings })
    }

    fn difference(self, other: Self, ignore_case: bool) -> Result<Self, String> {
        let set = ClassSet::Difference(
            Box::new(class_expr_chars(&self)),
            Box::new(class_expr_chars(&other)),
        );
        let strings = self
            .strings
            .into_iter()
            .filter(|s| !string_matches_class_expr(&other, s, ignore_case))
            .collect();
        Ok(Self { set, strings })
    }

    fn negate(mut self) -> Result<Self, String> {
        if !self.strings.is_empty() {
            return Err("negated character class cannot contain string disjunctions".into());
        }
        self.set = ClassSet::Negated(Box::new(self.set));
        Ok(self)
    }
}

fn class_expr_chars(expr: &ClassExpr) -> ClassSet {
    let mut sets = vec![expr.set.clone()];
    for s in &expr.strings {
        if s.len() == 1 {
            sets.push(ClassSet::Single(s[0]));
        }
    }
    match sets.len() {
        1 => sets.pop().unwrap(),
        _ => ClassSet::Union(sets),
    }
}

fn string_eq_ci(a: &[char], b: &[char], ignore_case: bool) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(&x, &y)| chars_eq_ci(x, y, ignore_case))
}

fn string_matches_class_expr(expr: &ClassExpr, s: &[char], ignore_case: bool) -> bool {
    if s.len() == 1 && class_matches(&expr.set, RegChar::Scalar(s[0]), ignore_case) {
        return true;
    }
    expr.strings.iter().any(|t| string_eq_ci(t, s, ignore_case))
}

fn normalize_class_set(set: ClassSet, unicode: bool) -> ClassSet {
    if unicode {
        return set;
    }
    match set {
        ClassSet::Single(c) if c.len_utf16() == 2 => {
            let mut units = [0u16; 2];
            c.encode_utf16(&mut units);
            ClassSet::Union(vec![
                ClassSet::CodeUnit(units[0]),
                ClassSet::CodeUnit(units[1]),
            ])
        }
        ClassSet::Union(sets) => ClassSet::Union(
            sets.into_iter()
                .map(|s| normalize_class_set(s, false))
                .collect(),
        ),
        ClassSet::Intersection(sets) => ClassSet::Intersection(
            sets.into_iter()
                .map(|s| normalize_class_set(s, false))
                .collect(),
        ),
        ClassSet::Difference(a, b) => ClassSet::Difference(
            Box::new(normalize_class_set(*a, false)),
            Box::new(normalize_class_set(*b, false)),
        ),
        ClassSet::Negated(inner) => ClassSet::Negated(Box::new(normalize_class_set(*inner, false))),
        other => other,
    }
}

fn union_sets(a: ClassSet, b: ClassSet) -> ClassSet {
    match (a, b) {
        (ClassSet::Empty, other) | (other, ClassSet::Empty) => other,
        (ClassSet::Union(mut sets), other) => {
            sets.push(other);
            ClassSet::Union(sets)
        }
        (other, ClassSet::Union(mut sets)) => {
            let mut combined = Vec::with_capacity(sets.len() + 1);
            combined.push(other);
            combined.append(&mut sets);
            ClassSet::Union(combined)
        }
        (a, b) => ClassSet::Union(vec![a, b]),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum PatChar {
    Scalar(char),
    Unit(u16),
}

fn pat_char_set(ch: PatChar) -> ClassSet {
    match ch {
        PatChar::Scalar(c) => ClassSet::Single(c),
        PatChar::Unit(unit) => ClassSet::CodeUnit(unit),
    }
}

fn pat_char_unit(ch: PatChar) -> Option<u16> {
    match ch {
        PatChar::Unit(unit) => Some(unit),
        PatChar::Scalar(c) if c.len_utf16() == 1 => Some(c as u32 as u16),
        PatChar::Scalar(_) => None,
    }
}

fn pat_range_set(start: PatChar, end: PatChar) -> Result<ClassSet, String> {
    match (start, end) {
        (PatChar::Scalar(a), PatChar::Scalar(b)) => {
            if a > b {
                return Err("range out of order in character class".into());
            }
            Ok(ClassSet::Range(a, b))
        }
        _ => {
            let a = pat_char_unit(start)
                .ok_or_else(|| "invalid range endpoint in character class".to_string())?;
            let b = pat_char_unit(end)
                .ok_or_else(|| "invalid range endpoint in character class".to_string())?;
            if a > b {
                return Err("range out of order in character class".into());
            }
            Ok(ClassSet::CodeUnitRange(a, b))
        }
    }
}

enum ClassAtom {
    Char(PatChar),
    Set(ClassExpr),
}

struct RegCompiler {
    chars: Vec<char>,
    pos: usize,
    ignore_case: bool,
    dot_all: bool,
    unicode: bool,
    unicode_sets: bool,
    next_group: usize,
    named_groups: Vec<(String, usize)>,
    has_backtrack: bool,
}

impl RegCompiler {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn parse_alt(&mut self) -> Result<RegNode, String> {
        let mut branches = vec![self.parse_concat()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_concat()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap())
        } else {
            Ok(RegNode::Alt(branches))
        }
    }

    fn parse_concat(&mut self) -> Result<RegNode, String> {
        let mut items = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == '|' || ch == ')' {
                break;
            }
            let atom = self.parse_atom()?;
            let node = self.apply_quantifier(atom)?;
            items.push(node);
        }
        match items.len() {
            0 => Ok(RegNode::Empty),
            1 => Ok(items.pop().unwrap()),
            _ => Ok(RegNode::Seq(items)),
        }
    }

    fn parse_atom(&mut self) -> Result<RegNode, String> {
        let ch = self
            .peek()
            .ok_or_else(|| "unexpected end of regex".to_string())?;
        let node = match ch {
            '^' => {
                self.pos += 1;
                RegNode::Inst(RegInst::AssertStart)
            }
            '$' => {
                self.pos += 1;
                RegNode::Inst(RegInst::AssertEnd)
            }
            '.' => {
                self.pos += 1;
                RegNode::Inst(RegInst::Any {
                    dot_all: self.dot_all,
                })
            }
            '[' => {
                self.pos += 1;
                self.parse_class()?
            }
            '(' => return self.parse_group(),
            '\\' => {
                self.pos += 1;
                self.parse_escape()?
            }
            '*' | '+' | '?' => {
                return Err(format!("nothing to repeat before '{ch}'"));
            }
            other => {
                self.pos += 1;
                self.char_node(other)
            }
        };
        Ok(node)
    }

    fn parse_group(&mut self) -> Result<RegNode, String> {
        self.pos += 1; // '('
        if self.peek() == Some('?') {
            match self.chars.get(self.pos + 1).copied() {
                Some('=') | Some('!') => {
                    let negated = self.chars[self.pos + 1] == '!';
                    self.pos += 2;
                    return self.parse_lookaround(false, negated);
                }
                Some('<') => match self.chars.get(self.pos + 2).copied() {
                    Some('=') => {
                        self.pos += 3;
                        return self.parse_lookaround(true, false);
                    }
                    Some('!') => {
                        self.pos += 3;
                        return self.parse_lookaround(true, true);
                    }
                    Some(_) => {
                        self.pos += 2; // '?<'
                        let name = self.parse_group_name()?;
                        let idx = self.alloc_group(Some(name))?;
                        let inner = self.parse_alt()?;
                        if self.peek() != Some(')') {
                            return Err("unterminated '(' in regular expression".into());
                        }
                        self.pos += 1;
                        return Ok(RegNode::Group {
                            group_idx: Some(idx),
                            node: Box::new(inner),
                        });
                    }
                    None => return Err("unterminated '(' in regular expression".into()),
                },
                Some(':') => {
                    self.pos += 2;
                    let inner = self.parse_alt()?;
                    if self.peek() != Some(')') {
                        return Err("unterminated '(' in regular expression".into());
                    }
                    self.pos += 1;
                    return Ok(RegNode::Group {
                        group_idx: None,
                        node: Box::new(inner),
                    });
                }
                Some(other) => return Err(format!("invalid group syntax '(?{other}'")),
                None => return Err("unterminated '(' in regular expression".into()),
            }
        }
        let idx = self.alloc_group(None)?;
        let inner = self.parse_alt()?;
        if self.peek() != Some(')') {
            return Err("unterminated '(' in regular expression".into());
        }
        self.pos += 1;
        Ok(RegNode::Group {
            group_idx: Some(idx),
            node: Box::new(inner),
        })
    }

    fn parse_lookaround(&mut self, behind: bool, negated: bool) -> Result<RegNode, String> {
        let group_start = self.next_group;
        let inner = self.parse_alt()?;
        let group_end = self.next_group;
        if self.peek() != Some(')') {
            return Err("unterminated '(' in regular expression".into());
        }
        self.pos += 1;
        if behind {
            self.has_backtrack = true;
        }
        Ok(RegNode::Lookaround {
            behind,
            negated,
            node: Box::new(inner),
            group_start,
            group_end,
        })
    }

    fn alloc_group(&mut self, name: Option<String>) -> Result<usize, String> {
        let idx = self.next_group;
        self.next_group += 1;
        if let Some(name) = name {
            if self.named_groups.iter().any(|(n, _)| n == &name) {
                return Err(format!("duplicate capture group name '{name}'"));
            }
            self.named_groups.push((name, idx));
        }
        Ok(idx)
    }

    fn parse_group_name(&mut self) -> Result<String, String> {
        let mut name = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err("unterminated capture group name".into());
            };
            self.pos += 1;
            if c == '>' {
                break;
            }
            name.push(c);
        }
        validate_group_name(&name)?;
        Ok(name)
    }

    fn parse_escape(&mut self) -> Result<RegNode, String> {
        let esc = self
            .peek()
            .ok_or_else(|| "trailing backslash in regex".to_string())?;
        self.pos += 1;
        let node = match esc {
            'd' => class_inst(ClassSet::Digit),
            'D' => class_inst(ClassSet::NotDigit),
            'w' => class_inst(ClassSet::Word),
            'W' => class_inst(ClassSet::NotWord),
            's' => class_inst(ClassSet::Space),
            'S' => class_inst(ClassSet::NotSpace),
            'b' => RegNode::Inst(RegInst::WordBoundary { negated: false }),
            'B' => RegNode::Inst(RegInst::WordBoundary { negated: true }),
            'n' => self.char_node('\n'),
            'r' => self.char_node('\r'),
            't' => self.char_node('\t'),
            'f' => self.char_node('\u{000C}'),
            'v' => self.char_node('\u{000B}'),
            'x' => match self.parse_hex_escape(2) {
                Some(ch) => self.char_node(ch),
                None if self.unicode || self.unicode_sets => {
                    return Err("invalid hexadecimal escape".into());
                }
                None => self.char_node('x'),
            },
            'u' => {
                let ch = self.parse_unicode_escape(self.unicode || self.unicode_sets)?;
                self.pat_char_node(ch)
            }
            'p' | 'P' if self.unicode || self.unicode_sets => {
                let table = self.parse_property()?;
                RegNode::Inst(RegInst::Class {
                    set: ClassSet::Property {
                        table,
                        negated: esc == 'P',
                    },
                })
            }
            '1'..='9' => {
                let mut group = esc.to_digit(10).unwrap() as usize;
                while let Some(c) = self.peek() {
                    let Some(d) = c.to_digit(10) else { break };
                    group = group.saturating_mul(10).saturating_add(d as usize);
                    self.pos += 1;
                }
                self.has_backtrack = true;
                RegNode::Backref(group)
            }
            'k' if self.peek() == Some('<') => {
                self.pos += 1;
                let name = self.parse_group_name()?;
                self.has_backtrack = true;
                RegNode::NamedBackref(name)
            }
            'q' if self.unicode_sets => {
                return Err("string literals are not supported in unicodeSets mode".into());
            }
            other => self.char_node(other),
        };
        Ok(node)
    }

    fn parse_property(&mut self) -> Result<&'static [(u32, u32)], String> {
        if self.peek() != Some('{') {
            return Err("invalid Unicode property escape".into());
        }
        self.pos += 1;
        let mut name = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err("unterminated Unicode property escape".into());
            };
            self.pos += 1;
            if c == '}' {
                break;
            }
            name.push(c);
        }
        crate::unicode_props::lookup_property(&name)
            .ok_or_else(|| format!("invalid Unicode property escape '{name}'"))
    }

    fn pat_char_node(&self, ch: PatChar) -> RegNode {
        match ch {
            PatChar::Scalar(c) => self.char_node(c),
            PatChar::Unit(unit) => class_inst(ClassSet::CodeUnit(unit)),
        }
    }

    fn char_node(&self, c: char) -> RegNode {
        if !self.unicode && !self.unicode_sets && c.len_utf16() == 2 {
            let mut units = [0u16; 2];
            c.encode_utf16(&mut units);
            return RegNode::Seq(vec![
                class_inst(ClassSet::CodeUnit(units[0])),
                class_inst(ClassSet::CodeUnit(units[1])),
            ]);
        }
        if self.ignore_case {
            RegNode::Inst(RegInst::CharCI(c))
        } else {
            RegNode::Inst(RegInst::Char(c))
        }
    }

    fn parse_class(&mut self) -> Result<RegNode, String> {
        let expr = self.parse_class_after_open()?;
        Ok(self.class_expr_to_node(expr))
    }

    fn parse_class_after_open(&mut self) -> Result<ClassExpr, String> {
        let negated = if self.peek() == Some('^') {
            self.pos += 1;
            true
        } else {
            false
        };
        let expr = if self.unicode_sets {
            self.parse_class_v_union()?
        } else {
            self.parse_class_classic()?
        };
        if self.peek() != Some(']') {
            return Err("unterminated '[' in regular expression".into());
        }
        self.pos += 1;
        if negated {
            expr.negate()
        } else {
            Ok(expr)
        }
    }

    fn class_expr_to_node(&self, expr: ClassExpr) -> RegNode {
        let mut branches = Vec::new();
        let set = normalize_class_set(expr.set, self.unicode || self.unicode_sets);
        if !matches!(set, ClassSet::Empty) {
            branches.push(RegNode::Inst(RegInst::Class { set }));
        }
        for alt in expr.strings {
            let mut seq = Vec::with_capacity(alt.len());
            for ch in alt {
                seq.push(self.char_node(ch));
            }
            let node = match seq.len() {
                0 => RegNode::Empty,
                1 => seq.pop().unwrap(),
                _ => RegNode::Seq(seq),
            };
            branches.push(node);
        }
        match branches.len() {
            0 => RegNode::Inst(RegInst::Class {
                set: ClassSet::Empty,
            }),
            1 => branches.pop().unwrap(),
            _ => RegNode::Alt(branches),
        }
    }

    fn parse_class_classic(&mut self) -> Result<ClassExpr, String> {
        let mut items: Vec<ClassSet> = Vec::new();
        while let Some(c) = self.peek() {
            if c == ']' {
                break;
            }
            let first = self.parse_class_atom_classic(&mut items)?;
            if let Some(a) = first {
                if self.peek() == Some('-') && self.chars.get(self.pos + 1) != Some(&']') {
                    self.pos += 1;
                    let mut dummy = Vec::new();
                    if let Some(b) = self.parse_class_atom_classic(&mut dummy)? {
                        items.push(pat_range_set(a, b)?);
                    } else {
                        items.push(pat_char_set(a));
                        items.push(ClassSet::Single('-'));
                        items.extend(dummy);
                    }
                } else {
                    items.push(pat_char_set(a));
                }
            }
        }
        let set = match items.len() {
            0 => ClassSet::Empty,
            1 => items.pop().unwrap(),
            _ => ClassSet::Union(items),
        };
        Ok(ClassExpr {
            set,
            strings: Vec::new(),
        })
    }

    fn parse_class_atom_classic(
        &mut self,
        items: &mut Vec<ClassSet>,
    ) -> Result<Option<PatChar>, String> {
        let c = self
            .peek()
            .ok_or_else(|| "unterminated character class".to_string())?;
        self.pos += 1;
        if c == '\\' {
            let esc = self
                .peek()
                .ok_or_else(|| "trailing backslash in character class".to_string())?;
            self.pos += 1;
            match esc {
                'd' => {
                    items.push(ClassSet::Digit);
                    Ok(None)
                }
                'D' => {
                    items.push(ClassSet::NotDigit);
                    Ok(None)
                }
                'w' => {
                    items.push(ClassSet::Word);
                    Ok(None)
                }
                'W' => {
                    items.push(ClassSet::NotWord);
                    Ok(None)
                }
                's' => {
                    items.push(ClassSet::Space);
                    Ok(None)
                }
                'S' => {
                    items.push(ClassSet::NotSpace);
                    Ok(None)
                }
                'p' | 'P' if self.unicode || self.unicode_sets => {
                    let table = self.parse_property()?;
                    items.push(ClassSet::Property {
                        table,
                        negated: esc == 'P',
                    });
                    Ok(None)
                }
                'b' => Ok(Some(PatChar::Scalar('\u{0008}'))),
                'n' => Ok(Some(PatChar::Scalar('\n'))),
                'r' => Ok(Some(PatChar::Scalar('\r'))),
                't' => Ok(Some(PatChar::Scalar('\t'))),
                'f' => Ok(Some(PatChar::Scalar('\u{000C}'))),
                'v' => Ok(Some(PatChar::Scalar('\u{000B}'))),
                'x' => match self.parse_hex_escape(2) {
                    Some(ch) => Ok(Some(PatChar::Scalar(ch))),
                    None if self.unicode || self.unicode_sets => {
                        Err("invalid hexadecimal escape".into())
                    }
                    None => Ok(Some(PatChar::Scalar('x'))),
                },
                'u' => {
                    let ch = self.parse_unicode_escape(self.unicode || self.unicode_sets)?;
                    Ok(Some(ch))
                }
                other => Ok(Some(PatChar::Scalar(other))),
            }
        } else {
            Ok(Some(PatChar::Scalar(c)))
        }
    }

    fn parse_class_v_union(&mut self) -> Result<ClassExpr, String> {
        let mut result = ClassExpr::empty();
        while let Some(c) = self.peek() {
            if c == ']' {
                break;
            }
            if (c == '&' && self.chars.get(self.pos + 1) == Some(&'&'))
                || (c == '-' && self.chars.get(self.pos + 1) == Some(&'-'))
            {
                return Err("invalid character class set operation".into());
            }
            let (mut term, mut is_range) = self.parse_v_class_operand()?;
            let mut op_kind: Option<u8> = None;
            loop {
                if self.peek() == Some('&') && self.chars.get(self.pos + 1) == Some(&'&') {
                    if is_range || op_kind == Some(2) {
                        return Err("invalid character class set operation".into());
                    }
                    op_kind = Some(1);
                    self.pos += 2;
                    let (rhs, rhs_is_range) = self.parse_v_class_operand()?;
                    if rhs_is_range {
                        return Err("invalid character class set operation".into());
                    }
                    term = term.intersect(rhs, self.ignore_case)?;
                    is_range = false;
                } else if self.peek() == Some('-') && self.chars.get(self.pos + 1) == Some(&'-') {
                    if is_range || op_kind == Some(1) {
                        return Err("invalid character class set operation".into());
                    }
                    op_kind = Some(2);
                    self.pos += 2;
                    let (rhs, rhs_is_range) = self.parse_v_class_operand()?;
                    if rhs_is_range {
                        return Err("invalid character class set operation".into());
                    }
                    term = term.difference(rhs, self.ignore_case)?;
                    is_range = false;
                } else {
                    break;
                }
            }
            result = result.union(term);
        }
        Ok(result)
    }

    fn parse_v_class_operand(&mut self) -> Result<(ClassExpr, bool), String> {
        if self.peek() == Some('[') {
            self.pos += 1;
            return Ok((self.parse_class_after_open()?, false));
        }
        let atom = self.parse_v_class_atom()?;
        match atom {
            ClassAtom::Set(expr) => Ok((expr, false)),
            ClassAtom::Char(a) => {
                if self.peek() == Some('-')
                    && self.chars.get(self.pos + 1) != Some(&'-')
                    && self.chars.get(self.pos + 1) != Some(&']')
                {
                    self.pos += 1;
                    match self.parse_v_class_atom()? {
                        ClassAtom::Char(b) => Ok((ClassExpr::from_set(pat_range_set(a, b)?), true)),
                        ClassAtom::Set(_) => {
                            Err("invalid range endpoint in character class".into())
                        }
                    }
                } else {
                    Ok((ClassExpr::from_set(pat_char_set(a)), false))
                }
            }
        }
    }

    fn parse_v_class_atom(&mut self) -> Result<ClassAtom, String> {
        let c = self
            .peek()
            .ok_or_else(|| "unterminated character class".to_string())?;
        if c == '\\' {
            self.pos += 1;
            let esc = self
                .peek()
                .ok_or_else(|| "trailing backslash in character class".to_string())?;
            self.pos += 1;
            match esc {
                'q' => {
                    if self.peek() != Some('{') {
                        return Err("invalid string disjunction".into());
                    }
                    self.pos += 1;
                    let strings = self.parse_q_strings()?;
                    Ok(ClassAtom::Set(ClassExpr {
                        set: ClassSet::Empty,
                        strings,
                    }))
                }
                'p' | 'P' => {
                    let table = self.parse_property()?;
                    Ok(ClassAtom::Set(ClassExpr::from_set(ClassSet::Property {
                        table,
                        negated: esc == 'P',
                    })))
                }
                'd' => Ok(ClassAtom::Set(ClassExpr::from_set(ClassSet::Digit))),
                'D' => Ok(ClassAtom::Set(ClassExpr::from_set(ClassSet::NotDigit))),
                'w' => Ok(ClassAtom::Set(ClassExpr::from_set(ClassSet::Word))),
                'W' => Ok(ClassAtom::Set(ClassExpr::from_set(ClassSet::NotWord))),
                's' => Ok(ClassAtom::Set(ClassExpr::from_set(ClassSet::Space))),
                'S' => Ok(ClassAtom::Set(ClassExpr::from_set(ClassSet::NotSpace))),
                'b' => Ok(ClassAtom::Char(PatChar::Scalar('\u{0008}'))),
                'n' => Ok(ClassAtom::Char(PatChar::Scalar('\n'))),
                'r' => Ok(ClassAtom::Char(PatChar::Scalar('\r'))),
                't' => Ok(ClassAtom::Char(PatChar::Scalar('\t'))),
                'f' => Ok(ClassAtom::Char(PatChar::Scalar('\u{000C}'))),
                'v' => Ok(ClassAtom::Char(PatChar::Scalar('\u{000B}'))),
                'x' => match self.parse_hex_escape(2) {
                    Some(ch) => Ok(ClassAtom::Char(PatChar::Scalar(ch))),
                    None => Err("invalid hexadecimal escape".into()),
                },
                'u' => {
                    let ch = self.parse_unicode_escape(true)?;
                    Ok(ClassAtom::Char(ch))
                }
                other => Ok(ClassAtom::Char(PatChar::Scalar(other))),
            }
        } else {
            if (c == '&' && self.chars.get(self.pos + 1) == Some(&'&'))
                || (c == '-' && self.chars.get(self.pos + 1) == Some(&'-'))
            {
                return Err("invalid character class set operation".into());
            }
            if matches!(
                c,
                '!' | '#'
                    | '$'
                    | '%'
                    | '*'
                    | '+'
                    | ','
                    | '.'
                    | ':'
                    | ';'
                    | '<'
                    | '='
                    | '>'
                    | '?'
                    | '@'
                    | '^'
                    | '`'
                    | '~'
            ) && self.chars.get(self.pos + 1) == Some(&c)
            {
                return Err("invalid character class set operation".into());
            }
            self.pos += 1;
            Ok(ClassAtom::Char(PatChar::Scalar(c)))
        }
    }

    fn parse_q_strings(&mut self) -> Result<Vec<Vec<char>>, String> {
        let mut alts = Vec::new();
        let mut cur = Vec::new();
        loop {
            let Some(c) = self.peek() else {
                return Err("unterminated string disjunction".into());
            };
            if c == '}' {
                self.pos += 1;
                alts.push(cur);
                break;
            }
            if c == '|' {
                self.pos += 1;
                alts.push(std::mem::take(&mut cur));
                continue;
            }
            cur.push(self.parse_q_char()?);
        }
        Ok(alts)
    }

    fn parse_q_char(&mut self) -> Result<char, String> {
        let c = self
            .peek()
            .ok_or_else(|| "unterminated string disjunction".to_string())?;
        self.pos += 1;
        if c != '\\' {
            return Ok(c);
        }
        let esc = self
            .peek()
            .ok_or_else(|| "trailing backslash in string disjunction".to_string())?;
        self.pos += 1;
        match esc {
            'b' => Ok('\u{0008}'),
            'n' => Ok('\n'),
            'r' => Ok('\r'),
            't' => Ok('\t'),
            'f' => Ok('\u{000C}'),
            'v' => Ok('\u{000B}'),
            'x' => match self.parse_hex_escape(2) {
                Some(ch) => Ok(ch),
                None => Err("invalid hexadecimal escape".into()),
            },
            'u' => match self.parse_unicode_escape(true)? {
                PatChar::Scalar(ch) => Ok(ch),
                PatChar::Unit(_) => Err("invalid escape in string disjunction".into()),
            },
            'q' | 'p' | 'P' | 'd' | 'D' | 'w' | 'W' | 's' | 'S' => {
                Err("invalid escape in string disjunction".into())
            }
            other => Ok(other),
        }
    }

    fn parse_hex_escape(&mut self, digits: usize) -> Option<char> {
        let saved = self.pos;
        let mut val = 0u32;
        for _ in 0..digits {
            let Some(d) = self.peek().and_then(|c| c.to_digit(16)) else {
                self.pos = saved;
                return None;
            };
            val = (val << 4) | d;
            self.pos += 1;
        }
        match char::from_u32(val) {
            Some(ch) => Some(ch),
            None => {
                self.pos = saved;
                None
            }
        }
    }

    fn parse_unicode_escape(&mut self, unicode_mode: bool) -> Result<PatChar, String> {
        let saved = self.pos;
        if self.peek() == Some('{') {
            if !unicode_mode {
                return Ok(PatChar::Scalar('u'));
            }
            self.pos += 1;
            let mut val = 0u64;
            let mut count = 0usize;
            loop {
                let Some(c) = self.peek() else {
                    return Err("unterminated Unicode escape".into());
                };
                if c == '}' {
                    self.pos += 1;
                    break;
                }
                let Some(d) = c.to_digit(16) else {
                    return Err("invalid Unicode escape".into());
                };
                val = val * 16 + d as u64;
                if val > 0x10_FFFF {
                    return Err("Unicode code point out of range".into());
                }
                count += 1;
                self.pos += 1;
            }
            if count == 0 {
                return Err("invalid Unicode escape".into());
            }
            if (0xD800..=0xDFFF).contains(&val) {
                return Err("invalid Unicode escape".into());
            }
            return char::from_u32(val as u32)
                .map(PatChar::Scalar)
                .ok_or_else(|| "invalid Unicode escape".into());
        }
        let mut val = 0u32;
        for _ in 0..4 {
            let Some(d) = self.peek().and_then(|c| c.to_digit(16)) else {
                if unicode_mode {
                    return Err("invalid Unicode escape".into());
                }
                self.pos = saved;
                return Ok(PatChar::Scalar('u'));
            };
            val = (val << 4) | d;
            self.pos += 1;
        }
        if (0xD800..=0xDBFF).contains(&val)
            && self.peek() == Some('\\')
            && self.chars.get(self.pos + 1) == Some(&'u')
        {
            let saved_pair = self.pos;
            self.pos += 2;
            let mut low = 0u32;
            let mut ok = true;
            for _ in 0..4 {
                match self.peek().and_then(|c| c.to_digit(16)) {
                    Some(d) => {
                        low = (low << 4) | d;
                        self.pos += 1;
                    }
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && (0xDC00..=0xDFFF).contains(&low) {
                let cp = 0x10000 + ((val - 0xD800) << 10) + (low - 0xDC00);
                if let Some(ch) = char::from_u32(cp) {
                    return Ok(PatChar::Scalar(ch));
                }
            }
            self.pos = saved_pair;
        }
        if (0xD800..=0xDFFF).contains(&val) {
            return Ok(PatChar::Unit(val as u16));
        }
        char::from_u32(val)
            .map(PatChar::Scalar)
            .ok_or_else(|| "invalid Unicode escape".into())
    }

    fn apply_quantifier(&mut self, atom: RegNode) -> Result<RegNode, String> {
        let Some(q) = self.peek() else {
            return Ok(atom);
        };
        let (min, max) = match q {
            '*' => {
                self.pos += 1;
                (0, None)
            }
            '+' => {
                self.pos += 1;
                (1, None)
            }
            '?' => {
                self.pos += 1;
                (0, Some(1))
            }
            '{' => {
                let saved = self.pos;
                if let Some((mn, mx)) = self.try_parse_brace_quant() {
                    (mn, mx)
                } else {
                    self.pos = saved;
                    return Ok(atom);
                }
            }
            _ => return Ok(atom),
        };
        if min > MAX_QUANTIFIER {
            return Err("invalid quantifier range".into());
        }
        if let Some(mx) = max {
            if mx < min || mx > MAX_QUANTIFIER {
                return Err("invalid quantifier range".into());
            }
        }
        let lazy = if self.peek() == Some('?') {
            self.pos += 1;
            true
        } else {
            false
        };
        Ok(RegNode::Repeat {
            node: Box::new(atom),
            min,
            max,
            lazy,
        })
    }

    fn try_parse_brace_quant(&mut self) -> Option<(usize, Option<usize>)> {
        self.pos += 1; // '{'
        let min = self.parse_uint()?;
        if self.peek() == Some('}') {
            self.pos += 1;
            return Some((min, Some(min)));
        }
        if self.peek() == Some(',') {
            self.pos += 1;
            if self.peek() == Some('}') {
                self.pos += 1;
                return Some((min, None));
            }
            let max = self.parse_uint()?;
            if self.peek() == Some('}') {
                self.pos += 1;
                return Some((min, Some(max)));
            }
        }
        None
    }

    fn parse_uint(&mut self) -> Option<usize> {
        let start = self.pos;
        while matches!(self.peek(), Some('0'..='9')) {
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        let s: String = self.chars[start..self.pos].iter().collect();
        s.parse::<usize>().ok()
    }
}

fn class_inst(set: ClassSet) -> RegNode {
    RegNode::Inst(RegInst::Class { set })
}

fn validate_group_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err("empty capture group name".into());
    };
    if !(first == '$' || first == '_' || first.is_alphabetic()) {
        return Err(format!("invalid capture group name '{name}'"));
    }
    for c in chars {
        if !(c == '$' || c == '_' || c.is_alphanumeric() || c == '\u{200C}' || c == '\u{200D}') {
            return Err(format!("invalid capture group name '{name}'"));
        }
    }
    Ok(())
}
