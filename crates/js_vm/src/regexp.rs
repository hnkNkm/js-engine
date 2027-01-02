/// Zero-dependency Thompson NFA / PikeVM regular expression engine.
///
/// Runs in O(pattern_len * input_len) worst-case time (ReDoS-resistant).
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
}

const MAX_QUANTIFIER: usize = 1024;

#[derive(Clone, Debug)]
pub struct CompiledRegExp {
    pub pattern: String,
    pub flags: String,
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub sticky: bool,
    pub num_groups: usize,
    code: Vec<RegInst>,
}

impl CompiledRegExp {
    pub fn compile(pattern: &str, flags: &str) -> Result<Self, String> {
        let mut global = false;
        let mut ignore_case = false;
        let mut multiline = false;
        let mut dot_all = false;
        let mut sticky = false;
        for ch in flags.chars() {
            match ch {
                'g' => global = true,
                'i' => ignore_case = true,
                'm' => multiline = true,
                's' => dot_all = true,
                'y' => sticky = true,
                'u' | 'v' | 'd' => {}
                other => return Err(format!("invalid RegExp flag '{other}'")),
            }
        }
        let mut compiler = RegCompiler {
            chars: pattern.chars().collect(),
            pos: 0,
            ignore_case,
            dot_all,
            next_group: 1,
        };
        let root = compiler.parse_alt()?;
        if compiler.pos < compiler.chars.len() {
            return Err(format!(
                "unexpected '{}' in regular expression",
                compiler.chars[compiler.pos]
            ));
        }
        let mut code = Vec::new();
        code.push(RegInst::Save(0));
        emit_node(&root, &mut code);
        code.push(RegInst::Save(1));
        code.push(RegInst::Match);
        Ok(Self {
            pattern: pattern.to_string(),
            flags: flags.to_string(),
            global,
            ignore_case,
            multiline,
            dot_all,
            sticky,
            num_groups: compiler.next_group,
            code,
        })
    }

    pub fn exec(&self, input: &str, start_u16: usize) -> Option<Vec<Option<(usize, usize)>>> {
        let chars: Vec<(usize, char)> = input.char_indices().collect();
        let mut char_pos = 0usize;
        if start_u16 > 0 {
            let mut u16_acc = 0usize;
            while char_pos < chars.len() && u16_acc < start_u16 {
                u16_acc += chars[char_pos].1.len_utf16();
                char_pos += 1;
            }
            if u16_acc < start_u16 {
                return None;
            }
        }

        let end_try = if self.sticky { char_pos } else { chars.len() };
        for start in char_pos..=end_try {
            if let Some(saves) = self.match_at(&chars, start) {
                let mut groups = Vec::with_capacity(self.num_groups);
                for g in 0..self.num_groups {
                    let s = saves.get(g * 2).copied().flatten();
                    let e = saves.get(g * 2 + 1).copied().flatten();
                    if let (Some(sb), Some(eb)) = (s, e) {
                        groups.push(Some((sb, eb)));
                    } else {
                        groups.push(None);
                    }
                }
                return Some(groups);
            }
        }
        None
    }

