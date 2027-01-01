#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub const DUMMY: Self = Self { start: 0, end: 0 };

    #[inline]
    pub const fn new(start: u32, end: u32) -> Self {
        Self { start, end }
    }

    #[inline]
    pub const fn merge(self, other: Self) -> Self {
        let start = if self.start < other.start {
            self.start
        } else {
            other.start
        };
        let end = if self.end > other.end {
            self.end
        } else {
            other.end
        };
        Self { start, end }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineCol {
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct SourceFile {
    pub name: String,
    pub source: String,
    line_starts: Vec<u32>,
}

impl SourceFile {
    pub fn new(name: impl Into<String>, source: impl Into<String>) -> Self {
        let name = name.into();
        let source = source.into();
        let mut line_starts = vec![0u32];
        for (idx, b) in source.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push((idx + 1) as u32);
            }
        }
        Self {
            name,
            source,
            line_starts,
        }
    }

    pub fn line_col(&self, offset: u32) -> LineCol {
        let idx = match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[idx] as usize;
        let mut clamped = (offset as usize).min(self.source.len()).max(line_start);
        while clamped > line_start && !self.source.is_char_boundary(clamped) {
            clamped -= 1;
        }
        let col = self.source[line_start..clamped].chars().count() + 1;
        LineCol { line: idx + 1, col }
    }

    pub fn format_diagnostic(&self, span: Span, message: &str) -> String {
        let lc = self.line_col(span.start);
        format!("{}:{}:{}: {}", self.name, lc.line, lc.col, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_takes_outer_bounds_in_both_orders() {
        let a = Span::new(5, 10);
        let b = Span::new(2, 7);
        let expected = Span::new(2, 10);
        assert_eq!(a.merge(b), expected);
        assert_eq!(b.merge(a), expected);

        let disjoint = Span::new(20, 30);
        assert_eq!(a.merge(disjoint), Span::new(5, 30));
        assert_eq!(disjoint.merge(a), Span::new(5, 30));

        assert_eq!(Span::DUMMY.merge(Span::new(1, 2)), Span::new(0, 2));
    }

    #[test]
    fn line_col_and_diagnostic_for_ascii() {
        let file = SourceFile::new("test.js", "let x = 1;\nlet y = 2;\n");
        assert_eq!(file.line_col(0), LineCol { line: 1, col: 1 });
        assert_eq!(file.line_col(11), LineCol { line: 2, col: 1 });
        assert_eq!(file.line_col(15), LineCol { line: 2, col: 5 });
        assert_eq!(
            file.format_diagnostic(Span::new(15, 16), "unexpected token"),
            "test.js:2:5: unexpected token"
        );
    }

    #[test]
    fn line_col_and_diagnostic_for_utf8() {
        // "const é = 1;\nconst 😀 = 2;"
        // é occupies 2 bytes on line 1; line 2 starts at byte 14 and 😀 occupies 4 bytes.
        let file = SourceFile::new("utf8.js", "const é = 1;\nconst 😀 = 2;");
        assert_eq!(file.line_col(8), LineCol { line: 1, col: 8 });
        assert_eq!(file.line_col(14), LineCol { line: 2, col: 1 });
        assert_eq!(file.line_col(20), LineCol { line: 2, col: 7 });
        assert_eq!(file.line_col(24), LineCol { line: 2, col: 8 });
        assert_eq!(
            file.format_diagnostic(Span::new(20, 24), "unexpected emoji"),
            "utf8.js:2:7: unexpected emoji"
        );
    }

    #[test]
    fn line_col_clamps_offset_inside_two_byte_char() {
        // "const é = 1;": é occupies bytes 6..8.
        let file = SourceFile::new("two-byte.js", "const é = 1;");
        assert_eq!(file.line_col(6), LineCol { line: 1, col: 7 });
        assert_eq!(file.line_col(7), LineCol { line: 1, col: 7 });
        assert_eq!(file.line_col(8), LineCol { line: 1, col: 8 });
    }

    #[test]
    fn line_col_clamps_offset_inside_four_byte_char() {
        // "a😀b": 😀 occupies bytes 1..5.
        let file = SourceFile::new("four-byte.js", "a😀b");
        assert_eq!(file.line_col(1), LineCol { line: 1, col: 2 });
        assert_eq!(file.line_col(2), LineCol { line: 1, col: 2 });
        assert_eq!(file.line_col(3), LineCol { line: 1, col: 2 });
        assert_eq!(file.line_col(4), LineCol { line: 1, col: 2 });
        assert_eq!(file.line_col(5), LineCol { line: 1, col: 3 });
    }

    #[test]
    fn line_col_handles_boundaries_and_offsets_past_eof() {
        let file = SourceFile::new("bounds.js", "a😀b");
        assert_eq!(file.line_col(0), LineCol { line: 1, col: 1 });
        assert_eq!(file.line_col(6), LineCol { line: 1, col: 4 });
        assert_eq!(file.line_col(7), LineCol { line: 1, col: 4 });
        assert_eq!(file.line_col(u32::MAX), LineCol { line: 1, col: 4 });

        let multiline = SourceFile::new("multi.js", "a\nb");
        assert_eq!(multiline.line_col(2), LineCol { line: 2, col: 1 });
        assert_eq!(multiline.line_col(3), LineCol { line: 2, col: 2 });
        assert_eq!(multiline.line_col(100), LineCol { line: 2, col: 2 });
    }
}
