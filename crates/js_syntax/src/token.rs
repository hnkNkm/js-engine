use js_common::{AtomId, Span};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TokenKind {
    // Identifiers & literals
    Ident(AtomId),
    PrivateIdent(AtomId),
    Int(i32),
    Number(f64),
    BigInt(AtomId),
    String(AtomId),
    RegExp { pattern: AtomId, flags: AtomId },
    TemplateNoSub { cooked: AtomId, raw: AtomId },
    TemplateHead { cooked: AtomId, raw: AtomId },
    TemplateMiddle { cooked: AtomId, raw: AtomId },
    TemplateTail { cooked: AtomId, raw: AtomId },

    // Keywords
    Let,
    Const,
    Var,
    Function,
    Return,
    If,
    Else,
    While,
    Do,
    For,
    In,
    InstanceOf,
    Break,
    Continue,
    Switch,
    Case,
    Default,
    Throw,
    Try,
    Catch,
    Finally,
    New,
    Delete,
    Void,
    True,
    False,
    Null,
    Undefined,
    TypeOf,
    This,
    Class,
    Extends,
    Super,
    Await,
    Yield,
    Import,
    Export,

    // Delimiters
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Semicolon,
    Colon,
    Dot,
    DotDotDot,
    Question,
    QuestionDot,
    Arrow,

    // Operators
    Assign,
    PlusAssign,
    MinusAssign,
    StarAssign,
    StarStarAssign,
    SlashAssign,
    PercentAssign,
    BitAndAssign,
    BitOrAssign,
    BitXorAssign,
    ShlAssign,
    ShrAssign,
    UShrAssign,
    AndAssign,
    OrAssign,
    NullishAssign,

    Plus,
    Minus,
    Star,
    StarStar,
    Slash,
    Percent,
    PlusPlus,
    MinusMinus,
    Bang,
    Tilde,

    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    UShr,

    Eq,
    NotEq,
    StrictEq,
    StrictNotEq,
    Lt,
    Le,
    Gt,
    Ge,

    And,
    Or,
    Nullish,

    Eof,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub had_newline_before: bool,
    /// Numeric literal or string/template escape using legacy octal syntax.
    pub legacy_octal: bool,
    /// Exact unescaped `"use strict"` / `'use strict'` string literal token.
    pub is_use_strict_literal: bool,
}

impl Token {
    #[inline]
    pub const fn new(kind: TokenKind, span: Span, had_newline_before: bool) -> Self {
        Self {
            kind,
            span,
            had_newline_before,
            legacy_octal: false,
            is_use_strict_literal: false,
        }
    }

    #[inline]
    pub const fn with_flags(
        kind: TokenKind,
        span: Span,
        had_newline_before: bool,
        legacy_octal: bool,
        is_use_strict_literal: bool,
    ) -> Self {
        Self {
            kind,
            span,
            had_newline_before,
            legacy_octal,
            is_use_strict_literal,
        }
    }
}