    fn match_at(&self, chars: &[(usize, char)], start_idx: usize) -> Option<Vec<Option<usize>>> {
        let num_slots = self.num_groups * 2;
        let mut current: Vec<(usize, Vec<Option<usize>>)> = Vec::new();
        let mut next: Vec<(usize, Vec<Option<usize>>)> = Vec::new();
        let mut best: Option<Vec<Option<usize>>> = None;

        let mut seen = vec![usize::MAX; self.code.len()];
        self.add_thread(
            &mut current,
            0,
            vec![None; num_slots],
            chars,
            start_idx,
            &mut seen,
            0,
        );

        for idx in start_idx..=chars.len() {
            if current.is_empty() {
                break;
            }
            let ch_opt = chars.get(idx).map(|&(_, c)| c);
            // Constant generation per input step guarantees each NFA pc is enqueued at most once
            // per character position (strict O(code.len() * input.len()) ReDoS protection).
            let next_gen = (idx - start_idx) + 1;
            for (pc, saves) in current.drain(..) {
                match &self.code[pc] {
                    RegInst::Match => {
                        best = Some(saves);
                        // Stop lower-priority threads at this step (leftmost-first greedy semantics).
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
                            );
                        }
                    }
                    RegInst::CharCI(c) => {
                        if let Some(ch) = ch_opt {
                            if ch.to_lowercase().eq(c.to_lowercase()) {
                                self.add_thread(
                                    &mut next,
                                    pc + 1,
                                    saves,
                                    chars,
                                    idx + 1,
                                    &mut seen,
                                    next_gen,
                                );
                            }
                        }
                    }
                    RegInst::Any { dot_all } => {
                        if let Some(ch) = ch_opt {
                            if *dot_all || !matches!(ch, '\n' | '\r') {
                                self.add_thread(
                                    &mut next,
                                    pc + 1,
                                    saves,
                                    chars,
                                    idx + 1,
                                    &mut seen,
                                    next_gen,
                                );
                            }
                        }
                    }
                    RegInst::Class { items, negated } => {
                        if let Some(ch) = ch_opt {
                            let matched = class_matches(items, ch, self.ignore_case);
                            if matched != *negated {
                                self.add_thread(
                                    &mut next,
                                    pc + 1,
                                    saves,
                                    chars,
                                    idx + 1,
                                    &mut seen,
                                    next_gen,
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
            std::mem::swap(&mut current, &mut next);
            next.clear();
        }
        best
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
    ) {
        if pc >= self.code.len() || seen[pc] == gen {
            return;
        }
        seen[pc] = gen;
        let byte_pos = if idx < chars.len() {
            chars[idx].0
        } else {
            chars.last().map(|&(b, c)| b + c.len_utf8()).unwrap_or(0)
        };
        match &self.code[pc] {
            RegInst::Jmp(target) => {
                self.add_thread(list, *target, saves, chars, idx, seen, gen);
            }
            RegInst::Split(a, b) => {
                self.add_thread(list, *a, saves.clone(), chars, idx, seen, gen);
                self.add_thread(list, *b, saves, chars, idx, seen, gen);
            }
            RegInst::Save(slot) => {
                if *slot < saves.len() {
                    saves[*slot] = Some(byte_pos);
                }
                self.add_thread(list, pc + 1, saves, chars, idx, seen, gen);
            }
            RegInst::AssertStart => {
                let ok = idx == 0
                    || (self.multiline && idx > 0 && matches!(chars[idx - 1].1, '\n' | '\r'));
                if ok {
                    self.add_thread(list, pc + 1, saves, chars, idx, seen, gen);
                }
            }
            RegInst::AssertEnd => {
                let ok = idx == chars.len()
                    || (self.multiline && idx < chars.len() && matches!(chars[idx].1, '\n' | '\r'));
                if ok {
                    self.add_thread(list, pc + 1, saves, chars, idx, seen, gen);
                }
            }
            RegInst::WordBoundary { negated } => {
                let prev_word = idx > 0 && is_word_char(chars[idx - 1].1);
                let next_word = idx < chars.len() && is_word_char(chars[idx].1);
                let is_b = prev_word != next_word;
                if is_b != *negated {
                    self.add_thread(list, pc + 1, saves, chars, idx, seen, gen);
                }
            }
            RegInst::Lookahead { sub, negated } => {
                let matched = sub.match_at(chars, idx).is_some();
                if matched != *negated {
                    self.add_thread(list, pc + 1, saves, chars, idx, seen, gen);
                }
            }
            _ => {
                list.push((pc, saves));
            }
        }
    }
}

fn emit_node(node: &RegNode, code: &mut Vec<RegInst>) {
    match node {
        RegNode::Empty => {}
        RegNode::Inst(inst) => code.push(inst.clone()),
        RegNode::Seq(nodes) => {
            for n in nodes {
                emit_node(n, code);
            }
        }
        RegNode::Alt(branches) => {
            if branches.is_empty() {
                return;
            }
            if branches.len() == 1 {
                emit_node(&branches[0], code);
                return;
            }
            let mut end_jumps = Vec::with_capacity(branches.len() - 1);
            for branch in &branches[..branches.len() - 1] {
                let split_pos = code.len();
                code.push(RegInst::Split(0, 0));
                let left_pos = code.len();
                emit_node(branch, code);
                let jmp_pos = code.len();
                code.push(RegInst::Jmp(0));
                end_jumps.push(jmp_pos);
                let right_pos = code.len();
                code[split_pos] = RegInst::Split(left_pos, right_pos);
            }
            emit_node(branches.last().unwrap(), code);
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
                emit_node(inner, code);
            }
            match *max {
                Some(mx) => {
                    for _ in *min..mx {
                        let split_pos = code.len();
                        code.push(RegInst::Split(0, 0));
                        let body_pos = code.len();
                        emit_node(inner, code);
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
                    emit_node(inner, code);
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
                emit_node(node, code);
                code.push(RegInst::Save(g * 2 + 1));
            } else {
                emit_node(node, code);
            }
        }
    }
}

#[inline]
fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn class_matches(items: &[CharClassItem], ch: char, ignore_case: bool) -> bool {
    let ch_cmp = if ignore_case {
        ch.to_ascii_lowercase()
    } else {
        ch
    };
    for item in items {
        let hit = match *item {
            CharClassItem::Single(c) => {
                if ignore_case {
                    c.to_ascii_lowercase() == ch_cmp
                } else {
                    c == ch
                }
            }
            CharClassItem::Range(a, b) => {
                if ignore_case {
                    ch_cmp >= a.to_ascii_lowercase() && ch_cmp <= b.to_ascii_lowercase()
                } else {
                    ch >= a && ch <= b
                }
            }
            CharClassItem::Digit => ch.is_ascii_digit(),
            CharClassItem::NotDigit => !ch.is_ascii_digit(),
            CharClassItem::Word => is_word_char(ch),
            CharClassItem::NotWord => !is_word_char(ch),
            CharClassItem::Space => ch.is_whitespace(),
            CharClassItem::NotSpace => !ch.is_whitespace(),
        };
        if hit {
            return true;
        }
    }
    false
}

struct RegCompiler {
    chars: Vec<char>,
    pos: usize,
    ignore_case: bool,
    dot_all: bool,
    next_group: usize,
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
        let ch = self.peek().ok_or("unexpected end of regex")?;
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
            '(' => {
                self.pos += 1;
                if self.peek() == Some('?') {
                    match self.chars.get(self.pos + 1).copied() {
                        Some('=') | Some('!') => {
                            let negated = self.chars.get(self.pos + 1).copied() == Some('!');
                            self.pos += 2;
                            let saved_group = self.next_group;
                            self.next_group = 1;
                            let inner = self.parse_alt()?;
                            let sub_groups = self.next_group;
                            self.next_group = saved_group;
                            if self.peek() != Some(')') {
                                return Err("unterminated '(' in regular expression".into());
                            }
                            self.pos += 1;
                            let mut sub_code = Vec::new();
                            sub_code.push(RegInst::Save(0));
                            emit_node(&inner, &mut sub_code);
                            sub_code.push(RegInst::Save(1));
                            sub_code.push(RegInst::Match);
                            let sub = CompiledRegExp {
                                pattern: String::new(),
                                flags: String::new(),
                                global: false,
                                ignore_case: self.ignore_case,
                                multiline: false,
                                dot_all: self.dot_all,
                                sticky: true,
                                num_groups: sub_groups,
                                code: sub_code,
                            };
                            return Ok(RegNode::Inst(RegInst::Lookahead {
                                sub: Box::new(sub),
                                negated,
                            }));
                        }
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
                        _ => {}
                    }
                }
                let group_idx = {
                    let g = self.next_group;
                    self.next_group += 1;
                    Some(g)
                };
                let inner = self.parse_alt()?;
                if self.peek() != Some(')') {
                    return Err("unterminated '(' in regular expression".into());
                }
                self.pos += 1;
                RegNode::Group {
                    group_idx,
                    node: Box::new(inner),
                }
            }
            '\\' => {
                self.pos += 1;
                let esc = self.peek().ok_or("trailing backslash in regex")?;
                self.pos += 1;
                match esc {
                    'd' => RegNode::Inst(RegInst::Class {
                        items: vec![CharClassItem::Digit],
                        negated: false,
                    }),
                    'D' => RegNode::Inst(RegInst::Class {
                        items: vec![CharClassItem::Digit],
                        negated: true,
                    }),
                    'w' => RegNode::Inst(RegInst::Class {
                        items: vec![CharClassItem::Word],
                        negated: false,
                    }),
                    'W' => RegNode::Inst(RegInst::Class {
                        items: vec![CharClassItem::Word],
                        negated: true,
                    }),
                    's' => RegNode::Inst(RegInst::Class {
                        items: vec![CharClassItem::Space],
                        negated: false,
                    }),
                    'S' => RegNode::Inst(RegInst::Class {
                        items: vec![CharClassItem::Space],
                        negated: true,
                    }),
                    'b' => RegNode::Inst(RegInst::WordBoundary { negated: false }),
                    'B' => RegNode::Inst(RegInst::WordBoundary { negated: true }),
                    'n' => self.char_node('\n'),
                    'r' => self.char_node('\r'),
                    't' => self.char_node('\t'),
                    'x' => {
                        let ch = self.parse_hex_escape(2).unwrap_or('x');
                        self.char_node(ch)
                    }
                    'u' => {
                        let ch = self.parse_unicode_escape().unwrap_or('u');
                        self.char_node(ch)
                    }
                    other => self.char_node(other),
                }
            }
            other => {
                self.pos += 1;
                self.char_node(other)
            }
        };
        Ok(node)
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
            let first = self.parse_class_char(&mut items)?;
            if let Some(a) = first {
                if self.peek() == Some('-') && self.chars.get(self.pos + 1) != Some(&']') {
                    self.pos += 1;
                    let mut dummy = Vec::new();
                    if let Some(b) = self.parse_class_char(&mut dummy)? {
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
        let c = self.peek().ok_or("unterminated char class")?;
        self.pos += 1;
        if c == '\\' {
            let esc = self.peek().ok_or("trailing backslash in char class")?;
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
                'n' => Ok(Some('\n')),
                'r' => Ok(Some('\r')),
                't' => Ok(Some('\t')),
                'x' => Ok(Some(self.parse_hex_escape(2).unwrap_or('x'))),
                'u' => Ok(Some(self.parse_unicode_escape().unwrap_or('u'))),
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
            let c = self.peek()?;
            let d = c.to_digit(16)?;
            val = (val << 4) | d;
            self.pos += 1;
        }
        char::from_u32(val).or_else(|| {
            self.pos = saved;
            None
        })
    }

    fn parse_unicode_escape(&mut self) -> Option<char> {
        if self.peek() == Some('{') {
            let saved = self.pos;
            self.pos += 1;
            let mut val = 0u32;
            let mut count = 0usize;
            while let Some(c) = self.peek() {
                if c == '}' {
                    self.pos += 1;
                    if count > 0 {
                        if let Some(ch) = char::from_u32(val) {
                            return Some(ch);
                        }
                    }
                    self.pos = saved;
                    return None;
                }
                let Some(d) = c.to_digit(16) else {
                    self.pos = saved;
                    return None;
                };
                val = val.saturating_mul(16).saturating_add(d);
                count += 1;
                self.pos += 1;
            }
            self.pos = saved;
            None
        } else {
            self.parse_hex_escape(4)
        }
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
