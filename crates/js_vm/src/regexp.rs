/// Zero-dependency regular expression engine.
///
/// Ordinary patterns run on a Thompson NFA / PikeVM in O(pattern_len * input_len)
/// worst-case time (ReDoS-resistant). Patterns using backreferences or
/// lookbehind use a bounded backtracking engine guarded by a step limit.
#[derive(Clone, Debug)]
pub enum CharClassItem {
    Single(char),
    Range(char, char),
    Digit,
    NotDigit,
    Word,
    NotWord,
    Space,
    NotSpace,
    Property {
        prop: UnicodeProperty,
        negated: bool,
    },
}

/// Small built-in subset of Unicode properties for `\p{...}` / `\P{...}`.
/// Unsupported property names are rejected with a SyntaxError rather than
/// silently approximating the full Unicode database.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnicodeProperty {
    Letter,
    UppercaseLetter,
    LowercaseLetter,
    Number,
    DecimalNumber,
    Separator,
    WhiteSpace,
    Ascii,
    Latin,
    Greek,
    Cyrillic,
}

#[derive(Clone, Debug)]
pub enum RegInst {
    Char(char),
    CharCI(char),
    Any {
        dot_all: bool,
    },
    Class {
        items: Vec<CharClassItem>,
        negated: bool,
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
    pub fn exec(
        &self,
        input: &str,
        start_u16: usize,
    ) -> Result<Option<CaptureGroups>, RegExpExecError> {
        let mut never_interrupt = || false;
        self.exec_with_tick(input, start_u16, &mut never_interrupt)
    }

    /// Like `exec`, but polls `tick` periodically (roughly every 4096 VM
    /// steps); returning `true` from `tick` aborts with `Interrupted`.
    pub(crate) fn exec_with_tick(
        &self,
        input: &str,
        start_u16: usize,
        tick: &mut dyn FnMut() -> bool,
    ) -> Result<Option<CaptureGroups>, RegExpExecError> {
        let chars: Vec<(usize, char)> = input.char_indices().collect();
        let Some(start_idx) = u16_to_char_index(&chars, start_u16, self.unicode) else {
            return Ok(None);
        };
        let saves = if self.needs_backtrack {
            self.exec_backtrack(input, &chars, start_idx, tick)?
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
        chars: &[(usize, char)],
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
                        if ch_opt == Some(*c) {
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
                            if chars_eq_ci(*c, ch, true) {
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
                    RegInst::Class { items, negated } => {
                        if let Some(ch) = ch_opt {
                            if class_matches(items, ch, self.ignore_case) != *negated {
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
        chars: &[(usize, char)],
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
                        if ch_opt == Some(*c) {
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
                            if chars_eq_ci(*c, ch, true) {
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
                    RegInst::Class { items, negated } => {
                        if let Some(ch) = ch_opt {
                            if class_matches(items, ch, self.ignore_case) != *negated {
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
        chars: &[(usize, char)],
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
        let byte_pos = byte_offset(chars, idx);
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
        input: &str,
        chars: &[(usize, char)],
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
                self.bt_match(input, chars, start, saves, None, None, &mut steps)?
            {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn bt_match(
        &self,
        input: &str,
        chars: &[(usize, char)],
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
                        && chars.get(idx).map(|&(_, ch)| ch) == Some(*c)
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
                        if chars_eq_ci(*c, ch, true) {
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
                RegInst::Class { items, negated } => {
                    if max_end.is_some_and(|m| idx >= m) {
                        backtrack!();
                    }
                    if let Some(&(_, ch)) = chars.get(idx) {
                        if class_matches(items, ch, self.ignore_case) != *negated {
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
                        saves[*slot] = Some(byte_offset(chars, idx));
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
                    if bs > be || be > input.len() {
                        backtrack!();
                    }
                    let Some(captured) = input.get(bs..be) else {
                        backtrack!();
                    };
                    let count = captured.chars().count();
                    let consume_limit = max_end.unwrap_or(chars.len());
                    if idx + count > consume_limit || idx + count > chars.len() {
                        backtrack!();
                    }
                    let matches = if *ignore_case {
                        captured
                            .chars()
                            .zip(chars[idx..idx + count].iter().map(|&(_, c)| c))
                            .all(|(a, b)| chars_eq_ci(a, b, true))
                    } else {
                        input[byte_offset(chars, idx)..].starts_with(captured)
                    };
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
                    let sub_result =
                        sub.bt_match(input, chars, idx, sub_saves, None, None, steps)?;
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
                                    input,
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

#[inline]
fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

#[inline]
fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn chars_eq_ci(a: char, b: char, ignore_case: bool) -> bool {
    if !ignore_case {
        return a == b;
    }
    a == b || a.to_lowercase().eq(b.to_lowercase())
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

fn class_matches(items: &[CharClassItem], ch: char, ignore_case: bool) -> bool {
    for item in items {
        let hit = match *item {
            CharClassItem::Single(c) => chars_eq_ci(c, ch, ignore_case),
            CharClassItem::Range(a, b) => char_in_range(ch, a, b, ignore_case),
            CharClassItem::Digit => ch.is_ascii_digit(),
            CharClassItem::NotDigit => !ch.is_ascii_digit(),
            CharClassItem::Word => is_word_char(ch),
            CharClassItem::NotWord => !is_word_char(ch),
            CharClassItem::Space => ch.is_whitespace(),
            CharClassItem::NotSpace => !ch.is_whitespace(),
            CharClassItem::Property { prop, negated } => property_matches(prop, ch) != negated,
        };
        if hit {
            return true;
        }
    }
    false
}

fn property_matches(prop: UnicodeProperty, ch: char) -> bool {
    match prop {
        UnicodeProperty::Letter => ch.is_alphabetic(),
        UnicodeProperty::UppercaseLetter => ch.is_uppercase(),
        UnicodeProperty::LowercaseLetter => ch.is_lowercase(),
        UnicodeProperty::Number => ch.is_numeric(),
        UnicodeProperty::DecimalNumber => is_decimal_digit(ch),
        UnicodeProperty::Separator => is_separator(ch),
        UnicodeProperty::WhiteSpace => ch.is_whitespace(),
        UnicodeProperty::Ascii => ch.is_ascii(),
        UnicodeProperty::Latin => is_latin(ch),
        UnicodeProperty::Greek => is_greek(ch),
        UnicodeProperty::Cyrillic => is_cyrillic(ch),
    }
}

fn is_separator(ch: char) -> bool {
    matches!(
        ch,
        '\u{0020}' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
    )
}

fn is_decimal_digit(ch: char) -> bool {
    matches!(
        ch,
        '0'..='9'
            | '\u{0660}'..='\u{0669}'
            | '\u{06F0}'..='\u{06F9}'
            | '\u{07C0}'..='\u{07C9}'
            | '\u{0966}'..='\u{096F}'
            | '\u{09E6}'..='\u{09EF}'
            | '\u{0A66}'..='\u{0A6F}'
            | '\u{0AE6}'..='\u{0AEF}'
            | '\u{0B66}'..='\u{0B6F}'
            | '\u{0BE6}'..='\u{0BEF}'
            | '\u{0C66}'..='\u{0C6F}'
            | '\u{0CE6}'..='\u{0CEF}'
            | '\u{0D66}'..='\u{0D6F}'
            | '\u{0DE6}'..='\u{0DEF}'
            | '\u{0E50}'..='\u{0E59}'
            | '\u{0ED0}'..='\u{0ED9}'
            | '\u{0F20}'..='\u{0F29}'
            | '\u{1040}'..='\u{1049}'
            | '\u{1090}'..='\u{1099}'
            | '\u{17E0}'..='\u{17E9}'
            | '\u{1810}'..='\u{1819}'
            | '\u{1946}'..='\u{194F}'
            | '\u{19D0}'..='\u{19D9}'
            | '\u{1A80}'..='\u{1A89}'
            | '\u{1A90}'..='\u{1A99}'
            | '\u{1B50}'..='\u{1B59}'
            | '\u{1BB0}'..='\u{1BB9}'
            | '\u{1C40}'..='\u{1C49}'
            | '\u{1C50}'..='\u{1C59}'
            | '\u{A620}'..='\u{A629}'
            | '\u{A8D0}'..='\u{A8D9}'
            | '\u{A900}'..='\u{A909}'
            | '\u{A9D0}'..='\u{A9D9}'
            | '\u{A9F0}'..='\u{A9F9}'
            | '\u{AA50}'..='\u{AA59}'
            | '\u{ABF0}'..='\u{ABF9}'
            | '\u{FF10}'..='\u{FF19}'
            | '\u{104A0}'..='\u{104A9}'
            | '\u{10D30}'..='\u{10D39}'
            | '\u{11066}'..='\u{1106F}'
            | '\u{110F0}'..='\u{110F9}'
            | '\u{11136}'..='\u{1113F}'
            | '\u{111D0}'..='\u{111D9}'
            | '\u{112F0}'..='\u{112F9}'
            | '\u{11450}'..='\u{11459}'
            | '\u{114D0}'..='\u{114D9}'
            | '\u{11650}'..='\u{11659}'
            | '\u{116C0}'..='\u{116C9}'
            | '\u{11730}'..='\u{11739}'
            | '\u{118E0}'..='\u{118E9}'
            | '\u{11950}'..='\u{11959}'
            | '\u{11C50}'..='\u{11C59}'
            | '\u{11D50}'..='\u{11D59}'
            | '\u{11DA0}'..='\u{11DA9}'
            | '\u{16A60}'..='\u{16A69}'
            | '\u{16AC0}'..='\u{16AC9}'
            | '\u{16B50}'..='\u{16B59}'
            | '\u{1D7CE}'..='\u{1D7FF}'
            | '\u{1E140}'..='\u{1E149}'
            | '\u{1E2F0}'..='\u{1E2F9}'
            | '\u{1E4F0}'..='\u{1E4F9}'
            | '\u{1E950}'..='\u{1E959}'
            | '\u{1FBF0}'..='\u{1FBF9}'
    )
}

fn is_latin(ch: char) -> bool {
    matches!(
        ch,
        '\u{0041}'..='\u{005A}'
            | '\u{0061}'..='\u{007A}'
            | '\u{00AA}'
            | '\u{00BA}'
            | '\u{00C0}'..='\u{00D6}'
            | '\u{00D8}'..='\u{00F6}'
            | '\u{00F8}'..='\u{02B8}'
            | '\u{02E0}'..='\u{02E4}'
            | '\u{1D00}'..='\u{1D25}'
            | '\u{1D2C}'..='\u{1D5C}'
            | '\u{1D62}'..='\u{1D65}'
            | '\u{1D6B}'..='\u{1D77}'
            | '\u{1D79}'..='\u{1DBE}'
            | '\u{1E00}'..='\u{1EFF}'
            | '\u{2C60}'..='\u{2C7F}'
            | '\u{A722}'..='\u{A787}'
            | '\u{A78B}'..='\u{A7CA}'
            | '\u{A7F2}'..='\u{A7FF}'
            | '\u{AB30}'..='\u{AB5A}'
            | '\u{AB5C}'..='\u{AB64}'
            | '\u{FB00}'..='\u{FB06}'
            | '\u{FF21}'..='\u{FF3A}'
            | '\u{FF41}'..='\u{FF5A}'
    )
}

fn is_greek(ch: char) -> bool {
    matches!(
        ch,
        '\u{0370}'..='\u{0373}'
            | '\u{0375}'..='\u{0377}'
            | '\u{037A}'..='\u{037D}'
            | '\u{037F}'
            | '\u{0384}'
            | '\u{0386}'
            | '\u{0388}'..='\u{038A}'
            | '\u{038C}'
            | '\u{038E}'..='\u{03A1}'
            | '\u{03A3}'..='\u{03E1}'
            | '\u{03F0}'..='\u{03FF}'
            | '\u{1D26}'..='\u{1D2A}'
            | '\u{1D5D}'..='\u{1D61}'
            | '\u{1D66}'..='\u{1D6A}'
            | '\u{1DBF}'
            | '\u{1F00}'..='\u{1F15}'
            | '\u{1F18}'..='\u{1F1D}'
            | '\u{1F20}'..='\u{1F45}'
            | '\u{1F48}'..='\u{1F4D}'
            | '\u{1F50}'..='\u{1F57}'
            | '\u{1F59}'
            | '\u{1F5B}'
            | '\u{1F5D}'
            | '\u{1F5F}'..='\u{1F7D}'
            | '\u{1F80}'..='\u{1FB4}'
            | '\u{1FB6}'..='\u{1FC4}'
            | '\u{1FC6}'..='\u{1FD3}'
            | '\u{1FD6}'..='\u{1FDB}'
            | '\u{1FDD}'..='\u{1FEF}'
            | '\u{1FF2}'..='\u{1FF4}'
            | '\u{1FF6}'..='\u{1FFE}'
            | '\u{2126}'
            | '\u{AB65}'
            | '\u{10140}'..='\u{1018E}'
            | '\u{1D200}'..='\u{1D245}'
    )
}

fn is_cyrillic(ch: char) -> bool {
    matches!(
        ch,
        '\u{0400}'..='\u{0484}'
            | '\u{0487}'..='\u{052F}'
            | '\u{1C80}'..='\u{1C88}'
            | '\u{1D2B}'
            | '\u{1D78}'
            | '\u{2DE0}'..='\u{2DFF}'
            | '\u{A640}'..='\u{A69F}'
            | '\u{FE2E}'..='\u{FE2F}'
    )
}

fn byte_offset(chars: &[(usize, char)], idx: usize) -> usize {
    if let Some(&(b, _)) = chars.get(idx) {
        b
    } else {
        chars.last().map_or(0, |&(b, c)| b + c.len_utf8())
    }
}

fn u16_to_char_index(chars: &[(usize, char)], start_u16: usize, unicode: bool) -> Option<usize> {
    if start_u16 == 0 {
        return Some(0);
    }
    let mut acc = 0usize;
    let mut idx = 0usize;
    while idx < chars.len() && acc < start_u16 {
        acc += chars[idx].1.len_utf16();
        idx += 1;
    }
    if acc < start_u16 {
        return None;
    }
    if unicode && acc > start_u16 {
        return None;
    }
    Some(idx)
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
            'd' => class_inst(vec![CharClassItem::Digit]),
            'D' => class_inst(vec![CharClassItem::NotDigit]),
            'w' => class_inst(vec![CharClassItem::Word]),
            'W' => class_inst(vec![CharClassItem::NotWord]),
            's' => class_inst(vec![CharClassItem::Space]),
            'S' => class_inst(vec![CharClassItem::NotSpace]),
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
                self.char_node(ch)
            }
            'p' | 'P' if self.unicode || self.unicode_sets => {
                let prop = self.parse_property()?;
                RegNode::Inst(RegInst::Class {
                    items: vec![CharClassItem::Property {
                        prop,
                        negated: esc == 'P',
                    }],
                    negated: false,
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

    fn parse_property(&mut self) -> Result<UnicodeProperty, String> {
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
        lookup_unicode_property(&name)
            .ok_or_else(|| format!("unsupported Unicode property '{name}'"))
    }

    fn char_node(&self, c: char) -> RegNode {
        if self.ignore_case {
            RegNode::Inst(RegInst::CharCI(c))
        } else {
            RegNode::Inst(RegInst::Char(c))
        }
    }

    fn parse_class(&mut self) -> Result<RegNode, String> {
        let negated = if self.peek() == Some('^') {
            self.pos += 1;
            true
        } else {
            false
        };
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == ']' {
                self.pos += 1;
                return Ok(RegNode::Inst(RegInst::Class { items, negated }));
            }
            if self.unicode_sets {
                if c == '[' {
                    return Err(
                        "nested character classes are not supported in unicodeSets mode".into(),
                    );
                }
                if (c == '&' && self.chars.get(self.pos + 1) == Some(&'&'))
                    || (c == '-' && self.chars.get(self.pos + 1) == Some(&'-'))
                {
                    return Err(
                        "character class set operations are not supported in unicodeSets mode"
                            .into(),
                    );
                }
            }
            let first = self.parse_class_char(&mut items)?;
            if let Some(a) = first {
                if self.peek() == Some('-') && self.chars.get(self.pos + 1) != Some(&']') {
                    if self.unicode_sets && self.chars.get(self.pos + 1) == Some(&'-') {
                        return Err(
                            "character class set operations are not supported in unicodeSets mode"
                                .into(),
                        );
                    }
                    self.pos += 1;
                    let mut dummy = Vec::new();
                    if let Some(b) = self.parse_class_char(&mut dummy)? {
                        if a > b {
                            return Err("range out of order in character class".into());
                        }
                        items.push(CharClassItem::Range(a, b));
                    } else {
                        items.push(CharClassItem::Single(a));
                        items.push(CharClassItem::Single('-'));
                        items.extend(dummy);
                    }
                } else {
                    items.push(CharClassItem::Single(a));
                }
            }
        }
        Err("unterminated '[' in regular expression".into())
    }

    fn parse_class_char(&mut self, items: &mut Vec<CharClassItem>) -> Result<Option<char>, String> {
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
                    items.push(CharClassItem::Digit);
                    Ok(None)
                }
                'D' => {
                    items.push(CharClassItem::NotDigit);
                    Ok(None)
                }
                'w' => {
                    items.push(CharClassItem::Word);
                    Ok(None)
                }
                'W' => {
                    items.push(CharClassItem::NotWord);
                    Ok(None)
                }
                's' => {
                    items.push(CharClassItem::Space);
                    Ok(None)
                }
                'S' => {
                    items.push(CharClassItem::NotSpace);
                    Ok(None)
                }
                'p' | 'P' if self.unicode || self.unicode_sets => {
                    let prop = self.parse_property()?;
                    items.push(CharClassItem::Property {
                        prop,
                        negated: esc == 'P',
                    });
                    Ok(None)
                }
                'b' => Ok(Some('\u{0008}')),
                'n' => Ok(Some('\n')),
                'r' => Ok(Some('\r')),
                't' => Ok(Some('\t')),
                'f' => Ok(Some('\u{000C}')),
                'v' => Ok(Some('\u{000B}')),
                'x' => match self.parse_hex_escape(2) {
                    Some(ch) => Ok(Some(ch)),
                    None if self.unicode || self.unicode_sets => {
                        Err("invalid hexadecimal escape".into())
                    }
                    None => Ok(Some('x')),
                },
                'u' => {
                    let ch = self.parse_unicode_escape(self.unicode || self.unicode_sets)?;
                    Ok(Some(ch))
                }
                'q' if self.unicode_sets => {
                    Err("string literals are not supported in unicodeSets mode".into())
                }
                other => Ok(Some(other)),
            }
        } else {
            Ok(Some(c))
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

    fn parse_unicode_escape(&mut self, unicode_mode: bool) -> Result<char, String> {
        let saved = self.pos;
        if self.peek() == Some('{') {
            if !unicode_mode {
                return Ok('u');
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
            return char::from_u32(val as u32).ok_or_else(|| "invalid Unicode escape".into());
        }
        let mut val = 0u32;
        for _ in 0..4 {
            let Some(d) = self.peek().and_then(|c| c.to_digit(16)) else {
                if unicode_mode {
                    return Err("invalid Unicode escape".into());
                }
                self.pos = saved;
                return Ok('u');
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
                    return Ok(ch);
                }
            }
            self.pos = saved_pair;
        }
        if (0xD800..=0xDFFF).contains(&val) {
            if unicode_mode {
                return Err("invalid Unicode escape".into());
            }
            return Ok('\u{FFFD}');
        }
        char::from_u32(val).ok_or_else(|| "invalid Unicode escape".into())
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

fn class_inst(items: Vec<CharClassItem>) -> RegNode {
    RegNode::Inst(RegInst::Class {
        items,
        negated: false,
    })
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

fn lookup_unicode_property(raw: &str) -> Option<UnicodeProperty> {
    if let Some(value) = raw
        .strip_prefix("General_Category=")
        .or_else(|| raw.strip_prefix("gc="))
    {
        return gc_property(value);
    }
    if let Some(value) = raw
        .strip_prefix("Script=")
        .or_else(|| raw.strip_prefix("sc="))
        .or_else(|| raw.strip_prefix("Script_Extensions="))
        .or_else(|| raw.strip_prefix("scx="))
    {
        return script_property(value);
    }
    if let Some(prop) = script_property(raw) {
        return Some(prop);
    }
    if let Some(prop) = gc_property(raw) {
        return Some(prop);
    }
    match raw {
        "White_Space" => Some(UnicodeProperty::WhiteSpace),
        "ASCII" => Some(UnicodeProperty::Ascii),
        _ => None,
    }
}

fn gc_property(value: &str) -> Option<UnicodeProperty> {
    match value {
        "L" | "Letter" => Some(UnicodeProperty::Letter),
        "Lu" | "Uppercase_Letter" => Some(UnicodeProperty::UppercaseLetter),
        "Ll" | "Lowercase_Letter" => Some(UnicodeProperty::LowercaseLetter),
        "N" | "Number" => Some(UnicodeProperty::Number),
        "Nd" | "Decimal_Number" => Some(UnicodeProperty::DecimalNumber),
        "Z" | "Separator" => Some(UnicodeProperty::Separator),
        _ => None,
    }
}

fn script_property(value: &str) -> Option<UnicodeProperty> {
    match value {
        "Latin" | "Latn" => Some(UnicodeProperty::Latin),
        "Greek" | "Grek" => Some(UnicodeProperty::Greek),
        "Cyrillic" | "Cyrl" => Some(UnicodeProperty::Cyrillic),
        _ => None,
    }
}
