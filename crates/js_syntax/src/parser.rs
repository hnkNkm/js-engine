use js_common::{AtomId, AtomTable, Span};

use crate::ast::{
    ArrayElem, AssignOp, AstArena, BinaryOp, BindingArrayElem, BindingPattern, BindingProp,
    CallArg, ClassData, ClassField, ClassMember, ClassStaticItem, ExportSpecifier, ExprId,
    ExprKind, FunctionData, ImportSpecifier, LogicalOp, ObjectProp, ParamSpec, Program,
    PropKeyKind, PropKind, StmtId, StmtKind, SwitchCase, UnaryOp, UpdateOp, VarDeclarator, VarKind,
};
use crate::lexer::Lexer;
use crate::token::{Token, TokenKind};

const MAX_PARSER_DEPTH: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
    pub span: Span,
}

pub fn parse_program(
    src: &str,
    atoms: &mut AtomTable,
    arena: &mut AstArena,
) -> Result<Program, ParseError> {
    parse_program_with_context(src, atoms, arena, false, false)
}

pub fn parse_module(
    src: &str,
    atoms: &mut AtomTable,
    arena: &mut AstArena,
) -> Result<Program, ParseError> {
    parse_program_with_context(src, atoms, arena, true, true)
}

pub fn parse_script_with_strict(
    src: &str,
    atoms: &mut AtomTable,
    arena: &mut AstArena,
    inherited_strict: bool,
) -> Result<Program, ParseError> {
    parse_program_with_context(src, atoms, arena, false, inherited_strict)
}

fn parse_program_with_context(
    src: &str,
    atoms: &mut AtomTable,
    arena: &mut AstArena,
    is_module: bool,
    inherited_strict: bool,
) -> Result<Program, ParseError> {
    let tokens = Lexer::new(src, atoms).tokenize().map_err(|e| ParseError {
        message: e.message,
        span: e.span,
    })?;
    let mut parser = Parser::new_with_context(tokens, atoms, arena, is_module, inherited_strict);
    parser.parse_program()
}

pub struct Parser<'a> {
    tokens: Vec<Token>,
    pos: usize,
    atoms: &'a mut AtomTable,
    arena: &'a mut AstArena,
    is_module: bool,
    strict: bool,
    in_function: bool,
    in_async: bool,
    in_generator: bool,
    in_class_initializer: bool,
    in_formals: bool,
    allow_super: bool,
    allow_super_call: bool,
    new_target_allowed: bool,
    top_level: bool,
    legacy_octal: Vec<Span>,
    depth: usize,
    allow_in: bool,
}

impl<'a> Parser<'a> {
    pub fn new(tokens: Vec<Token>, atoms: &'a mut AtomTable, arena: &'a mut AstArena) -> Self {
        Self::new_with_context(tokens, atoms, arena, false, false)
    }

    pub fn new_with_context(
        tokens: Vec<Token>,
        atoms: &'a mut AtomTable,
        arena: &'a mut AstArena,
        is_module: bool,
        strict: bool,
    ) -> Self {
        Self {
            tokens,
            pos: 0,
            atoms,
            arena,
            is_module,
            strict: strict || is_module,
            in_function: false,
            in_async: false,
            in_generator: false,
            in_class_initializer: false,
            in_formals: false,
            allow_super: false,
            allow_super_call: false,
            new_target_allowed: false,
            top_level: false,
            legacy_octal: Vec::new(),
            depth: 0,
            allow_in: true,
        }
    }

    fn enter_depth(&mut self) -> Result<(), ParseError> {
        if self.depth >= MAX_PARSER_DEPTH {
            return Err(ParseError {
                message: "maximum parser nesting depth exceeded".into(),
                span: self.cur().span,
            });
        }
        self.depth += 1;
        Ok(())
    }

    #[inline]
    fn cur(&self) -> Token {
        self.tokens[self.pos]
    }

    #[inline]
    fn peek_at(&self, offset: usize) -> Token {
        let idx = (self.pos + offset).min(self.tokens.len() - 1);
        self.tokens[idx]
    }

    #[inline]
    fn prev(&self) -> Token {
        self.tokens[self.pos.saturating_sub(1)]
    }

    #[inline]
    fn advance(&mut self) -> Token {
        let tok = self.cur();
        if tok.legacy_octal {
            self.legacy_octal.push(tok.span);
        }
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    #[inline]
    fn check(&self, kind: TokenKind) -> bool {
        self.cur().kind == kind
    }

    #[inline]
    fn is_ident_text(&self, tok: Token, text: &str) -> bool {
        match tok.kind {
            TokenKind::Ident(atom) => !tok.escaped_ident && self.atoms.get(atom) == text,
            _ => false,
        }
    }

    fn is_disallowed_escaped_ident(&self, tok: Token) -> bool {
        if !tok.escaped_ident {
            return false;
        }
        let TokenKind::Ident(atom) = tok.kind else {
            return false;
        };
        let text = self.atoms.get(atom);
        is_reserved_word_text(text)
            || (text == "yield" && self.in_generator)
            || (text == "await" && (self.in_async || self.is_module))
    }

    fn eat(&mut self, kind: TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, kind: TokenKind, message: &str) -> Result<Token, ParseError> {
        if self.check(kind) {
            Ok(self.advance())
        } else {
            Err(ParseError {
                message: message.into(),
                span: self.cur().span,
            })
        }
    }

    fn expect_ident(&mut self, message: &str) -> Result<(AtomId, Span), ParseError> {
        let tok = self.cur();
        match tok.kind {
            TokenKind::Ident(atom) if !self.is_disallowed_escaped_ident(tok) => {
                let tok = self.advance();
                Ok((atom, tok.span))
            }
            _ => Err(ParseError {
                message: message.into(),
                span: tok.span,
            }),
        }
    }

    fn eat_semicolon_asi(&mut self) {
        self.eat(TokenKind::Semicolon);
    }

    fn expect_semicolon_asi(&mut self) -> Result<(), ParseError> {
        if self.eat(TokenKind::Semicolon) {
            return Ok(());
        }
        if matches!(self.cur().kind, TokenKind::RBrace | TokenKind::Eof)
            || self.cur().had_newline_before
        {
            return Ok(());
        }
        Err(ParseError {
            message: "expected ';'".into(),
            span: self.cur().span,
        })
    }

    pub fn parse_program(&mut self) -> Result<Program, ParseError> {
        let mut body = Vec::new();
        let mut in_prologue = !self.is_module;
        while !self.check(TokenKind::Eof) {
            self.top_level = true;
            let candidate = in_prologue && self.at_directive_statement();
            let strict_literal = candidate && self.cur().is_use_strict_literal;
            let stmt = self.parse_statement()?;
            body.push(stmt);
            if in_prologue {
                let is_directive = candidate && self.is_directive_stmt(stmt);
                if is_directive {
                    if strict_literal {
                        self.strict = true;
                    }
                } else {
                    in_prologue = false;
                }
            }
        }
        self.validate_scope_legacy()?;
        let strict = self.strict;
        Validator::new(self.arena, self.atoms, strict).validate_stmts(&body)?;
        if self.is_module {
            self.validate_module_exports(&body)?;
        }
        RedeclarationValidator::new(self.arena, self.atoms).validate_program(
            &body,
            self.is_module,
            strict,
        )?;
        Ok(Program {
            body,
            is_strict: strict,
        })
    }

    fn at_directive_statement(&self) -> bool {
        if !matches!(self.cur().kind, TokenKind::String(_)) {
            return false;
        }
        let next = self.peek_at(1);
        matches!(
            next.kind,
            TokenKind::Semicolon | TokenKind::RBrace | TokenKind::Eof
        ) || next.had_newline_before
    }

    fn is_directive_stmt(&self, stmt: StmtId) -> bool {
        match &self.arena.stmt(stmt).kind {
            StmtKind::ExprStmt(expr) => {
                matches!(self.arena.expr(*expr).kind, ExprKind::String(_))
            }
            _ => false,
        }
    }

    fn parse_function_body_block(&mut self) -> Result<(StmtId, bool), ParseError> {
        let start = self.expect(TokenKind::LBrace, "expected '{'")?.span;
        let mut stmts = Vec::new();
        let mut in_prologue = true;
        let mut use_strict_directive = false;
        while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
            let candidate = in_prologue && self.at_directive_statement();
            let strict_literal = candidate && self.cur().is_use_strict_literal;
            let stmt = self.parse_statement()?;
            stmts.push(stmt);
            if in_prologue {
                let is_directive = candidate && self.is_directive_stmt(stmt);
                if is_directive {
                    if strict_literal {
                        self.strict = true;
                        use_strict_directive = true;
                    }
                } else {
                    in_prologue = false;
                }
            }
        }
        let end = self.expect(TokenKind::RBrace, "expected '}'")?.span;
        let body = self
            .arena
            .alloc_stmt(StmtKind::Block(stmts), start.merge(end));
        Ok((body, use_strict_directive))
    }

    fn validate_scope_legacy(&self) -> Result<(), ParseError> {
        if self.strict {
            if let Some(span) = self.legacy_octal.first().copied() {
                return Err(ParseError {
                    message: "Octal literals and escape sequences are not allowed in strict mode"
                        .into(),
                    span,
                });
            }
        }
        Ok(())
    }

    fn parse_statement(&mut self) -> Result<StmtId, ParseError> {
        self.enter_depth()?;
        let result = self.parse_statement_inner();
        self.depth -= 1;
        result
    }

    fn is_labelled_function_stmt(&self, stmt_id: StmtId) -> bool {
        match &self.arena.stmt(stmt_id).kind {
            StmtKind::FunctionDecl(_) => true,
            StmtKind::Labeled { body, .. } => self.is_labelled_function_stmt(*body),
            _ => false,
        }
    }

    fn parse_sub_statement(&mut self) -> Result<StmtId, ParseError> {
        if self.check(TokenKind::Let) {
            if self.peek_at(1).kind == TokenKind::LBracket {
                return Err(ParseError {
                    message: "Lexical declaration cannot appear in a single-statement context"
                        .into(),
                    span: self.cur().span,
                });
            }
            let start = self.cur().span;
            let expr = self.parse_expression()?;
            let end = self.arena.expr(expr).span;
            self.expect_semicolon_asi()?;
            return Ok(self
                .arena
                .alloc_stmt(StmtKind::ExprStmt(expr), start.merge(end)));
        }
        let stmt = self.parse_statement()?;
        let span = self.arena.stmt(stmt).span;
        if matches!(
            &self.arena.stmt(stmt).kind,
            StmtKind::VarDecl {
                kind: VarKind::Let | VarKind::Const,
                ..
            } | StmtKind::ClassDecl(_)
        ) {
            return Err(ParseError {
                message: "Lexical declaration cannot appear in a single-statement context".into(),
                span,
            });
        }
        if self.strict && matches!(&self.arena.stmt(stmt).kind, StmtKind::FunctionDecl(_)) {
            return Err(ParseError {
                message:
                    "In strict mode, function declarations can only appear at top level or inside a block"
                        .into(),
                span,
            });
        }
        Ok(stmt)
    }

    fn parse_statement_inner(&mut self) -> Result<StmtId, ParseError> {
        let at_top_level = self.top_level;
        self.top_level = false;
        if self.is_ident_text(self.cur(), "async")
            && self.peek_at(1).kind == TokenKind::Function
            && !self.peek_at(1).had_newline_before
        {
            let start = self.advance().span;
            return self.parse_function_decl(true, start);
        }

        if self.is_ident_text(self.cur(), "with") && self.peek_at(1).kind == TokenKind::LParen {
            if self.strict {
                return Err(ParseError {
                    message: "'with' statements are not allowed in strict mode".into(),
                    span: self.cur().span,
                });
            }
            let start = self.advance().span;
            self.expect(TokenKind::LParen, "expected '(' after 'with'")?;
            let object = self.parse_expression()?;
            self.expect(TokenKind::RParen, "expected ')' after with expression")?;
            let body = self.parse_sub_statement()?;
            if self.is_labelled_function_stmt(body) {
                return Err(ParseError {
                    message: "Function declarations are not allowed in a with statement body"
                        .into(),
                    span: self.arena.stmt(body).span,
                });
            }
            let end = self.arena.stmt(body).span;
            return Ok(self
                .arena
                .alloc_stmt(StmtKind::With { object, body }, start.merge(end)));
        }

        if let TokenKind::Ident(label) = self.cur().kind {
            if self.peek_at(1).kind == TokenKind::Colon {
                if self.is_disallowed_escaped_ident(self.cur()) {
                    return Err(ParseError {
                        message: "Keyword must not contain escaped characters".into(),
                        span: self.cur().span,
                    });
                }
                let start = self.advance().span;
                self.advance(); // ':'
                let body = self.parse_sub_statement()?;
                let end = self.arena.stmt(body).span;
                return Ok(self
                    .arena
                    .alloc_stmt(StmtKind::Labeled { label, body }, start.merge(end)));
            }
        }

        match self.cur().kind {
            TokenKind::Semicolon => {
                let tok = self.advance();
                Ok(self.arena.alloc_stmt(StmtKind::Empty, tok.span))
            }
            TokenKind::LBrace => self.parse_block(),
            TokenKind::Let => self.parse_var_decl(VarKind::Let, true),
            TokenKind::Const => self.parse_var_decl(VarKind::Const, true),
            TokenKind::Var => self.parse_var_decl(VarKind::Var, true),
            TokenKind::Function => {
                let start = self.cur().span;
                self.parse_function_decl(false, start)
            }
            TokenKind::Class => self.parse_class_decl(),
            TokenKind::Import
                if matches!(self.peek_at(1).kind, TokenKind::LParen | TokenKind::Dot) =>
            {
                let expr = self.parse_expression()?;
                let span = self.arena.expr(expr).span;
                self.expect_semicolon_asi()?;
                Ok(self.arena.alloc_stmt(StmtKind::ExprStmt(expr), span))
            }
            TokenKind::Import => {
                if !self.is_module || !at_top_level {
                    return Err(ParseError {
                        message: "Cannot use import statement outside a module-level context"
                            .into(),
                        span: self.cur().span,
                    });
                }
                self.parse_import()
            }
            TokenKind::Export => {
                if !self.is_module || !at_top_level {
                    return Err(ParseError {
                        message: "Cannot use export statement outside a module-level context"
                            .into(),
                        span: self.cur().span,
                    });
                }
                self.parse_export()
            }
            TokenKind::If => self.parse_if(),
            TokenKind::While => self.parse_while(),
            TokenKind::Do => self.parse_do_while(),
            TokenKind::For => self.parse_for(),
            TokenKind::Switch => self.parse_switch(),
            TokenKind::Throw => self.parse_throw(),
            TokenKind::Try => self.parse_try(),
            TokenKind::Return => self.parse_return(),
            TokenKind::Break => {
                let tok = self.advance();
                let label = if !self.cur().had_newline_before {
                    if let TokenKind::Ident(lbl) = self.cur().kind {
                        if self.is_disallowed_escaped_ident(self.cur()) {
                            return Err(ParseError {
                                message: "Keyword must not contain escaped characters".into(),
                                span: self.cur().span,
                            });
                        }
                        self.advance();
                        Some(lbl)
                    } else {
                        None
                    }
                } else {
                    None
                };
                self.expect_semicolon_asi()?;
                Ok(self.arena.alloc_stmt(StmtKind::Break(label), tok.span))
            }
            TokenKind::Continue => {
                let tok = self.advance();
                let label = if !self.cur().had_newline_before {
                    if let TokenKind::Ident(lbl) = self.cur().kind {
                        if self.is_disallowed_escaped_ident(self.cur()) {
                            return Err(ParseError {
                                message: "Keyword must not contain escaped characters".into(),
                                span: self.cur().span,
                            });
                        }
                        self.advance();
                        Some(lbl)
                    } else {
                        None
                    }
                } else {
                    None
                };
                self.expect_semicolon_asi()?;
                Ok(self.arena.alloc_stmt(StmtKind::Continue(label), tok.span))
            }
            _ => {
                let expr = self.parse_expression()?;
                let span = self.arena.expr(expr).span;
                self.expect_semicolon_asi()?;
                Ok(self.arena.alloc_stmt(StmtKind::ExprStmt(expr), span))
            }
        }
    }

    fn parse_block(&mut self) -> Result<StmtId, ParseError> {
        let start = self.expect(TokenKind::LBrace, "expected '{'")?.span;
        let mut stmts = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
            stmts.push(self.parse_statement()?);
        }
        let end = self.expect(TokenKind::RBrace, "expected '}'")?.span;
        Ok(self
            .arena
            .alloc_stmt(StmtKind::Block(stmts), start.merge(end)))
    }

    fn parse_binding_pattern(&mut self) -> Result<BindingPattern, ParseError> {
        self.enter_depth()?;
        let result = self.parse_binding_pattern_inner();
        self.depth -= 1;
        result
    }

    fn parse_binding_pattern_inner(&mut self) -> Result<BindingPattern, ParseError> {
        match self.cur().kind {
            TokenKind::Ident(atom) => {
                if self.is_disallowed_escaped_ident(self.cur()) {
                    return Err(ParseError {
                        message: "Keyword must not contain escaped characters".into(),
                        span: self.cur().span,
                    });
                }
                self.advance();
                Ok(BindingPattern::Ident(atom))
            }
            TokenKind::Yield if !self.in_generator => {
                self.advance();
                let atom = self.atoms.intern("yield");
                Ok(BindingPattern::Ident(atom))
            }
            TokenKind::Await if !self.in_async && !self.is_module && !self.in_class_initializer => {
                self.advance();
                let atom = self.atoms.intern("await");
                Ok(BindingPattern::Ident(atom))
            }
            TokenKind::LBracket => {
                self.advance();
                let mut elems = Vec::new();
                let mut rest = None;
                while !self.check(TokenKind::RBracket) && !self.check(TokenKind::Eof) {
                    if self.eat(TokenKind::Comma) {
                        elems.push(None);
                        continue;
                    }
                    if self.eat(TokenKind::DotDotDot) {
                        rest = Some(Box::new(self.parse_binding_pattern()?));
                        self.eat(TokenKind::Comma);
                        break;
                    }
                    let target = self.parse_binding_pattern()?;
                    let default = if self.eat(TokenKind::Assign) {
                        Some(self.parse_assignment()?)
                    } else {
                        None
                    };
                    elems.push(Some(BindingArrayElem { target, default }));
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(TokenKind::RBracket, "expected ']' in array pattern")?;
                Ok(BindingPattern::Array { elems, rest })
            }
            TokenKind::LBrace => {
                self.advance();
                let mut props = Vec::new();
                let mut rest = None;
                while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
                    if self.eat(TokenKind::DotDotDot) {
                        let (name, _) = self.expect_ident("expected rest binding identifier")?;
                        rest = Some(name);
                        self.eat(TokenKind::Comma);
                        break;
                    }
                    let key_token = self.cur();
                    let key = if self.eat(TokenKind::LBracket) {
                        let expr = self.parse_assignment()?;
                        self.expect(TokenKind::RBracket, "expected ']' in computed key")?;
                        PropKeyKind::Computed(expr)
                    } else {
                        PropKeyKind::Atom(self.parse_property_name()?)
                    };
                    let target = if self.eat(TokenKind::Colon) {
                        self.parse_binding_pattern()?
                    } else if let PropKeyKind::Atom(atom) = key {
                        if self.is_disallowed_escaped_ident(key_token) {
                            return Err(ParseError {
                                message: "Keyword must not contain escaped characters".into(),
                                span: key_token.span,
                            });
                        }
                        if !matches!(key_token.kind, TokenKind::Ident(_)) {
                            return Err(ParseError {
                                message: "expected ':' in object binding pattern".into(),
                                span: key_token.span,
                            });
                        }
                        BindingPattern::Ident(atom)
                    } else {
                        return Err(ParseError {
                            message: "expected ':' for computed binding property".into(),
                            span: self.cur().span,
                        });
                    };
                    let default = if self.eat(TokenKind::Assign) {
                        Some(self.parse_assignment()?)
                    } else {
                        None
                    };
                    props.push(BindingProp {
                        key,
                        target,
                        default,
                    });
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(TokenKind::RBrace, "expected '}' in object pattern")?;
                Ok(BindingPattern::Object { props, rest })
            }
            _ => Err(ParseError {
                message: "expected binding pattern".into(),
                span: self.cur().span,
            }),
        }
    }

    fn parse_var_decl(&mut self, kind: VarKind, expect_semi: bool) -> Result<StmtId, ParseError> {
        let start = self.advance().span;
        let mut decls = Vec::new();
        loop {
            let decl_start = self.cur().span;
            let pattern = self.parse_binding_pattern()?;
            let init = if self.eat(TokenKind::Assign) {
                Some(self.parse_assignment()?)
            } else {
                if kind == VarKind::Const && expect_semi {
                    return Err(ParseError {
                        message: "const declaration requires initializer".into(),
                        span: decl_start,
                    });
                }
                None
            };
            let decl_span = decl_start.merge(self.prev().span);
            decls.push(VarDeclarator {
                pattern,
                init,
                span: decl_span,
            });
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        let end = self.prev().span;
        if expect_semi {
            self.expect_semicolon_asi()?;
        }
        Ok(self
            .arena
            .alloc_stmt(StmtKind::VarDecl { kind, decls }, start.merge(end)))
    }

    fn parse_function_decl(&mut self, is_async: bool, start: Span) -> Result<StmtId, ParseError> {
        self.parse_function_decl_opt(is_async, start, true)
    }

    fn parse_function_decl_opt(
        &mut self,
        is_async: bool,
        start: Span,
        require_name: bool,
    ) -> Result<StmtId, ParseError> {
        self.expect(TokenKind::Function, "expected 'function'")?;
        let is_generator = self.eat(TokenKind::Star);
        let name = if let TokenKind::Ident(atom) = self.cur().kind {
            if self.is_disallowed_escaped_ident(self.cur()) {
                return Err(ParseError {
                    message: "Keyword must not contain escaped characters".into(),
                    span: self.cur().span,
                });
            }
            self.advance();
            Some(atom)
        } else if require_name {
            return Err(ParseError {
                message: "expected function name".into(),
                span: self.cur().span,
            });
        } else {
            None
        };
        let data =
            self.parse_function_params_and_body(name, start, is_async, is_generator, false, false)?;
        let span = data.span;
        Ok(self.arena.alloc_stmt(StmtKind::FunctionDecl(data), span))
    }

    fn parse_param_list(&mut self) -> Result<Vec<ParamSpec>, ParseError> {
        self.expect(TokenKind::LParen, "expected '('")?;
        let mut params = Vec::new();
        if !self.check(TokenKind::RParen) {
            loop {
                if self.eat(TokenKind::DotDotDot) {
                    let pattern = self.parse_binding_pattern()?;
                    params.push(ParamSpec {
                        pattern,
                        default: None,
                        is_rest: true,
                    });
                    if self.eat(TokenKind::Comma) {
                        return Err(ParseError {
                            message: "rest parameter may not have a trailing comma".into(),
                            span: self.prev().span,
                        });
                    }
                    break;
                }
                let pattern = self.parse_binding_pattern()?;
                let default = if self.eat(TokenKind::Assign) {
                    Some(self.parse_assignment()?)
                } else {
                    None
                };
                params.push(ParamSpec {
                    pattern,
                    default,
                    is_rest: false,
                });
                if !self.eat(TokenKind::Comma) || self.check(TokenKind::RParen) {
                    break;
                }
            }
        }
        self.expect(TokenKind::RParen, "expected ')'")?;
        Ok(params)
    }

    fn parse_function_params_and_body(
        &mut self,
        name: Option<AtomId>,
        start: Span,
        is_async: bool,
        is_generator: bool,
        is_method: bool,
        is_class_constructor: bool,
    ) -> Result<FunctionData, ParseError> {
        let saved_strict = self.strict;
        let saved_in_function = self.in_function;
        let saved_in_async = self.in_async;
        let saved_in_generator = self.in_generator;
        let saved_in_class_initializer = self.in_class_initializer;
        let saved_in_formals = self.in_formals;
        let saved_allow_super = self.allow_super;
        let saved_allow_super_call = self.allow_super_call;
        let saved_new_target = self.new_target_allowed;
        let saved_legacy = std::mem::take(&mut self.legacy_octal);
        self.in_function = true;
        self.in_async = is_async;
        self.in_generator = is_generator;
        self.in_class_initializer = false;
        self.in_formals = true;
        self.allow_super = is_method || is_class_constructor;
        self.allow_super_call = is_class_constructor;
        self.new_target_allowed = true;
        let result = (|| -> Result<FunctionData, ParseError> {
            let params = self.parse_param_list()?;
            self.in_formals = false;
            let (body, use_strict_directive) = self.parse_function_body_block()?;
            let end = self.arena.stmt(body).span;
            let strict = self.strict;
            let data = FunctionData {
                name,
                params,
                body,
                is_arrow: false,
                is_arrow_expr: false,
                is_async,
                is_generator,
                is_strict: strict,
                is_method,
                is_class_constructor,
                expr_body: None,
                span: start.merge(end),
            };
            if use_strict_directive && !params_are_simple(&data.params) {
                return Err(ParseError {
                    message:
                        "Illegal 'use strict' directive in function with non-simple parameter list"
                            .into(),
                    span: start,
                });
            }
            Validator::new(self.arena, self.atoms, strict).validate_function(&data)?;
            self.validate_scope_legacy()?;
            Ok(data)
        })();
        self.strict = saved_strict;
        self.in_function = saved_in_function;
        self.in_async = saved_in_async;
        self.in_generator = saved_in_generator;
        self.in_class_initializer = saved_in_class_initializer;
        self.in_formals = saved_in_formals;
        self.allow_super = saved_allow_super;
        self.allow_super_call = saved_allow_super_call;
        self.new_target_allowed = saved_new_target;
        self.legacy_octal = saved_legacy;
        result
    }

    fn expect_module_name(&mut self, message: &str) -> Result<(AtomId, Span), ParseError> {
        let span = self.cur().span;
        match self.parse_identifier_name_atom() {
            Some(atom) => Ok((atom, span)),
            None => Err(ParseError {
                message: message.into(),
                span,
            }),
        }
    }

    fn parse_identifier_name_atom(&mut self) -> Option<AtomId> {
        let atom = match self.cur().kind {
            TokenKind::Ident(atom) | TokenKind::String(atom) => {
                self.advance();
                atom
            }
            TokenKind::Let => self.eat_kw_atom("let"),
            TokenKind::Const => self.eat_kw_atom("const"),
            TokenKind::Var => self.eat_kw_atom("var"),
            TokenKind::Function => self.eat_kw_atom("function"),
            TokenKind::Return => self.eat_kw_atom("return"),
            TokenKind::If => self.eat_kw_atom("if"),
            TokenKind::Else => self.eat_kw_atom("else"),
            TokenKind::While => self.eat_kw_atom("while"),
            TokenKind::Do => self.eat_kw_atom("do"),
            TokenKind::For => self.eat_kw_atom("for"),
            TokenKind::In => self.eat_kw_atom("in"),
            TokenKind::InstanceOf => self.eat_kw_atom("instanceof"),
            TokenKind::Break => self.eat_kw_atom("break"),
            TokenKind::Continue => self.eat_kw_atom("continue"),
            TokenKind::Switch => self.eat_kw_atom("switch"),
            TokenKind::Case => self.eat_kw_atom("case"),
            TokenKind::Default => self.eat_kw_atom("default"),
            TokenKind::Throw => self.eat_kw_atom("throw"),
            TokenKind::Try => self.eat_kw_atom("try"),
            TokenKind::Catch => self.eat_kw_atom("catch"),
            TokenKind::Finally => self.eat_kw_atom("finally"),
            TokenKind::New => self.eat_kw_atom("new"),
            TokenKind::Delete => self.eat_kw_atom("delete"),
            TokenKind::Void => self.eat_kw_atom("void"),
            TokenKind::True => self.eat_kw_atom("true"),
            TokenKind::False => self.eat_kw_atom("false"),
            TokenKind::Null => self.eat_kw_atom("null"),
            TokenKind::Undefined => self.eat_kw_atom("undefined"),
            TokenKind::TypeOf => self.eat_kw_atom("typeof"),
            TokenKind::This => self.eat_kw_atom("this"),
            TokenKind::Class => self.eat_kw_atom("class"),
            TokenKind::Extends => self.eat_kw_atom("extends"),
            TokenKind::Super => self.eat_kw_atom("super"),
            TokenKind::Await => self.eat_kw_atom("await"),
            TokenKind::Yield => self.eat_kw_atom("yield"),
            TokenKind::Import => self.eat_kw_atom("import"),
            TokenKind::Export => self.eat_kw_atom("export"),
            _ => return None,
        };
        Some(atom)
    }

    fn validate_module_exports(&self, body: &[StmtId]) -> Result<(), ParseError> {
        let mut exported: Vec<(AtomId, Span)> = Vec::new();
        for &stmt_id in body {
            let stmt = self.arena.stmt(stmt_id);
            match &stmt.kind {
                StmtKind::ExportNamed {
                    decl, specifiers, ..
                } => {
                    if let Some(decl_id) = decl {
                        let decl_stmt = self.arena.stmt(*decl_id);
                        let mut names = Vec::new();
                        match &decl_stmt.kind {
                            StmtKind::VarDecl { decls, .. } => {
                                for d in decls {
                                    collect_binding_names(&d.pattern, &mut names);
                                }
                            }
                            StmtKind::FunctionDecl(data) => {
                                if let Some(name) = data.name {
                                    names.push(name);
                                }
                            }
                            StmtKind::ClassDecl(data) => {
                                if let Some(name) = data.name {
                                    names.push(name);
                                }
                            }
                            _ => {}
                        }
                        for name in names {
                            exported.push((name, decl_stmt.span));
                        }
                    }
                    for spec in specifiers {
                        exported.push((spec.exported, stmt.span));
                    }
                }
                StmtKind::ExportAll {
                    exported: Some(name),
                    ..
                } => exported.push((*name, stmt.span)),
                StmtKind::ExportAll { exported: None, .. } => {}
                StmtKind::ExportDefault(_) | StmtKind::ExportDefaultDecl(_) => {
                    exported.push((AtomId::DEFAULT, stmt.span));
                }
                _ => {}
            }
        }
        let mut seen: Vec<AtomId> = Vec::new();
        for (name, span) in exported {
            if seen.contains(&name) {
                return Err(ParseError {
                    message: format!("Duplicate export of '{}'", self.atoms.get(name)),
                    span,
                });
            }
            seen.push(name);
        }
        Ok(())
    }

    fn parse_import(&mut self) -> Result<StmtId, ParseError> {
        let start = self.advance().span;
        let mut specifiers = Vec::new();
        if let TokenKind::String(src) = self.cur().kind {
            let end = self.advance().span;
            self.eat_semicolon_asi();
            return Ok(self.arena.alloc_stmt(
                StmtKind::Import {
                    specifiers,
                    source: src,
                },
                start.merge(end),
            ));
        }
        loop {
            if self.eat(TokenKind::Star) {
                if !self.is_ident_text(self.cur(), "as") {
                    return Err(ParseError {
                        message: "expected 'as' after '*'".into(),
                        span: self.cur().span,
                    });
                }
                self.advance();
                let (local, _) = self.expect_ident("expected namespace identifier")?;
                specifiers.push(ImportSpecifier::Namespace(local));
            } else if self.eat(TokenKind::LBrace) {
                while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
                    let imported_token = self.cur();
                    let (imported, imported_span) =
                        self.expect_module_name("expected imported binding name")?;
                    let local = if self.is_ident_text(self.cur(), "as") {
                        self.advance();
                        self.expect_ident("expected local binding name")?.0
                    } else {
                        if imported == AtomId::DEFAULT
                            || !matches!(imported_token.kind, TokenKind::Ident(_))
                            || self.is_disallowed_escaped_ident(imported_token)
                        {
                            return Err(ParseError {
                                message: "expected local binding name".into(),
                                span: imported_span,
                            });
                        }
                        imported
                    };
                    specifiers.push(ImportSpecifier::Named { imported, local });
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(TokenKind::RBrace, "expected '}' in import")?;
            } else if let TokenKind::Ident(def) = self.cur().kind {
                if self.is_disallowed_escaped_ident(self.cur()) {
                    return Err(ParseError {
                        message: "Keyword must not contain escaped characters".into(),
                        span: self.cur().span,
                    });
                }
                self.advance();
                specifiers.push(ImportSpecifier::Default(def));
            }
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        if !self.is_ident_text(self.cur(), "from") {
            return Err(ParseError {
                message: "expected 'from' in import".into(),
                span: self.cur().span,
            });
        }
        self.advance();
        let TokenKind::String(source) = self.cur().kind else {
            return Err(ParseError {
                message: "expected module specifier string".into(),
                span: self.cur().span,
            });
        };
        let end = self.advance().span;
        self.eat_semicolon_asi();
        Ok(self
            .arena
            .alloc_stmt(StmtKind::Import { specifiers, source }, start.merge(end)))
    }

    fn parse_export(&mut self) -> Result<StmtId, ParseError> {
        let start = self.advance().span;
        if self.eat(TokenKind::Default) {
            let is_async_fn = self.is_ident_text(self.cur(), "async")
                && self.peek_at(1).kind == TokenKind::Function
                && !self.peek_at(1).had_newline_before;
            if self.check(TokenKind::Function) || is_async_fn {
                let fstart = if is_async_fn {
                    let s = self.cur().span;
                    self.advance();
                    s
                } else {
                    self.cur().span
                };
                let inner = self.parse_function_decl_opt(is_async_fn, fstart, false)?;
                let end = self.arena.stmt(inner).span;
                return Ok(self
                    .arena
                    .alloc_stmt(StmtKind::ExportDefaultDecl(inner), start.merge(end)));
            }
            if self.check(TokenKind::Class) {
                let data = self.parse_class(false)?;
                let span = data.span;
                let inner = self.arena.alloc_stmt(StmtKind::ClassDecl(data), span);
                return Ok(self
                    .arena
                    .alloc_stmt(StmtKind::ExportDefaultDecl(inner), start.merge(span)));
            }
            let expr = self.parse_assignment()?;
            let end = self.arena.expr(expr).span;
            self.eat_semicolon_asi();
            return Ok(self
                .arena
                .alloc_stmt(StmtKind::ExportDefault(expr), start.merge(end)));
        }
        if self.eat(TokenKind::Star) {
            let exported = if self.is_ident_text(self.cur(), "as") {
                self.advance();
                Some(self.expect_module_name("expected namespace export name")?.0)
            } else {
                None
            };
            if !self.is_ident_text(self.cur(), "from") {
                return Err(ParseError {
                    message: "expected 'from' in export *".into(),
                    span: self.cur().span,
                });
            }
            self.advance();
            let TokenKind::String(source) = self.cur().kind else {
                return Err(ParseError {
                    message: "expected module specifier string".into(),
                    span: self.cur().span,
                });
            };
            let end = self.advance().span;
            self.eat_semicolon_asi();
            return Ok(self
                .arena
                .alloc_stmt(StmtKind::ExportAll { exported, source }, start.merge(end)));
        }
        if self.eat(TokenKind::LBrace) {
            let mut specifiers = Vec::new();
            let mut string_locals = Vec::new();
            while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
                let local_token = self.cur();
                let (local, _) = self.expect_module_name("expected export binding name")?;
                if matches!(local_token.kind, TokenKind::String(_)) {
                    string_locals.push(local_token.span);
                }
                let exported = if self.is_ident_text(self.cur(), "as") {
                    self.advance();
                    self.expect_module_name("expected exported alias name")?.0
                } else {
                    local
                };
                specifiers.push(ExportSpecifier { local, exported });
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            let end = self
                .expect(TokenKind::RBrace, "expected '}' in export")?
                .span;
            let source = if self.is_ident_text(self.cur(), "from") {
                self.advance();
                let TokenKind::String(src) = self.cur().kind else {
                    return Err(ParseError {
                        message: "expected module specifier string".into(),
                        span: self.cur().span,
                    });
                };
                let src_end = self.advance().span;
                self.eat_semicolon_asi();
                let span = start.merge(src_end);
                return Ok(self.arena.alloc_stmt(
                    StmtKind::ExportNamed {
                        decl: None,
                        specifiers,
                        source: Some(src),
                    },
                    span,
                ));
            } else {
                if let Some(span) = string_locals.first().copied() {
                    return Err(ParseError {
                        message: "string module export name requires 'from'".into(),
                        span,
                    });
                }
                None
            };
            self.eat_semicolon_asi();
            return Ok(self.arena.alloc_stmt(
                StmtKind::ExportNamed {
                    decl: None,
                    specifiers,
                    source,
                },
                start.merge(end),
            ));
        }
        let decl = self.parse_statement()?;
        let end = self.arena.stmt(decl).span;
        Ok(self.arena.alloc_stmt(
            StmtKind::ExportNamed {
                decl: Some(decl),
                specifiers: Vec::new(),
                source: None,
            },
            start.merge(end),
        ))
    }

    fn parse_class_decl(&mut self) -> Result<StmtId, ParseError> {
        let data = self.parse_class(true)?;
        let span = data.span;
        Ok(self.arena.alloc_stmt(StmtKind::ClassDecl(data), span))
    }

    fn parse_class(&mut self, require_name: bool) -> Result<ClassData, ParseError> {
        let saved_strict = self.strict;
        let saved_legacy = std::mem::take(&mut self.legacy_octal);
        self.strict = true;
        let result = self.parse_class_body(require_name);
        self.strict = saved_strict;
        self.legacy_octal = saved_legacy;
        result
    }

    fn parse_class_body(&mut self, require_name: bool) -> Result<ClassData, ParseError> {
        let start = self.expect(TokenKind::Class, "expected 'class'")?.span;
        let name = if let TokenKind::Ident(atom) = self.cur().kind {
            if self.is_disallowed_escaped_ident(self.cur()) {
                return Err(ParseError {
                    message: "Keyword must not contain escaped characters".into(),
                    span: self.cur().span,
                });
            }
            self.advance();
            Some(atom)
        } else if require_name {
            return Err(ParseError {
                message: "expected class name".into(),
                span: self.cur().span,
            });
        } else {
            None
        };
        let super_class = if self.eat(TokenKind::Extends) {
            Some(self.parse_unary()?)
        } else {
            None
        };
        self.expect(TokenKind::LBrace, "expected '{' in class body")?;
        let mut constructor = None;
        let mut fields = Vec::new();
        let mut static_items = Vec::new();
        let mut members = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
            if self.eat(TokenKind::Semicolon) {
                continue;
            }
            let m_start = self.cur().span;
            if self.is_ident_text(self.cur(), "static") && self.peek_at(1).kind == TokenKind::LBrace
            {
                self.advance();
                let saved_in_function = self.in_function;
                let saved_in_async = self.in_async;
                let saved_in_generator = self.in_generator;
                let saved_class_init = self.in_class_initializer;
                let saved_allow_super = self.allow_super;
                let saved_allow_super_call = self.allow_super_call;
                let saved_new_target = self.new_target_allowed;
                self.in_function = false;
                self.in_async = false;
                self.in_generator = false;
                self.in_class_initializer = true;
                self.allow_super = true;
                self.allow_super_call = false;
                self.new_target_allowed = true;
                let block = self.parse_block();
                self.in_function = saved_in_function;
                self.in_async = saved_in_async;
                self.in_generator = saved_in_generator;
                self.in_class_initializer = saved_class_init;
                self.allow_super = saved_allow_super;
                self.allow_super_call = saved_allow_super_call;
                self.new_target_allowed = saved_new_target;
                static_items.push(ClassStaticItem::Block(block?));
                continue;
            }
            let mut is_static = false;
            if self.is_ident_text(self.cur(), "static")
                && !matches!(
                    self.peek_at(1).kind,
                    TokenKind::LParen
                        | TokenKind::Semicolon
                        | TokenKind::RBrace
                        | TokenKind::Assign
                )
            {
                is_static = true;
                self.advance();
            }
            let mut is_async = false;
            if self.is_ident_text(self.cur(), "async")
                && !matches!(
                    self.peek_at(1).kind,
                    TokenKind::LParen
                        | TokenKind::Semicolon
                        | TokenKind::RBrace
                        | TokenKind::Assign
                )
            {
                is_async = true;
                self.advance();
            }
            let is_generator = self.eat(TokenKind::Star);
            let mut kind = PropKind::Method;
            if !is_generator
                && self.is_ident_text(self.cur(), "get")
                && !matches!(
                    self.peek_at(1).kind,
                    TokenKind::LParen
                        | TokenKind::Semicolon
                        | TokenKind::RBrace
                        | TokenKind::Assign
                )
            {
                kind = PropKind::Get;
                self.advance();
            } else if !is_generator
                && self.is_ident_text(self.cur(), "set")
                && !matches!(
                    self.peek_at(1).kind,
                    TokenKind::LParen
                        | TokenKind::Semicolon
                        | TokenKind::RBrace
                        | TokenKind::Assign
                )
            {
                kind = PropKind::Set;
                self.advance();
            }
            let key = if self.eat(TokenKind::LBracket) {
                let expr = self.parse_assignment()?;
                self.expect(TokenKind::RBracket, "expected ']' in computed method name")?;
                PropKeyKind::Computed(expr)
            } else if let TokenKind::PrivateIdent(atom) = self.cur().kind {
                self.advance();
                PropKeyKind::Atom(atom)
            } else {
                PropKeyKind::Atom(self.parse_property_name()?)
            };
            if !is_generator
                && !is_async
                && kind == PropKind::Method
                && !self.check(TokenKind::LParen)
            {
                let init = if self.eat(TokenKind::Assign) {
                    let saved_in_function = self.in_function;
                    let saved_in_async = self.in_async;
                    let saved_in_generator = self.in_generator;
                    let saved_class_init = self.in_class_initializer;
                    let saved_allow_super = self.allow_super;
                    let saved_allow_super_call = self.allow_super_call;
                    let saved_new_target = self.new_target_allowed;
                    self.in_function = false;
                    self.in_async = false;
                    self.in_generator = false;
                    self.in_class_initializer = true;
                    self.allow_super = true;
                    self.allow_super_call = false;
                    self.new_target_allowed = true;
                    let init = self.parse_assignment();
                    self.in_function = saved_in_function;
                    self.in_async = saved_in_async;
                    self.in_generator = saved_in_generator;
                    self.in_class_initializer = saved_class_init;
                    self.allow_super = saved_allow_super;
                    self.allow_super_call = saved_allow_super_call;
                    self.new_target_allowed = saved_new_target;
                    Some(init?)
                } else {
                    None
                };
                let end = self.prev().span;
                self.expect_semicolon_asi()?;
                let field = ClassField {
                    key,
                    is_static,
                    init,
                    span: m_start.merge(end),
                };
                if is_static {
                    static_items.push(ClassStaticItem::Field(field));
                } else {
                    fields.push(field);
                }
                continue;
            }
            let is_class_ctor = !is_static
                && kind == PropKind::Method
                && matches!(&key, PropKeyKind::Atom(atom) if *atom == AtomId::CONSTRUCTOR);
            let func = self.parse_function_params_and_body(
                None,
                m_start,
                is_async,
                is_generator,
                !is_class_ctor,
                is_class_ctor,
            )?;
            let span = m_start.merge(func.span);
            if !is_static && kind == PropKind::Method {
                if let PropKeyKind::Atom(atom) = key {
                    if atom == AtomId::CONSTRUCTOR {
                        constructor = Some(func);
                        continue;
                    }
                }
            }
            members.push(ClassMember {
                key,
                kind,
                is_static,
                func,
                span,
            });
        }
        let end = self
            .expect(TokenKind::RBrace, "expected '}' after class body")?
            .span;
        let data = ClassData {
            name,
            super_class,
            constructor,
            fields,
            static_items,
            members,
            span: start.merge(end),
        };
        Validator::new(self.arena, self.atoms, true).validate_class(&data)?;
        self.validate_scope_legacy()?;
        Ok(data)
    }

    fn parse_if(&mut self) -> Result<StmtId, ParseError> {
        let start = self.advance().span;
        self.expect(TokenKind::LParen, "expected '(' after 'if'")?;
        let test = self.parse_expression()?;
        self.expect(TokenKind::RParen, "expected ')' after if condition")?;
        let consequent = self.parse_sub_statement()?;
        let alternate = if self.eat(TokenKind::Else) {
            Some(self.parse_sub_statement()?)
        } else {
            None
        };
        let end = alternate
            .map(|s| self.arena.stmt(s).span)
            .unwrap_or_else(|| self.arena.stmt(consequent).span);
        Ok(self.arena.alloc_stmt(
            StmtKind::If {
                test,
                consequent,
                alternate,
            },
            start.merge(end),
        ))
    }

    fn parse_while(&mut self) -> Result<StmtId, ParseError> {
        let start = self.advance().span;
        self.expect(TokenKind::LParen, "expected '(' after 'while'")?;
        let test = self.parse_expression()?;
        self.expect(TokenKind::RParen, "expected ')' after while condition")?;
        let body = self.parse_sub_statement()?;
        let end = self.arena.stmt(body).span;
        Ok(self
            .arena
            .alloc_stmt(StmtKind::While { test, body }, start.merge(end)))
    }

    fn parse_do_while(&mut self) -> Result<StmtId, ParseError> {
        let start = self.advance().span;
        let body = self.parse_sub_statement()?;
        self.expect(TokenKind::While, "expected 'while' after do body")?;
        self.expect(TokenKind::LParen, "expected '(' after 'while'")?;
        let test = self.parse_expression()?;
        let end = self
            .expect(TokenKind::RParen, "expected ')' after do-while condition")?
            .span;
        self.eat_semicolon_asi();
        Ok(self
            .arena
            .alloc_stmt(StmtKind::DoWhile { body, test }, start.merge(end)))
    }

    fn parse_for(&mut self) -> Result<StmtId, ParseError> {
        let start = self.advance().span;
        let is_await = if self.check(TokenKind::Await) {
            let await_tok = self.advance();
            let top_level_await = self.is_module && !self.in_function && !self.in_class_initializer;
            if !self.in_async && !top_level_await {
                return Err(ParseError {
                    message:
                        "for await is only valid in async functions and at the top level of modules"
                            .into(),
                    span: await_tok.span,
                });
            }
            true
        } else {
            false
        };
        self.expect(TokenKind::LParen, "expected '(' after 'for'")?;

        let saved_pos = self.pos;
        let var_kind = match self.cur().kind {
            TokenKind::Let => Some(VarKind::Let),
            TokenKind::Const => Some(VarKind::Const),
            TokenKind::Var => Some(VarKind::Var),
            _ => None,
        };
        if let Some(vk) = var_kind {
            self.advance();
            if matches!(
                self.cur().kind,
                TokenKind::Ident(_) | TokenKind::LBracket | TokenKind::LBrace
            ) {
                if let Ok(pattern) = self.parse_binding_pattern() {
                    if self.eat(TokenKind::In) {
                        if is_await {
                            return Err(ParseError {
                                message: "for await loop cannot use 'in'".into(),
                                span: self.prev().span,
                            });
                        }
                        let object = self.parse_expression()?;
                        self.expect(TokenKind::RParen, "expected ')' after for-in")?;
                        let body = self.parse_sub_statement()?;
                        let end = self.arena.stmt(body).span;
                        return Ok(self.arena.alloc_stmt(
                            StmtKind::ForIn {
                                var_kind: Some(vk),
                                target: pattern,
                                object,
                                body,
                            },
                            start.merge(end),
                        ));
                    } else if self.is_ident_text(self.cur(), "of") {
                        self.advance();
                        let iterable = self.parse_expression()?;
                        self.expect(TokenKind::RParen, "expected ')' after for-of")?;
                        let body = self.parse_sub_statement()?;
                        let end = self.arena.stmt(body).span;
                        return Ok(self.arena.alloc_stmt(
                            StmtKind::ForOf {
                                var_kind: Some(vk),
                                target: pattern,
                                iterable,
                                body,
                                is_await,
                            },
                            start.merge(end),
                        ));
                    }
                }
            }
            self.pos = saved_pos;
        } else {
            // Non-declaration for-in/for-of head: identifier, member
            // expression, or array/object assignment pattern. Parsing as an
            // assignment expression (with `in` disabled) lets the existing
            // destructuring-assignment lowering handle defaults, nested
            // patterns, rest, and member targets.
            let saved_expr_pos = self.pos;
            let saved_allow_in = self.allow_in;
            self.allow_in = false;
            let parsed = self.parse_assignment();
            self.allow_in = saved_allow_in;
            if let Ok(expr) = parsed {
                let valid_target = matches!(
                    self.arena.expr(expr).kind,
                    ExprKind::Ident(_)
                        | ExprKind::MemberProp { .. }
                        | ExprKind::MemberElem { .. }
                        | ExprKind::ArrayLiteral(_)
                        | ExprKind::ObjectLiteral(_)
                );
                if self.check(TokenKind::In) {
                    if is_await {
                        return Err(ParseError {
                            message: "for await loop cannot use 'in'".into(),
                            span: self.cur().span,
                        });
                    }
                    if !valid_target {
                        return Err(ParseError {
                            message: "invalid left-hand side in for-in loop".into(),
                            span: self.arena.expr(expr).span,
                        });
                    }
                    self.advance();
                    let object = self.parse_expression()?;
                    self.expect(TokenKind::RParen, "expected ')' after for-in")?;
                    let body = self.parse_sub_statement()?;
                    let end = self.arena.stmt(body).span;
                    return Ok(self.arena.alloc_stmt(
                        StmtKind::ForIn {
                            var_kind: None,
                            target: BindingPattern::Expr(expr),
                            object,
                            body,
                        },
                        start.merge(end),
                    ));
                }
                if self.is_ident_text(self.cur(), "of") {
                    if !valid_target {
                        return Err(ParseError {
                            message: "invalid left-hand side in for-of loop".into(),
                            span: self.arena.expr(expr).span,
                        });
                    }
                    self.advance();
                    let iterable = self.parse_expression()?;
                    self.expect(TokenKind::RParen, "expected ')' after for-of")?;
                    let body = self.parse_sub_statement()?;
                    let end = self.arena.stmt(body).span;
                    return Ok(self.arena.alloc_stmt(
                        StmtKind::ForOf {
                            var_kind: None,
                            target: BindingPattern::Expr(expr),
                            iterable,
                            body,
                            is_await,
                        },
                        start.merge(end),
                    ));
                }
            }
            self.pos = saved_expr_pos;
        }

        if is_await {
            return Err(ParseError {
                message: "for await requires a for-of loop".into(),
                span: start,
            });
        }

        let init = match self.cur().kind {
            TokenKind::Semicolon => {
                self.advance();
                None
            }
            TokenKind::Let => {
                let s = self.parse_var_decl(VarKind::Let, false)?;
                self.expect(TokenKind::Semicolon, "expected ';' in for loop")?;
                Some(s)
            }
            TokenKind::Const => {
                let s = self.parse_var_decl(VarKind::Const, false)?;
                self.expect(TokenKind::Semicolon, "expected ';' in for loop")?;
                Some(s)
            }
            TokenKind::Var => {
                let s = self.parse_var_decl(VarKind::Var, false)?;
                self.expect(TokenKind::Semicolon, "expected ';' in for loop")?;
                Some(s)
            }
            _ => {
                let expr = self.parse_expression()?;
                let span = self.arena.expr(expr).span;
                self.expect(TokenKind::Semicolon, "expected ';' in for loop")?;
                Some(self.arena.alloc_stmt(StmtKind::ExprStmt(expr), span))
            }
        };
        let test = if self.check(TokenKind::Semicolon) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.expect(TokenKind::Semicolon, "expected ';' after for condition")?;
        let update = if self.check(TokenKind::RParen) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.expect(TokenKind::RParen, "expected ')' after for clauses")?;
        let body = self.parse_sub_statement()?;
        let end = self.arena.stmt(body).span;
        Ok(self.arena.alloc_stmt(
            StmtKind::For {
                init,
                test,
                update,
                body,
            },
            start.merge(end),
        ))
    }

    fn parse_switch(&mut self) -> Result<StmtId, ParseError> {
        let start = self.advance().span;
        self.expect(TokenKind::LParen, "expected '(' after 'switch'")?;
        let discriminant = self.parse_expression()?;
        self.expect(TokenKind::RParen, "expected ')' after switch expression")?;
        self.expect(TokenKind::LBrace, "expected '{' in switch")?;
        let mut cases = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
            let test = if self.eat(TokenKind::Case) {
                Some(self.parse_expression()?)
            } else if self.eat(TokenKind::Default) {
                None
            } else {
                return Err(ParseError {
                    message: "expected 'case' or 'default' in switch".into(),
                    span: self.cur().span,
                });
            };
            self.expect(TokenKind::Colon, "expected ':' after switch label")?;
            let mut body = Vec::new();
            while !matches!(
                self.cur().kind,
                TokenKind::Case | TokenKind::Default | TokenKind::RBrace | TokenKind::Eof
            ) {
                body.push(self.parse_statement()?);
            }
            cases.push(SwitchCase { test, body });
        }
        let end = self
            .expect(TokenKind::RBrace, "expected '}' after switch")?
            .span;
        Ok(self.arena.alloc_stmt(
            StmtKind::Switch {
                discriminant,
                cases,
            },
            start.merge(end),
        ))
    }

    fn parse_throw(&mut self) -> Result<StmtId, ParseError> {
        let start = self.advance().span;
        if self.cur().had_newline_before {
            return Err(ParseError {
                message: "illegal newline after throw".into(),
                span: start,
            });
        }
        let expr = self.parse_expression()?;
        let end = self.arena.expr(expr).span;
        self.expect_semicolon_asi()?;
        Ok(self
            .arena
            .alloc_stmt(StmtKind::Throw(expr), start.merge(end)))
    }

    fn parse_try(&mut self) -> Result<StmtId, ParseError> {
        let start = self.advance().span;
        let block = self.parse_block()?;
        let mut catch_param = None;
        let mut catch_body = None;
        if self.eat(TokenKind::Catch) {
            if self.eat(TokenKind::LParen) {
                let (name, _) = self.expect_ident("expected catch binding name")?;
                catch_param = Some(name);
                self.expect(TokenKind::RParen, "expected ')' after catch parameter")?;
            }
            catch_body = Some(self.parse_block()?);
        }
        let finally_body = if self.eat(TokenKind::Finally) {
            Some(self.parse_block()?)
        } else {
            None
        };
        if catch_body.is_none() && finally_body.is_none() {
            return Err(ParseError {
                message: "missing catch or finally after try".into(),
                span: self.cur().span,
            });
        }
        let end = finally_body
            .or(catch_body)
            .map(|s| self.arena.stmt(s).span)
            .unwrap_or_else(|| self.arena.stmt(block).span);
        Ok(self.arena.alloc_stmt(
            StmtKind::Try {
                block,
                catch_param,
                catch_body,
                finally_body,
            },
            start.merge(end),
        ))
    }

    fn parse_return(&mut self) -> Result<StmtId, ParseError> {
        if !self.in_function {
            return Err(ParseError {
                message: "return statement is not allowed outside a function".into(),
                span: self.cur().span,
            });
        }
        let start = self.advance().span;
        if self.check(TokenKind::Semicolon)
            || self.check(TokenKind::RBrace)
            || self.check(TokenKind::Eof)
            || self.cur().had_newline_before
        {
            self.eat_semicolon_asi();
            return Ok(self.arena.alloc_stmt(StmtKind::Return(None), start));
        }
        let expr = self.parse_expression()?;
        let end = self.arena.expr(expr).span;
        self.expect_semicolon_asi()?;
        Ok(self
            .arena
            .alloc_stmt(StmtKind::Return(Some(expr)), start.merge(end)))
    }

    fn parse_expression(&mut self) -> Result<ExprId, ParseError> {
        let saved_allow_in = self.allow_in;
        self.allow_in = true;
        let result = self.parse_expression_inner();
        self.allow_in = saved_allow_in;
        result
    }

    fn parse_expression_inner(&mut self) -> Result<ExprId, ParseError> {
        let first = self.parse_assignment()?;
        if !self.check(TokenKind::Comma) {
            return Ok(first);
        }
        let mut exprs = vec![first];
        while self.eat(TokenKind::Comma) {
            exprs.push(self.parse_assignment()?);
        }
        let span = self
            .arena
            .expr(*exprs.first().unwrap())
            .span
            .merge(self.arena.expr(*exprs.last().unwrap()).span);
        Ok(self.arena.alloc_expr(ExprKind::Sequence(exprs), span))
    }

    fn try_parse_arrow_function(&mut self) -> Result<Option<ExprId>, ParseError> {
        let saved_pos = self.pos;
        let start = self.cur().span;
        let saved_strict = self.strict;
        let saved_in_function = self.in_function;
        let saved_in_async = self.in_async;
        let saved_in_generator = self.in_generator;
        let saved_in_class_initializer = self.in_class_initializer;
        let saved_in_formals = self.in_formals;
        let saved_new_target = self.new_target_allowed;
        let saved_legacy = std::mem::take(&mut self.legacy_octal);
        let mut is_async = false;
        if self.is_ident_text(self.cur(), "async")
            && matches!(
                self.peek_at(1).kind,
                TokenKind::Ident(_) | TokenKind::LParen
            )
            && !self.peek_at(1).had_newline_before
        {
            is_async = true;
            self.advance();
        }
        self.in_function = true;
        self.in_async = is_async;
        self.in_generator = false;
        self.in_class_initializer = false;
        self.in_formals = true;

        let parsed = (|| -> Result<Option<FunctionData>, ParseError> {
            let params: Vec<ParamSpec> = match self.cur().kind {
                TokenKind::Ident(atom) => {
                    if self.is_disallowed_escaped_ident(self.cur()) {
                        return Err(ParseError {
                            message: "Keyword must not contain escaped characters".into(),
                            span: self.cur().span,
                        });
                    }
                    self.advance();
                    if !self.check(TokenKind::Arrow) || self.cur().had_newline_before {
                        return Ok(None);
                    }
                    vec![ParamSpec {
                        pattern: BindingPattern::Ident(atom),
                        default: None,
                        is_rest: false,
                    }]
                }
                TokenKind::LParen => {
                    let Ok(ps) = self.parse_param_list() else {
                        return Ok(None);
                    };
                    if !self.check(TokenKind::Arrow) || self.cur().had_newline_before {
                        return Ok(None);
                    }
                    ps
                }
                _ => return Ok(None),
            };

            self.expect(TokenKind::Arrow, "expected '=>'")?;
            self.in_formals = false;
            let mut use_strict_directive = false;
            let data = if self.check(TokenKind::LBrace) {
                let (body, saw_strict) = self.parse_function_body_block()?;
                use_strict_directive = saw_strict;
                let end = self.arena.stmt(body).span;
                FunctionData {
                    name: None,
                    params,
                    body,
                    is_arrow: true,
                    is_arrow_expr: false,
                    is_async,
                    is_generator: false,
                    is_strict: self.strict,
                    is_method: false,
                    is_class_constructor: false,
                    expr_body: None,
                    span: start.merge(end),
                }
            } else {
                let expr = self.parse_assignment()?;
                let end = self.arena.expr(expr).span;
                let body = self.arena.alloc_stmt(StmtKind::Empty, end);
                FunctionData {
                    name: None,
                    params,
                    body,
                    is_arrow: true,
                    is_arrow_expr: true,
                    is_async,
                    is_generator: false,
                    is_strict: self.strict,
                    is_method: false,
                    is_class_constructor: false,
                    expr_body: Some(expr),
                    span: start.merge(end),
                }
            };
            if use_strict_directive && !params_are_simple(&data.params) {
                return Err(ParseError {
                    message:
                        "Illegal 'use strict' directive in function with non-simple parameter list"
                            .into(),
                    span: start,
                });
            }
            Validator::new(self.arena, self.atoms, self.strict).validate_function(&data)?;
            self.validate_scope_legacy()?;
            Ok(Some(data))
        })();

        self.strict = saved_strict;
        self.in_function = saved_in_function;
        self.in_async = saved_in_async;
        self.in_generator = saved_in_generator;
        self.in_class_initializer = saved_in_class_initializer;
        self.in_formals = saved_in_formals;
        self.new_target_allowed = saved_new_target;
        self.legacy_octal = saved_legacy;
        match parsed {
            Ok(Some(data)) => {
                let span = data.span;
                Ok(Some(self.arena.alloc_expr(ExprKind::Function(data), span)))
            }
            Ok(None) => {
                self.pos = saved_pos;
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    fn parse_assignment(&mut self) -> Result<ExprId, ParseError> {
        self.enter_depth()?;
        let result = self.parse_assignment_inner();
        self.depth -= 1;
        result
    }

    fn parse_assignment_inner(&mut self) -> Result<ExprId, ParseError> {
        if self.check(TokenKind::Yield) && self.in_generator {
            if self.in_formals {
                return Err(ParseError {
                    message: "yield expression is not allowed in formal parameters".into(),
                    span: self.cur().span,
                });
            }
            let start = self.advance().span;
            let delegate = !self.cur().had_newline_before && self.eat(TokenKind::Star);
            let arg = if !delegate
                && (self.check(TokenKind::Semicolon)
                    || self.check(TokenKind::RBrace)
                    || self.check(TokenKind::RParen)
                    || self.check(TokenKind::RBracket)
                    || self.check(TokenKind::Comma)
                    || self.check(TokenKind::Colon)
                    || self.check(TokenKind::Eof)
                    || self.cur().had_newline_before)
            {
                None
            } else {
                Some(self.parse_assignment()?)
            };
            let end = arg
                .map(|e| self.arena.expr(e).span)
                .unwrap_or_else(|| self.prev().span);
            return Ok(self
                .arena
                .alloc_expr(ExprKind::Yield { arg, delegate }, start.merge(end)));
        }

        if let Some(arrow) = self.try_parse_arrow_function()? {
            return Ok(arrow);
        }

        let left = self.parse_conditional()?;
        let op = match self.cur().kind {
            TokenKind::Assign => Some(AssignOp::Assign),
            TokenKind::PlusAssign => Some(AssignOp::AddAssign),
            TokenKind::MinusAssign => Some(AssignOp::SubAssign),
            TokenKind::StarAssign => Some(AssignOp::MulAssign),
            TokenKind::StarStarAssign => Some(AssignOp::PowAssign),
            TokenKind::SlashAssign => Some(AssignOp::DivAssign),
            TokenKind::PercentAssign => Some(AssignOp::ModAssign),
            TokenKind::BitAndAssign => Some(AssignOp::BitAndAssign),
            TokenKind::BitOrAssign => Some(AssignOp::BitOrAssign),
            TokenKind::BitXorAssign => Some(AssignOp::BitXorAssign),
            TokenKind::ShlAssign => Some(AssignOp::ShlAssign),
            TokenKind::ShrAssign => Some(AssignOp::ShrAssign),
            TokenKind::UShrAssign => Some(AssignOp::UShrAssign),
            TokenKind::AndAssign => Some(AssignOp::AndAssign),
            TokenKind::OrAssign => Some(AssignOp::OrAssign),
            TokenKind::NullishAssign => Some(AssignOp::NullishAssign),
            _ => None,
        };
        if let Some(op) = op {
            match self.arena.expr(left).kind {
                ExprKind::Ident(_) | ExprKind::MemberProp { .. } | ExprKind::MemberElem { .. } => {}
                ExprKind::ArrayLiteral(_) | ExprKind::ObjectLiteral(_)
                    if op == AssignOp::Assign => {}
                _ => {
                    return Err(ParseError {
                        message: "invalid assignment target".into(),
                        span: self.arena.expr(left).span,
                    });
                }
            }
            self.advance();
            let value = self.parse_assignment()?;
            let span = self
                .arena
                .expr(left)
                .span
                .merge(self.arena.expr(value).span);
            return Ok(self.arena.alloc_expr(
                ExprKind::Assign {
                    op,
                    target: left,
                    value,
                },
                span,
            ));
        }
        Ok(left)
    }

    fn parse_conditional(&mut self) -> Result<ExprId, ParseError> {
        let test = self.parse_binary_precedence(1)?;
        if self.eat(TokenKind::Question) {
            let consequent = self.parse_assignment()?;
            self.expect(TokenKind::Colon, "expected ':' in conditional expression")?;
            let alternate = self.parse_assignment()?;
            let span = self
                .arena
                .expr(test)
                .span
                .merge(self.arena.expr(alternate).span);
            return Ok(self.arena.alloc_expr(
                ExprKind::Conditional {
                    test,
                    consequent,
                    alternate,
                },
                span,
            ));
        }
        Ok(test)
    }

    fn parse_binary_precedence(&mut self, min_prec: u8) -> Result<ExprId, ParseError> {
        let mut left = self.parse_unary()?;
        while let Some((prec, right_assoc, op)) = infix_op(self.cur().kind) {
            if prec < min_prec {
                break;
            }
            if !self.allow_in && self.cur().kind == TokenKind::In {
                break;
            }
            self.advance();
            let next_min = if right_assoc { prec } else { prec + 1 };
            let right = self.parse_binary_precedence_nested(next_min)?;
            let span = self
                .arena
                .expr(left)
                .span
                .merge(self.arena.expr(right).span);
            left = match op {
                InfixOp::Binary(b) => self
                    .arena
                    .alloc_expr(ExprKind::Binary { op: b, left, right }, span),
                InfixOp::Logical(l) => self
                    .arena
                    .alloc_expr(ExprKind::Logical { op: l, left, right }, span),
            };
        }
        Ok(left)
    }

    fn parse_binary_precedence_nested(&mut self, min_prec: u8) -> Result<ExprId, ParseError> {
        self.enter_depth()?;
        let result = self.parse_binary_precedence(min_prec);
        self.depth -= 1;
        result
    }

    fn parse_unary(&mut self) -> Result<ExprId, ParseError> {
        self.parse_unary_inner()
    }

    fn parse_unary_nested(&mut self) -> Result<ExprId, ParseError> {
        self.enter_depth()?;
        let result = self.parse_unary_inner();
        self.depth -= 1;
        result
    }

    fn parse_unary_inner(&mut self) -> Result<ExprId, ParseError> {
        let start = self.cur().span;
        if self.check(TokenKind::Await) {
            let top_level_await = self.is_module && !self.in_function && !self.in_class_initializer;
            if self.in_async || top_level_await {
                if self.in_formals {
                    return Err(ParseError {
                        message: "await expression is not allowed in formal parameters".into(),
                        span: start,
                    });
                }
                self.advance();
                let expr = self.parse_unary_nested()?;
                let span = start.merge(self.arena.expr(expr).span);
                return Ok(self.arena.alloc_expr(ExprKind::Await(expr), span));
            }
            if self.is_module {
                return Err(ParseError {
                    message:
                        "await is only valid in async functions and at the top level of modules"
                            .into(),
                    span: start,
                });
            }
        }
        let unary_op = match self.cur().kind {
            TokenKind::Minus => Some(UnaryOp::Neg),
            TokenKind::Plus => Some(UnaryOp::Pos),
            TokenKind::Bang => Some(UnaryOp::Not),
            TokenKind::Tilde => Some(UnaryOp::BitNot),
            TokenKind::TypeOf => Some(UnaryOp::TypeOf),
            TokenKind::Void => Some(UnaryOp::Void),
            TokenKind::Delete => Some(UnaryOp::Delete),
            _ => None,
        };
        if let Some(op) = unary_op {
            self.advance();
            let expr = self.parse_unary_nested()?;
            let span = start.merge(self.arena.expr(expr).span);
            return Ok(self.arena.alloc_expr(ExprKind::Unary { op, expr }, span));
        }
        match self.cur().kind {
            TokenKind::PlusPlus => {
                self.advance();
                let target = self.parse_unary_nested()?;
                let span = start.merge(self.arena.expr(target).span);
                Ok(self.arena.alloc_expr(
                    ExprKind::Update {
                        op: UpdateOp::Inc,
                        prefix: true,
                        target,
                    },
                    span,
                ))
            }
            TokenKind::MinusMinus => {
                self.advance();
                let target = self.parse_unary_nested()?;
                let span = start.merge(self.arena.expr(target).span);
                Ok(self.arena.alloc_expr(
                    ExprKind::Update {
                        op: UpdateOp::Dec,
                        prefix: true,
                        target,
                    },
                    span,
                ))
            }
            TokenKind::New if self.peek_at(1).kind != TokenKind::Dot => self.parse_new(),
            _ => self.parse_postfix(),
        }
    }

    fn parse_new(&mut self) -> Result<ExprId, ParseError> {
        let start = self.advance().span;
        let mut callee = self.parse_primary()?;
        loop {
            match self.cur().kind {
                TokenKind::Dot => {
                    self.advance();
                    let prop = self.parse_property_name()?;
                    let end = self.prev().span;
                    let span = self.arena.expr(callee).span.merge(end);
                    callee = self.arena.alloc_expr(
                        ExprKind::MemberProp {
                            object: callee,
                            property: prop,
                            optional: false,
                        },
                        span,
                    );
                }
                TokenKind::LBracket => {
                    self.advance();
                    let index = self.parse_expression()?;
                    let end = self.expect(TokenKind::RBracket, "expected ']'")?.span;
                    let span = self.arena.expr(callee).span.merge(end);
                    callee = self.arena.alloc_expr(
                        ExprKind::MemberElem {
                            object: callee,
                            index,
                            optional: false,
                        },
                        span,
                    );
                }
                _ => break,
            }
        }
        let args = if self.check(TokenKind::LParen) {
            self.parse_call_args()?
        } else {
            Vec::new()
        };
        let end = self.prev().span;
        let expr = self
            .arena
            .alloc_expr(ExprKind::New { callee, args }, start.merge(end));
        self.parse_postfix_tail(expr)
    }

    fn parse_call_args(&mut self) -> Result<Vec<CallArg>, ParseError> {
        self.expect(TokenKind::LParen, "expected '('")?;
        let mut args = Vec::new();
        if !self.check(TokenKind::RParen) {
            loop {
                if self.eat(TokenKind::DotDotDot) {
                    args.push(CallArg::Spread(self.parse_assignment()?));
                } else {
                    args.push(CallArg::Expr(self.parse_assignment()?));
                }
                if !self.eat(TokenKind::Comma) || self.check(TokenKind::RParen) {
                    break;
                }
            }
        }
        self.expect(TokenKind::RParen, "expected ')' after arguments")?;
        Ok(args)
    }

    fn parse_postfix(&mut self) -> Result<ExprId, ParseError> {
        let expr = self.parse_primary()?;
        self.parse_postfix_tail(expr)
    }

    fn parse_postfix_tail(&mut self, mut expr: ExprId) -> Result<ExprId, ParseError> {
        loop {
            match self.cur().kind {
                TokenKind::LParen => {
                    let args = self.parse_call_args()?;
                    let end = self.prev().span;
                    let span = self.arena.expr(expr).span.merge(end);
                    expr = self.arena.alloc_expr(
                        ExprKind::Call {
                            callee: expr,
                            args,
                            optional: false,
                        },
                        span,
                    );
                }
                TokenKind::Dot => {
                    self.advance();
                    let prop_name = if let TokenKind::PrivateIdent(atom) = self.cur().kind {
                        self.advance();
                        atom
                    } else {
                        self.parse_property_name()?
                    };
                    let end = self.prev().span;
                    let span = self.arena.expr(expr).span.merge(end);
                    expr = self.arena.alloc_expr(
                        ExprKind::MemberProp {
                            object: expr,
                            property: prop_name,
                            optional: false,
                        },
                        span,
                    );
                }
                TokenKind::QuestionDot => {
                    self.advance();
                    if self.check(TokenKind::LParen) {
                        let args = self.parse_call_args()?;
                        let end = self.prev().span;
                        let span = self.arena.expr(expr).span.merge(end);
                        expr = self.arena.alloc_expr(
                            ExprKind::Call {
                                callee: expr,
                                args,
                                optional: true,
                            },
                            span,
                        );
                    } else if self.eat(TokenKind::LBracket) {
                        let index = self.parse_expression()?;
                        let end = self.expect(TokenKind::RBracket, "expected ']'")?.span;
                        let span = self.arena.expr(expr).span.merge(end);
                        expr = self.arena.alloc_expr(
                            ExprKind::MemberElem {
                                object: expr,
                                index,
                                optional: true,
                            },
                            span,
                        );
                    } else {
                        let prop_name = if let TokenKind::PrivateIdent(atom) = self.cur().kind {
                            self.advance();
                            atom
                        } else {
                            self.parse_property_name()?
                        };
                        let end = self.prev().span;
                        let span = self.arena.expr(expr).span.merge(end);
                        expr = self.arena.alloc_expr(
                            ExprKind::MemberProp {
                                object: expr,
                                property: prop_name,
                                optional: true,
                            },
                            span,
                        );
                    }
                }
                TokenKind::LBracket => {
                    self.advance();
                    let index = self.parse_expression()?;
                    let end = self.expect(TokenKind::RBracket, "expected ']'")?.span;
                    let span = self.arena.expr(expr).span.merge(end);
                    expr = self.arena.alloc_expr(
                        ExprKind::MemberElem {
                            object: expr,
                            index,
                            optional: false,
                        },
                        span,
                    );
                }
                TokenKind::TemplateNoSub { .. } | TokenKind::TemplateHead { .. } => {
                    let parts = self.parse_template_parts()?;
                    let span = self.arena.expr(expr).span.merge(parts.end);
                    expr = self.arena.alloc_expr(
                        ExprKind::TaggedTemplate {
                            tag: expr,
                            quasis: parts.quasis,
                            raw_quasis: parts.raw_quasis,
                            exprs: parts.exprs,
                        },
                        span,
                    );
                }
                TokenKind::PlusPlus if !self.cur().had_newline_before => {
                    let end = self.advance().span;
                    let span = self.arena.expr(expr).span.merge(end);
                    expr = self.arena.alloc_expr(
                        ExprKind::Update {
                            op: UpdateOp::Inc,
                            prefix: false,
                            target: expr,
                        },
                        span,
                    );
                    break;
                }
                TokenKind::MinusMinus if !self.cur().had_newline_before => {
                    let end = self.advance().span;
                    let span = self.arena.expr(expr).span.merge(end);
                    expr = self.arena.alloc_expr(
                        ExprKind::Update {
                            op: UpdateOp::Dec,
                            prefix: false,
                            target: expr,
                        },
                        span,
                    );
                    break;
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_property_name(&mut self) -> Result<AtomId, ParseError> {
        let tok = self.cur();
        match tok.kind {
            TokenKind::Int(i) => {
                self.advance();
                return Ok(self.atoms.intern(&i.to_string()));
            }
            TokenKind::Number(n) => {
                self.advance();
                return Ok(self.atoms.intern(&format!("{n}")));
            }
            _ => {}
        }
        self.parse_identifier_name_atom().ok_or(ParseError {
            message: "expected property name".into(),
            span: tok.span,
        })
    }

    fn eat_kw_atom(&mut self, kw: &str) -> AtomId {
        self.advance();
        self.atoms.intern(kw)
    }

    fn parse_primary(&mut self) -> Result<ExprId, ParseError> {
        let tok = self.cur();
        if self.is_ident_text(tok, "async") && self.peek_at(1).kind == TokenKind::Function {
            let start = self.advance().span;
            self.advance(); // function
            let is_generator = self.eat(TokenKind::Star);
            let name = match self.cur().kind {
                TokenKind::Ident(a) => {
                    if self.is_disallowed_escaped_ident(self.cur()) {
                        return Err(ParseError {
                            message: "Keyword must not contain escaped characters".into(),
                            span: self.cur().span,
                        });
                    }
                    self.advance();
                    Some(a)
                }
                _ => None,
            };
            let data =
                self.parse_function_params_and_body(name, start, true, is_generator, false, false)?;
            let span = data.span;
            return Ok(self.arena.alloc_expr(ExprKind::Function(data), span));
        }

        match tok.kind {
            TokenKind::Undefined => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::Undefined, tok.span))
            }
            TokenKind::Null => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::Null, tok.span))
            }
            TokenKind::True => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::Bool(true), tok.span))
            }
            TokenKind::False => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::Bool(false), tok.span))
            }
            TokenKind::Int(i) => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::Int(i), tok.span))
            }
            TokenKind::Number(n) => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::Number(n), tok.span))
            }
            TokenKind::BigInt(atom) => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::BigInt(atom), tok.span))
            }
            TokenKind::String(s) => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::String(s), tok.span))
            }
            TokenKind::Yield => {
                if self.in_generator {
                    return Err(ParseError {
                        message: "yield is not allowed as an identifier reference in generators"
                            .into(),
                        span: tok.span,
                    });
                }
                // Outside generators `yield` is a contextual identifier in
                // sloppy mode; the validator rejects it in strict mode.
                self.advance();
                let atom = self.atoms.intern("yield");
                Ok(self.arena.alloc_expr(ExprKind::Ident(atom), tok.span))
            }
            TokenKind::Await => {
                // Outside async functions and modules `await` is a
                // contextual identifier in scripts.
                self.advance();
                let atom = self.atoms.intern("await");
                Ok(self.arena.alloc_expr(ExprKind::Ident(atom), tok.span))
            }
            TokenKind::Let => {
                // In sloppy single-statement contexts `let` is an identifier
                // reference unless followed by a binding pattern.
                self.advance();
                let atom = self.atoms.intern("let");
                Ok(self.arena.alloc_expr(ExprKind::Ident(atom), tok.span))
            }
            TokenKind::RegExp { pattern, flags } => {
                self.advance();
                Ok(self
                    .arena
                    .alloc_expr(ExprKind::RegExp { pattern, flags }, tok.span))
            }
            TokenKind::TemplateNoSub { cooked, .. } => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::String(cooked), tok.span))
            }
            TokenKind::TemplateHead { .. } => {
                let parts = self.parse_template_parts()?;
                Ok(self.arena.alloc_expr(
                    ExprKind::TemplateLiteral {
                        quasis: parts.quasis,
                        exprs: parts.exprs,
                    },
                    tok.span.merge(parts.end),
                ))
            }
            TokenKind::This => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::This, tok.span))
            }
            TokenKind::Super => {
                self.advance();
                let is_call = self.check(TokenKind::LParen);
                if (is_call && !self.allow_super_call) || (!is_call && !self.allow_super) {
                    return Err(ParseError {
                        message: "'super' keyword unexpected here".into(),
                        span: tok.span,
                    });
                }
                Ok(self.arena.alloc_expr(ExprKind::Super, tok.span))
            }
            TokenKind::Ident(atom) => {
                if self.is_disallowed_escaped_ident(tok) {
                    return Err(ParseError {
                        message: "Keyword must not contain escaped characters".into(),
                        span: tok.span,
                    });
                }
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::Ident(atom), tok.span))
            }
            TokenKind::PrivateIdent(atom) if self.peek_at(1).kind == TokenKind::In => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::String(atom), tok.span))
            }
            TokenKind::New if self.peek_at(1).kind == TokenKind::Dot => {
                let start = self.advance().span;
                if !self.new_target_allowed {
                    return Err(ParseError {
                        message: "new.target is only valid inside functions".into(),
                        span: start,
                    });
                }
                self.advance(); // '.'
                let tok = self.cur();
                if let TokenKind::Ident(atom) = tok.kind {
                    if !tok.escaped_ident && atom == self.atoms.intern("target") {
                        let end = self.advance().span;
                        return Ok(self.arena.alloc_expr(ExprKind::NewTarget, start.merge(end)));
                    }
                }
                Err(ParseError {
                    message: "expected 'target' after 'new.'".into(),
                    span: tok.span,
                })
            }
            TokenKind::Import if self.peek_at(1).kind == TokenKind::Dot => {
                if !self.is_module {
                    return Err(ParseError {
                        message: "import.meta is only valid in modules".into(),
                        span: tok.span,
                    });
                }
                let start = self.advance().span;
                self.advance(); // '.'
                let tok = self.cur();
                if let TokenKind::Ident(atom) = tok.kind {
                    if !tok.escaped_ident && atom == self.atoms.intern("meta") {
                        let end = self.advance().span;
                        return Ok(self
                            .arena
                            .alloc_expr(ExprKind::ImportMeta, start.merge(end)));
                    }
                }
                Err(ParseError {
                    message: "expected 'meta' after 'import.'".into(),
                    span: tok.span,
                })
            }
            TokenKind::Import if self.peek_at(1).kind == TokenKind::LParen => {
                let start = self.advance().span;
                self.advance(); // '('
                let spec = self.parse_assignment()?;
                let end = self
                    .expect(TokenKind::RParen, "expected ')' after import()")?
                    .span;
                Ok(self
                    .arena
                    .alloc_expr(ExprKind::ImportCall(spec), start.merge(end)))
            }
            TokenKind::LParen => {
                self.advance();
                let expr = self.parse_expression()?;
                self.expect(TokenKind::RParen, "expected ')'")?;
                Ok(expr)
            }
            TokenKind::LBracket => self.parse_array_literal(),
            TokenKind::LBrace => self.parse_object_literal(),
            TokenKind::Function => {
                let start = self.advance().span;
                let is_generator = self.eat(TokenKind::Star);
                let name = match self.cur().kind {
                    TokenKind::Ident(a) => {
                        if self.is_disallowed_escaped_ident(self.cur()) {
                            return Err(ParseError {
                                message: "Keyword must not contain escaped characters".into(),
                                span: self.cur().span,
                            });
                        }
                        self.advance();
                        Some(a)
                    }
                    _ => None,
                };
                let data = self.parse_function_params_and_body(
                    name,
                    start,
                    false,
                    is_generator,
                    false,
                    false,
                )?;
                let span = data.span;
                Ok(self.arena.alloc_expr(ExprKind::Function(data), span))
            }
            TokenKind::Class => {
                let data = self.parse_class(false)?;
                let span = data.span;
                Ok(self.arena.alloc_expr(ExprKind::Class(data), span))
            }
            _ => Err(ParseError {
                message: format!("unexpected token {:?}", tok.kind),
                span: tok.span,
            }),
        }
    }

    fn parse_template_parts(&mut self) -> Result<TemplateParts, ParseError> {
        match self.cur().kind {
            TokenKind::TemplateNoSub { cooked, raw } => {
                let end = self.advance().span;
                Ok(TemplateParts {
                    quasis: vec![cooked],
                    raw_quasis: vec![raw],
                    exprs: Vec::new(),
                    end,
                })
            }
            TokenKind::TemplateHead { cooked, raw } => {
                self.advance();
                let mut quasis = vec![cooked];
                let mut raw_quasis = vec![raw];
                let mut exprs = Vec::new();
                loop {
                    exprs.push(self.parse_expression()?);
                    match self.cur().kind {
                        TokenKind::TemplateMiddle { cooked, raw } => {
                            self.advance();
                            quasis.push(cooked);
                            raw_quasis.push(raw);
                        }
                        TokenKind::TemplateTail { cooked, raw } => {
                            let end = self.advance().span;
                            quasis.push(cooked);
                            raw_quasis.push(raw);
                            return Ok(TemplateParts {
                                quasis,
                                raw_quasis,
                                exprs,
                                end,
                            });
                        }
                        _ => {
                            return Err(ParseError {
                                message: "expected template continuation".into(),
                                span: self.cur().span,
                            });
                        }
                    }
                }
            }
            _ => Err(ParseError {
                message: "expected template literal".into(),
                span: self.cur().span,
            }),
        }
    }

    fn parse_array_literal(&mut self) -> Result<ExprId, ParseError> {
        let start = self.advance().span;
        let saved_allow_in = self.allow_in;
        self.allow_in = true;
        let mut elements = Vec::new();
        while !self.check(TokenKind::RBracket) && !self.check(TokenKind::Eof) {
            if self.eat(TokenKind::Comma) {
                elements.push(ArrayElem::Hole);
                continue;
            }
            if self.eat(TokenKind::DotDotDot) {
                elements.push(ArrayElem::Spread(self.parse_assignment()?));
            } else {
                elements.push(ArrayElem::Expr(self.parse_assignment()?));
            }
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.allow_in = saved_allow_in;
        let end = self.expect(TokenKind::RBracket, "expected ']'")?.span;
        Ok(self
            .arena
            .alloc_expr(ExprKind::ArrayLiteral(elements), start.merge(end)))
    }

    fn parse_object_literal(&mut self) -> Result<ExprId, ParseError> {
        let start = self.advance().span;
        let saved_allow_in = self.allow_in;
        self.allow_in = true;
        let mut props = Vec::new();
        while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
            let prop_start = self.cur().span;
            if self.eat(TokenKind::DotDotDot) {
                let value = self.parse_assignment()?;
                let span = prop_start.merge(self.arena.expr(value).span);
                props.push(ObjectProp {
                    key: PropKeyKind::Atom(AtomId::EMPTY),
                    kind: PropKind::Spread,
                    value,
                    span,
                });
                if !self.eat(TokenKind::Comma) {
                    break;
                }
                continue;
            }

            let mut is_async = false;
            if self.is_ident_text(self.cur(), "async")
                && !matches!(
                    self.peek_at(1).kind,
                    TokenKind::Colon | TokenKind::Comma | TokenKind::RBrace | TokenKind::LParen
                )
            {
                is_async = true;
                self.advance();
            }

            let is_generator = self.eat(TokenKind::Star);

            let mut prop_kind = PropKind::Init;
            if !is_generator {
                if let TokenKind::Ident(atom) = self.cur().kind {
                    let text = self.atoms.get(atom);
                    if !self.cur().escaped_ident
                        && (text == "get" || text == "set")
                        && !matches!(
                            self.peek_at(1).kind,
                            TokenKind::Colon
                                | TokenKind::Comma
                                | TokenKind::RBrace
                                | TokenKind::LParen
                        )
                    {
                        prop_kind = if text == "get" {
                            PropKind::Get
                        } else {
                            PropKind::Set
                        };
                        self.advance();
                    }
                }
            }

            let key_token = self.cur();
            let key = if self.eat(TokenKind::LBracket) {
                let expr = self.parse_assignment()?;
                self.expect(TokenKind::RBracket, "expected ']' in computed property")?;
                PropKeyKind::Computed(expr)
            } else {
                PropKeyKind::Atom(self.parse_property_name()?)
            };

            let value =
                if prop_kind != PropKind::Init || is_generator || self.check(TokenKind::LParen) {
                    if prop_kind == PropKind::Init {
                        prop_kind = PropKind::Method;
                    }
                    let data = self.parse_function_params_and_body(
                        None,
                        prop_start,
                        is_async,
                        is_generator,
                        true,
                        false,
                    )?;
                    let span = data.span;
                    self.arena.alloc_expr(ExprKind::Function(data), span)
                } else if self.eat(TokenKind::Colon) {
                    self.parse_assignment()?
                } else if let PropKeyKind::Atom(atom) = key {
                    if self.is_disallowed_escaped_ident(key_token) {
                        return Err(ParseError {
                            message: "Keyword must not contain escaped characters".into(),
                            span: key_token.span,
                        });
                    }
                    if !matches!(key_token.kind, TokenKind::Ident(_)) {
                        return Err(ParseError {
                            message: "expected ':' in object literal".into(),
                            span: key_token.span,
                        });
                    }
                    let ident_expr = self.arena.alloc_expr(ExprKind::Ident(atom), prop_start);
                    if self.eat(TokenKind::Assign) {
                        let def_val = self.parse_assignment()?;
                        let span = prop_start.merge(self.arena.expr(def_val).span);
                        self.arena.alloc_expr(
                            ExprKind::Assign {
                                op: AssignOp::Assign,
                                target: ident_expr,
                                value: def_val,
                            },
                            span,
                        )
                    } else {
                        ident_expr
                    }
                } else {
                    return Err(ParseError {
                        message: "expected ':' for computed property".into(),
                        span: self.cur().span,
                    });
                };
            let span = prop_start.merge(self.arena.expr(value).span);
            props.push(ObjectProp {
                key,
                kind: prop_kind,
                value,
                span,
            });
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.allow_in = saved_allow_in;
        let end = self.expect(TokenKind::RBrace, "expected '}'")?.span;
        Ok(self
            .arena
            .alloc_expr(ExprKind::ObjectLiteral(props), start.merge(end)))
    }
}

struct TemplateParts {
    quasis: Vec<AtomId>,
    raw_quasis: Vec<AtomId>,
    exprs: Vec<ExprId>,
    end: Span,
}

enum InfixOp {
    Binary(BinaryOp),
    Logical(LogicalOp),
}

fn infix_op(kind: TokenKind) -> Option<(u8, bool, InfixOp)> {
    match kind {
        TokenKind::Nullish => Some((1, false, InfixOp::Logical(LogicalOp::Nullish))),
        TokenKind::Or => Some((2, false, InfixOp::Logical(LogicalOp::Or))),
        TokenKind::And => Some((3, false, InfixOp::Logical(LogicalOp::And))),
        TokenKind::BitOr => Some((4, false, InfixOp::Binary(BinaryOp::BitOr))),
        TokenKind::BitXor => Some((5, false, InfixOp::Binary(BinaryOp::BitXor))),
        TokenKind::BitAnd => Some((6, false, InfixOp::Binary(BinaryOp::BitAnd))),
        TokenKind::Eq => Some((7, false, InfixOp::Binary(BinaryOp::Eq))),
        TokenKind::NotEq => Some((7, false, InfixOp::Binary(BinaryOp::NotEq))),
        TokenKind::StrictEq => Some((7, false, InfixOp::Binary(BinaryOp::StrictEq))),
        TokenKind::StrictNotEq => Some((7, false, InfixOp::Binary(BinaryOp::StrictNotEq))),
        TokenKind::Lt => Some((8, false, InfixOp::Binary(BinaryOp::Lt))),
        TokenKind::Le => Some((8, false, InfixOp::Binary(BinaryOp::Le))),
        TokenKind::Gt => Some((8, false, InfixOp::Binary(BinaryOp::Gt))),
        TokenKind::Ge => Some((8, false, InfixOp::Binary(BinaryOp::Ge))),
        TokenKind::In => Some((8, false, InfixOp::Binary(BinaryOp::In))),
        TokenKind::InstanceOf => Some((8, false, InfixOp::Binary(BinaryOp::InstanceOf))),
        TokenKind::Shl => Some((9, false, InfixOp::Binary(BinaryOp::Shl))),
        TokenKind::Shr => Some((9, false, InfixOp::Binary(BinaryOp::Shr))),
        TokenKind::UShr => Some((9, false, InfixOp::Binary(BinaryOp::UShr))),
        TokenKind::Plus => Some((10, false, InfixOp::Binary(BinaryOp::Add))),
        TokenKind::Minus => Some((10, false, InfixOp::Binary(BinaryOp::Sub))),
        TokenKind::Star => Some((11, false, InfixOp::Binary(BinaryOp::Mul))),
        TokenKind::Slash => Some((11, false, InfixOp::Binary(BinaryOp::Div))),
        TokenKind::Percent => Some((11, false, InfixOp::Binary(BinaryOp::Mod))),
        TokenKind::StarStar => Some((12, true, InfixOp::Binary(BinaryOp::Pow))),
        _ => None,
    }
}

const STRICT_RESERVED_WORDS: [&str; 9] = [
    "implements",
    "interface",
    "let",
    "package",
    "private",
    "protected",
    "public",
    "static",
    "yield",
];

fn is_reserved_word_text(text: &str) -> bool {
    matches!(
        text,
        "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "import"
            | "in"
            | "instanceof"
            | "new"
            | "null"
            | "return"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
    )
}

fn params_are_simple(params: &[ParamSpec]) -> bool {
    params
        .iter()
        .all(|p| !p.is_rest && p.default.is_none() && matches!(p.pattern, BindingPattern::Ident(_)))
}

fn collect_binding_names(pattern: &BindingPattern, out: &mut Vec<AtomId>) {
    match pattern {
        BindingPattern::Ident(a) => out.push(*a),
        BindingPattern::Expr(_) => {}
        BindingPattern::Array { elems, rest } => {
            for e in elems.iter().flatten() {
                collect_binding_names(&e.target, out);
            }
            if let Some(r) = rest {
                collect_binding_names(r, out);
            }
        }
        BindingPattern::Object { props, rest } => {
            for p in props {
                collect_binding_names(&p.target, out);
            }
            if let Some(r) = rest {
                out.push(*r);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopeMode {
    Script,
    Module,
    FunctionBody,
    Block,
}

struct RedeclarationValidator<'a> {
    arena: &'a AstArena,
    atoms: &'a AtomTable,
}

impl<'a> RedeclarationValidator<'a> {
    fn new(arena: &'a AstArena, atoms: &'a AtomTable) -> Self {
        Self { arena, atoms }
    }

    fn duplicate_error(&self, atom: AtomId, span: Span) -> ParseError {
        ParseError {
            message: format!(
                "Identifier '{}' has already been declared",
                self.atoms.get(atom)
            ),
            span,
        }
    }

    fn later_span(a: Span, b: Span) -> Span {
        if a.start >= b.start {
            a
        } else {
            b
        }
    }

    fn validate_program(
        &self,
        body: &[StmtId],
        is_module: bool,
        strict: bool,
    ) -> Result<(), ParseError> {
        let mode = if is_module {
            ScopeMode::Module
        } else {
            ScopeMode::Script
        };
        self.validate_scope(body, mode, strict, &[], None)?;
        Ok(())
    }

    fn insert_lexical(
        &self,
        lexicals: &mut Vec<(AtomId, Span, bool)>,
        atom: AtomId,
        span: Span,
        is_function: bool,
        strict: bool,
    ) -> Result<(), ParseError> {
        if let Some(&(_, existing_span, existing_is_function)) =
            lexicals.iter().find(|&&(existing, _, _)| existing == atom)
        {
            if existing_is_function && is_function && !strict {
                return Ok(());
            }
            return Err(self.duplicate_error(atom, Self::later_span(existing_span, span)));
        }
        lexicals.push((atom, span, is_function));
        Ok(())
    }

    fn check_lexical_var_conflicts(
        &self,
        lexicals: &[(AtomId, Span, bool)],
        vars: &[(AtomId, Span)],
    ) -> Result<(), ParseError> {
        for &(lex_atom, lex_span, _) in lexicals {
            for &(var_atom, var_span) in vars {
                if lex_atom == var_atom {
                    return Err(
                        self.duplicate_error(lex_atom, Self::later_span(lex_span, var_span))
                    );
                }
            }
        }
        Ok(())
    }

    fn validate_scope(
        &self,
        stmts: &[StmtId],
        mode: ScopeMode,
        strict: bool,
        params: &[AtomId],
        catch_param: Option<(AtomId, Span)>,
    ) -> Result<Vec<(AtomId, Span)>, ParseError> {
        let mut lexicals: Vec<(AtomId, Span, bool)> = Vec::new();
        let mut vars: Vec<(AtomId, Span)> = Vec::new();
        for &stmt_id in stmts {
            self.process_direct_stmt(stmt_id, mode, strict, &mut lexicals, &mut vars)?;
        }
        for &(atom, lex_span, _) in &lexicals {
            if params.contains(&atom) {
                return Err(self.duplicate_error(atom, lex_span));
            }
            if let Some((catch_atom, catch_span)) = catch_param {
                if catch_atom == atom {
                    return Err(self.duplicate_error(atom, Self::later_span(catch_span, lex_span)));
                }
            }
            for &(var_atom, var_span) in &vars {
                if var_atom == atom {
                    return Err(self.duplicate_error(atom, Self::later_span(lex_span, var_span)));
                }
            }
        }
        Ok(vars)
    }

    fn process_direct_stmt(
        &self,
        stmt_id: StmtId,
        mode: ScopeMode,
        strict: bool,
        lexicals: &mut Vec<(AtomId, Span, bool)>,
        vars: &mut Vec<(AtomId, Span)>,
    ) -> Result<(), ParseError> {
        let stmt = self.arena.stmt(stmt_id);
        match &stmt.kind {
            StmtKind::VarDecl { kind, decls } => {
                let is_lexical = matches!(kind, VarKind::Let | VarKind::Const);
                for decl in decls {
                    self.visit_binding_pattern(&decl.pattern, strict)?;
                    if let Some(init) = decl.init {
                        self.visit_expr(init, strict)?;
                    }
                    let mut names = Vec::new();
                    collect_binding_names(&decl.pattern, &mut names);
                    for atom in names {
                        if is_lexical {
                            self.insert_lexical(lexicals, atom, decl.span, false, strict)?;
                        } else {
                            vars.push((atom, decl.span));
                        }
                    }
                }
                Ok(())
            }
            StmtKind::FunctionDecl(data) => {
                let lexical = matches!(mode, ScopeMode::Block | ScopeMode::Module);
                if let Some(name) = data.name {
                    if lexical {
                        self.insert_lexical(lexicals, name, data.span, true, strict)?;
                    } else {
                        vars.push((name, data.span));
                    }
                }
                self.validate_function(data, strict)
            }
            StmtKind::ClassDecl(data) => {
                if let Some(name) = data.name {
                    self.insert_lexical(lexicals, name, data.span, false, strict)?;
                }
                self.validate_class(data)
            }
            StmtKind::Import { specifiers, .. } => {
                for spec in specifiers {
                    let local = match spec {
                        ImportSpecifier::Namespace(l)
                        | ImportSpecifier::Default(l)
                        | ImportSpecifier::Named { local: l, .. } => *l,
                    };
                    self.insert_lexical(lexicals, local, stmt.span, false, strict)?;
                }
                Ok(())
            }
            StmtKind::ExportNamed { decl, .. } => {
                if let Some(decl) = decl {
                    self.process_direct_stmt(*decl, mode, strict, lexicals, vars)?;
                }
                Ok(())
            }
            StmtKind::ExportDefaultDecl(inner) => {
                self.process_direct_stmt(*inner, mode, strict, lexicals, vars)
            }
            StmtKind::ExportDefault(expr) => self.visit_expr(*expr, strict),
            StmtKind::ExportAll { .. } => Ok(()),
            _ => {
                let nested = self.validate_nested_stmt(stmt_id, strict)?;
                vars.extend(nested);
                Ok(())
            }
        }
    }

    fn validate_nested_stmt(
        &self,
        stmt_id: StmtId,
        strict: bool,
    ) -> Result<Vec<(AtomId, Span)>, ParseError> {
        let stmt = self.arena.stmt(stmt_id);
        let span = stmt.span;
        match &stmt.kind {
            StmtKind::Empty => Ok(Vec::new()),
            StmtKind::Block(stmts) => {
                self.validate_scope(stmts, ScopeMode::Block, strict, &[], None)
            }
            StmtKind::VarDecl { kind, decls } => {
                let is_lexical = matches!(kind, VarKind::Let | VarKind::Const);
                let mut vars = Vec::new();
                for decl in decls {
                    self.visit_binding_pattern(&decl.pattern, strict)?;
                    if let Some(init) = decl.init {
                        self.visit_expr(init, strict)?;
                    }
                    if !is_lexical {
                        let mut names = Vec::new();
                        collect_binding_names(&decl.pattern, &mut names);
                        for atom in names {
                            vars.push((atom, decl.span));
                        }
                    }
                }
                Ok(vars)
            }
            StmtKind::ExprStmt(expr) | StmtKind::Throw(expr) => {
                self.visit_expr(*expr, strict)?;
                Ok(Vec::new())
            }
            StmtKind::If {
                test,
                consequent,
                alternate,
            } => {
                self.visit_expr(*test, strict)?;
                let mut vars = self.validate_nested_stmt(*consequent, strict)?;
                if let Some(alt) = alternate {
                    vars.extend(self.validate_nested_stmt(*alt, strict)?);
                }
                Ok(vars)
            }
            StmtKind::While { test, body } | StmtKind::DoWhile { body, test } => {
                self.visit_expr(*test, strict)?;
                self.validate_nested_stmt(*body, strict)
            }
            StmtKind::With { object, body } => {
                self.visit_expr(*object, strict)?;
                self.validate_nested_stmt(*body, strict)
            }
            StmtKind::For {
                init,
                test,
                update,
                body,
            } => {
                let mut vars = Vec::new();
                let mut loop_lexicals: Vec<(AtomId, Span, bool)> = Vec::new();
                if let Some(init) = init {
                    let init_stmt = self.arena.stmt(*init);
                    match &init_stmt.kind {
                        StmtKind::VarDecl {
                            kind: VarKind::Let | VarKind::Const,
                            decls,
                        } => {
                            for decl in decls {
                                self.visit_binding_pattern(&decl.pattern, strict)?;
                                if let Some(init_expr) = decl.init {
                                    self.visit_expr(init_expr, strict)?;
                                }
                                let mut names = Vec::new();
                                collect_binding_names(&decl.pattern, &mut names);
                                for atom in names {
                                    self.insert_lexical(
                                        &mut loop_lexicals,
                                        atom,
                                        decl.span,
                                        false,
                                        strict,
                                    )?;
                                }
                            }
                        }
                        _ => vars.extend(self.validate_nested_stmt(*init, strict)?),
                    }
                }
                if let Some(test) = test {
                    self.visit_expr(*test, strict)?;
                }
                if let Some(update) = update {
                    self.visit_expr(*update, strict)?;
                }
                let body_vars = self.validate_nested_stmt(*body, strict)?;
                self.check_lexical_var_conflicts(&loop_lexicals, &body_vars)?;
                vars.extend(body_vars);
                Ok(vars)
            }
            StmtKind::ForIn {
                var_kind,
                target,
                object,
                body,
            } => {
                self.visit_expr(*object, strict)?;
                self.validate_for_in_of_target(*var_kind, target, span, strict, body)
            }
            StmtKind::ForOf {
                var_kind,
                target,
                iterable,
                body,
                ..
            } => {
                self.visit_expr(*iterable, strict)?;
                self.validate_for_in_of_target(*var_kind, target, span, strict, body)
            }
            StmtKind::Switch {
                discriminant,
                cases,
            } => {
                self.visit_expr(*discriminant, strict)?;
                let mut flat = Vec::new();
                for case in cases {
                    if let Some(test) = case.test {
                        self.visit_expr(test, strict)?;
                    }
                    flat.extend(case.body.iter().copied());
                }
                self.validate_scope(&flat, ScopeMode::Block, strict, &[], None)
            }
            StmtKind::Try {
                block,
                catch_param,
                catch_body,
                finally_body,
            } => {
                let mut vars = self.validate_nested_stmt(*block, strict)?;
                if let Some(body) = catch_body {
                    let body_stmt = self.arena.stmt(*body);
                    if let StmtKind::Block(stmts) = &body_stmt.kind {
                        vars.extend(self.validate_scope(
                            stmts,
                            ScopeMode::Block,
                            strict,
                            &[],
                            catch_param.map(|atom| (atom, span)),
                        )?);
                    } else {
                        vars.extend(self.validate_nested_stmt(*body, strict)?);
                    }
                }
                if let Some(body) = finally_body {
                    vars.extend(self.validate_nested_stmt(*body, strict)?);
                }
                Ok(vars)
            }
            StmtKind::Return(expr) => {
                if let Some(expr) = expr {
                    self.visit_expr(*expr, strict)?;
                }
                Ok(Vec::new())
            }
            StmtKind::Break(_) | StmtKind::Continue(_) => Ok(Vec::new()),
            StmtKind::Labeled { body, .. } => self.validate_nested_stmt(*body, strict),
            StmtKind::FunctionDecl(data) => {
                self.validate_function(data, strict)?;
                Ok(data
                    .name
                    .map(|name| vec![(name, data.span)])
                    .unwrap_or_default())
            }
            StmtKind::ClassDecl(data) => {
                self.validate_class(data)?;
                Ok(Vec::new())
            }
            StmtKind::Import { .. }
            | StmtKind::ExportNamed { .. }
            | StmtKind::ExportAll { .. }
            | StmtKind::ExportDefault(_)
            | StmtKind::ExportDefaultDecl(_) => Ok(Vec::new()),
        }
    }

    fn validate_for_in_of_target(
        &self,
        var_kind: Option<VarKind>,
        target: &BindingPattern,
        span: Span,
        strict: bool,
        body: &StmtId,
    ) -> Result<Vec<(AtomId, Span)>, ParseError> {
        let mut vars = Vec::new();
        let mut loop_lexicals: Vec<(AtomId, Span, bool)> = Vec::new();
        match var_kind {
            Some(VarKind::Let | VarKind::Const) => {
                self.visit_binding_pattern(target, strict)?;
                let mut names = Vec::new();
                collect_binding_names(target, &mut names);
                for atom in names {
                    self.insert_lexical(&mut loop_lexicals, atom, span, false, strict)?;
                }
            }
            Some(VarKind::Var) => {
                self.visit_binding_pattern(target, strict)?;
                let mut names = Vec::new();
                collect_binding_names(target, &mut names);
                for atom in names {
                    vars.push((atom, span));
                }
            }
            None => self.visit_binding_pattern(target, strict)?,
        }
        let body_vars = self.validate_nested_stmt(*body, strict)?;
        self.check_lexical_var_conflicts(&loop_lexicals, &body_vars)?;
        vars.extend(body_vars);
        Ok(vars)
    }

    fn visit_binding_pattern(
        &self,
        pattern: &BindingPattern,
        strict: bool,
    ) -> Result<(), ParseError> {
        match pattern {
            BindingPattern::Ident(_) => Ok(()),
            BindingPattern::Expr(expr) => self.visit_expr(*expr, strict),
            BindingPattern::Array { elems, rest } => {
                for elem in elems.iter().flatten() {
                    self.visit_binding_pattern(&elem.target, strict)?;
                    if let Some(default) = elem.default {
                        self.visit_expr(default, strict)?;
                    }
                }
                if let Some(rest) = rest {
                    self.visit_binding_pattern(rest, strict)?;
                }
                Ok(())
            }
            BindingPattern::Object { props, .. } => {
                for prop in props {
                    if let PropKeyKind::Computed(expr) = &prop.key {
                        self.visit_expr(*expr, strict)?;
                    }
                    self.visit_binding_pattern(&prop.target, strict)?;
                    if let Some(default) = prop.default {
                        self.visit_expr(default, strict)?;
                    }
                }
                Ok(())
            }
        }
    }

    fn validate_function(
        &self,
        data: &FunctionData,
        inherited_strict: bool,
    ) -> Result<(), ParseError> {
        let strict = inherited_strict || data.is_strict;
        let mut param_names = Vec::new();
        for param in &data.params {
            self.visit_binding_pattern(&param.pattern, strict)?;
            if let Some(default) = param.default {
                self.visit_expr(default, strict)?;
            }
            collect_binding_names(&param.pattern, &mut param_names);
        }
        if data.is_arrow_expr {
            if let Some(expr) = data.expr_body {
                self.visit_expr(expr, strict)?;
            }
            return Ok(());
        }
        let body = self.arena.stmt(data.body);
        if let StmtKind::Block(stmts) = &body.kind {
            self.validate_scope(stmts, ScopeMode::FunctionBody, strict, &param_names, None)?;
        } else {
            self.validate_nested_stmt(data.body, strict)?;
        }
        Ok(())
    }

    fn validate_class(&self, data: &ClassData) -> Result<(), ParseError> {
        if let Some(expr) = data.super_class {
            self.visit_expr(expr, true)?;
        }
        for field in &data.fields {
            if let PropKeyKind::Computed(expr) = &field.key {
                self.visit_expr(*expr, true)?;
            }
            if let Some(init) = field.init {
                self.visit_expr(init, true)?;
            }
        }
        for item in &data.static_items {
            match item {
                ClassStaticItem::Field(field) => {
                    if let PropKeyKind::Computed(expr) = &field.key {
                        self.visit_expr(*expr, true)?;
                    }
                    if let Some(init) = field.init {
                        self.visit_expr(init, true)?;
                    }
                }
                ClassStaticItem::Block(block) => {
                    let stmt = self.arena.stmt(*block);
                    if let StmtKind::Block(stmts) = &stmt.kind {
                        self.validate_scope(stmts, ScopeMode::FunctionBody, true, &[], None)?;
                    } else {
                        self.validate_nested_stmt(*block, true)?;
                    }
                }
            }
        }
        for member in &data.members {
            if let PropKeyKind::Computed(expr) = &member.key {
                self.visit_expr(*expr, true)?;
            }
            self.validate_function(&member.func, true)?;
        }
        if let Some(ctor) = &data.constructor {
            self.validate_function(ctor, true)?;
        }
        Ok(())
    }

    fn visit_expr(&self, expr_id: ExprId, strict: bool) -> Result<(), ParseError> {
        let expr = self.arena.expr(expr_id);
        match &expr.kind {
            ExprKind::Undefined
            | ExprKind::Null
            | ExprKind::Bool(_)
            | ExprKind::Int(_)
            | ExprKind::Number(_)
            | ExprKind::BigInt(_)
            | ExprKind::String(_)
            | ExprKind::RegExp { .. }
            | ExprKind::This
            | ExprKind::Super
            | ExprKind::NewTarget
            | ExprKind::ImportMeta
            | ExprKind::Ident(_) => Ok(()),
            ExprKind::Await(inner) => self.visit_expr(*inner, strict),
            ExprKind::Yield { arg, .. } => {
                if let Some(arg) = arg {
                    self.visit_expr(*arg, strict)?;
                }
                Ok(())
            }
            ExprKind::ImportCall(spec) => self.visit_expr(*spec, strict),
            ExprKind::TemplateLiteral { exprs, .. } => {
                for expr in exprs {
                    self.visit_expr(*expr, strict)?;
                }
                Ok(())
            }
            ExprKind::TaggedTemplate { tag, exprs, .. } => {
                self.visit_expr(*tag, strict)?;
                for expr in exprs {
                    self.visit_expr(*expr, strict)?;
                }
                Ok(())
            }
            ExprKind::Binary { left, right, .. } | ExprKind::Logical { left, right, .. } => {
                let mut spine = Vec::new();
                let mut current = *left;
                spine.push(*right);
                while let ExprKind::Binary { left, right, .. }
                | ExprKind::Logical { left, right, .. } = &self.arena.expr(current).kind
                {
                    spine.push(*right);
                    current = *left;
                }
                self.visit_expr(current, strict)?;
                for right in spine.into_iter().rev() {
                    self.visit_expr(right, strict)?;
                }
                Ok(())
            }
            ExprKind::Unary { expr, .. } => self.visit_expr(*expr, strict),
            ExprKind::Assign { target, value, .. } => {
                self.visit_expr(*target, strict)?;
                self.visit_expr(*value, strict)
            }
            ExprKind::Update { target, .. } => self.visit_expr(*target, strict),
            ExprKind::Conditional {
                test,
                consequent,
                alternate,
            } => {
                self.visit_expr(*test, strict)?;
                self.visit_expr(*consequent, strict)?;
                self.visit_expr(*alternate, strict)
            }
            ExprKind::Sequence(exprs) => {
                for expr in exprs {
                    self.visit_expr(*expr, strict)?;
                }
                Ok(())
            }
            ExprKind::Call { callee, args, .. } | ExprKind::New { callee, args } => {
                self.visit_expr(*callee, strict)?;
                for arg in args {
                    match arg {
                        CallArg::Expr(expr) | CallArg::Spread(expr) => {
                            self.visit_expr(*expr, strict)?;
                        }
                    }
                }
                Ok(())
            }
            ExprKind::MemberProp { object, .. } => self.visit_expr(*object, strict),
            ExprKind::MemberElem { object, index, .. } => {
                self.visit_expr(*object, strict)?;
                self.visit_expr(*index, strict)
            }
            ExprKind::ObjectLiteral(props) => {
                for prop in props {
                    if let PropKeyKind::Computed(expr) = &prop.key {
                        self.visit_expr(*expr, strict)?;
                    }
                    self.visit_expr(prop.value, strict)?;
                }
                Ok(())
            }
            ExprKind::ArrayLiteral(elems) => {
                for elem in elems {
                    match elem {
                        ArrayElem::Hole => {}
                        ArrayElem::Expr(expr) | ArrayElem::Spread(expr) => {
                            self.visit_expr(*expr, strict)?;
                        }
                    }
                }
                Ok(())
            }
            ExprKind::Function(data) => self.validate_function(data, strict),
            ExprKind::Class(data) => self.validate_class(data),
        }
    }
}

struct Validator<'a> {
    arena: &'a AstArena,
    atoms: &'a AtomTable,
    strict: bool,
}

impl<'a> Validator<'a> {
    fn new(arena: &'a AstArena, atoms: &'a AtomTable, strict: bool) -> Self {
        Self {
            arena,
            atoms,
            strict,
        }
    }

    fn is_strict_reserved(&self, atom: AtomId) -> bool {
        let name = self.atoms.get(atom);
        STRICT_RESERVED_WORDS.contains(&name)
    }

    fn check_binding_name(&self, atom: AtomId, span: Span) -> Result<(), ParseError> {
        if !self.strict {
            return Ok(());
        }
        let name = self.atoms.get(atom);
        if name == "eval" || name == "arguments" {
            return Err(ParseError {
                message: format!("Binding '{name}' in strict mode is not allowed"),
                span,
            });
        }
        if self.is_strict_reserved(atom) {
            return Err(ParseError {
                message: format!("Unexpected strict mode reserved word '{name}'"),
                span,
            });
        }
        Ok(())
    }

    fn check_reference_name(&self, atom: AtomId, span: Span) -> Result<(), ParseError> {
        if self.strict && self.is_strict_reserved(atom) {
            let name = self.atoms.get(atom);
            return Err(ParseError {
                message: format!("Unexpected strict mode reserved word '{name}'"),
                span,
            });
        }
        Ok(())
    }

    fn check_assigned_ident(&self, atom: AtomId, span: Span) -> Result<(), ParseError> {
        if self.strict {
            let name = self.atoms.get(atom);
            if name == "eval" || name == "arguments" {
                return Err(ParseError {
                    message: format!("Assignment to '{name}' in strict mode is not allowed"),
                    span,
                });
            }
            if self.is_strict_reserved(atom) {
                return Err(ParseError {
                    message: format!("Unexpected strict mode reserved word '{name}'"),
                    span,
                });
            }
        }
        Ok(())
    }

    fn check_label_name(&self, atom: AtomId, span: Span) -> Result<(), ParseError> {
        if self.strict && self.is_strict_reserved(atom) {
            let name = self.atoms.get(atom);
            return Err(ParseError {
                message: format!("Unexpected strict mode reserved word '{name}'"),
                span,
            });
        }
        Ok(())
    }

    fn validate_stmts(&self, stmts: &[StmtId]) -> Result<(), ParseError> {
        for &stmt in stmts {
            self.validate_stmt(stmt)?;
        }
        Ok(())
    }

    fn validate_class_field(&self, field: &ClassField) -> Result<(), ParseError> {
        if let PropKeyKind::Computed(expr) = &field.key {
            self.validate_expr(*expr)?;
        }
        if let Some(init) = field.init {
            self.validate_expr(init)?;
        }
        Ok(())
    }

    fn validate_class(&self, data: &ClassData) -> Result<(), ParseError> {
        if let Some(name) = data.name {
            self.check_binding_name(name, data.span)?;
        }
        if let Some(expr) = data.super_class {
            self.validate_expr(expr)?;
        }
        for field in &data.fields {
            self.validate_class_field(field)?;
        }
        for item in &data.static_items {
            match item {
                ClassStaticItem::Field(field) => self.validate_class_field(field)?,
                ClassStaticItem::Block(block) => self.validate_stmt(*block)?,
            }
        }
        for member in &data.members {
            if let PropKeyKind::Computed(expr) = &member.key {
                self.validate_expr(*expr)?;
            }
        }
        Ok(())
    }

    fn validate_function(&self, data: &FunctionData) -> Result<(), ParseError> {
        if let Some(name) = data.name {
            self.check_binding_name(name, data.span)?;
        }
        let simple_params = params_are_simple(&data.params);
        let mut seen: Vec<AtomId> = Vec::new();
        for param in &data.params {
            self.validate_binding(&param.pattern, data.span)?;
            if let Some(default) = param.default {
                self.validate_expr(default)?;
            }
            let mut names = Vec::new();
            collect_binding_names(&param.pattern, &mut names);
            for name in names {
                if (self.strict || !simple_params || data.is_arrow) && seen.contains(&name) {
                    return Err(ParseError {
                        message: "Duplicate parameter name not allowed in this context".into(),
                        span: data.span,
                    });
                }
                seen.push(name);
            }
        }
        if data.is_arrow_expr {
            if let Some(expr) = data.expr_body {
                self.validate_expr(expr)?;
            }
        } else {
            self.validate_stmt(data.body)?;
        }
        Ok(())
    }

    fn validate_binding(&self, pattern: &BindingPattern, span: Span) -> Result<(), ParseError> {
        match pattern {
            BindingPattern::Ident(atom) => self.check_binding_name(*atom, span),
            BindingPattern::Expr(_) => Err(ParseError {
                message: "invalid binding pattern".into(),
                span,
            }),
            BindingPattern::Array { elems, rest } => {
                for elem in elems.iter().flatten() {
                    self.validate_binding(&elem.target, span)?;
                    if let Some(default) = elem.default {
                        self.validate_expr(default)?;
                    }
                }
                if let Some(rest) = rest {
                    self.validate_binding(rest, span)?;
                }
                Ok(())
            }
            BindingPattern::Object { props, rest } => {
                for prop in props {
                    if let PropKeyKind::Computed(expr) = &prop.key {
                        self.validate_expr(*expr)?;
                    }
                    self.validate_binding(&prop.target, span)?;
                    if let Some(default) = prop.default {
                        self.validate_expr(default)?;
                    }
                }
                if let Some(rest) = rest {
                    self.check_binding_name(*rest, span)?;
                }
                Ok(())
            }
        }
    }

    fn validate_assign_target(&self, expr_id: ExprId) -> Result<(), ParseError> {
        let expr = self.arena.expr(expr_id);
        match &expr.kind {
            ExprKind::Ident(atom) => self.check_assigned_ident(*atom, expr.span),
            ExprKind::MemberProp { object, .. } => self.validate_expr(*object),
            ExprKind::MemberElem { object, index, .. } => {
                self.validate_expr(*object)?;
                self.validate_expr(*index)
            }
            ExprKind::ArrayLiteral(elems) => {
                for elem in elems {
                    match elem {
                        ArrayElem::Hole => {}
                        ArrayElem::Expr(e) | ArrayElem::Spread(e) => {
                            self.validate_assign_target(*e)?;
                        }
                    }
                }
                Ok(())
            }
            ExprKind::ObjectLiteral(props) => {
                for prop in props {
                    if let PropKeyKind::Computed(expr) = &prop.key {
                        self.validate_expr(*expr)?;
                    }
                    match prop.kind {
                        PropKind::Init | PropKind::Spread => {
                            self.validate_assign_target(prop.value)?;
                        }
                        _ => {}
                    }
                }
                Ok(())
            }
            ExprKind::Assign {
                op: AssignOp::Assign,
                target,
                value,
            } => {
                self.validate_assign_target(*target)?;
                self.validate_expr(*value)
            }
            _ => self.validate_expr(expr_id),
        }
    }

    fn validate_stmt(&self, stmt_id: StmtId) -> Result<(), ParseError> {
        let stmt = self.arena.stmt(stmt_id);
        let span = stmt.span;
        match &stmt.kind {
            StmtKind::Empty => Ok(()),
            StmtKind::Block(stmts) => self.validate_stmts(stmts),
            StmtKind::VarDecl { decls, .. } => {
                for decl in decls {
                    self.validate_binding(&decl.pattern, decl.span)?;
                    if let Some(init) = decl.init {
                        self.validate_expr(init)?;
                    }
                }
                Ok(())
            }
            StmtKind::ExprStmt(expr) => self.validate_expr(*expr),
            StmtKind::If {
                test,
                consequent,
                alternate,
            } => {
                self.validate_expr(*test)?;
                self.validate_stmt(*consequent)?;
                if let Some(alt) = alternate {
                    self.validate_stmt(*alt)?;
                }
                Ok(())
            }
            StmtKind::While { test, body } | StmtKind::DoWhile { test, body } => {
                self.validate_expr(*test)?;
                self.validate_stmt(*body)
            }
            StmtKind::With { object, body } => {
                self.validate_expr(*object)?;
                self.validate_stmt(*body)
            }
            StmtKind::For {
                init,
                test,
                update,
                body,
            } => {
                if let Some(init) = init {
                    self.validate_stmt(*init)?;
                }
                if let Some(test) = test {
                    self.validate_expr(*test)?;
                }
                if let Some(update) = update {
                    self.validate_expr(*update)?;
                }
                self.validate_stmt(*body)
            }
            StmtKind::ForIn {
                var_kind,
                target,
                object,
                body,
            } => {
                if var_kind.is_some() {
                    self.validate_binding(target, span)?;
                } else {
                    self.validate_assignment_pattern(target, span)?;
                }
                self.validate_expr(*object)?;
                self.validate_stmt(*body)
            }
            StmtKind::ForOf {
                var_kind,
                target,
                iterable,
                body,
                ..
            } => {
                if var_kind.is_some() {
                    self.validate_binding(target, span)?;
                } else {
                    self.validate_assignment_pattern(target, span)?;
                }
                self.validate_expr(*iterable)?;
                self.validate_stmt(*body)
            }
            StmtKind::Switch {
                discriminant,
                cases,
            } => {
                self.validate_expr(*discriminant)?;
                for case in cases {
                    if let Some(test) = case.test {
                        self.validate_expr(test)?;
                    }
                    self.validate_stmts(&case.body)?;
                }
                Ok(())
            }
            StmtKind::Throw(expr) => self.validate_expr(*expr),
            StmtKind::Try {
                block,
                catch_param,
                catch_body,
                finally_body,
            } => {
                self.validate_stmt(*block)?;
                if let Some(param) = catch_param {
                    self.check_binding_name(*param, span)?;
                }
                if let Some(body) = catch_body {
                    self.validate_stmt(*body)?;
                }
                if let Some(body) = finally_body {
                    self.validate_stmt(*body)?;
                }
                Ok(())
            }
            StmtKind::Return(expr) => {
                if let Some(expr) = expr {
                    self.validate_expr(*expr)?;
                }
                Ok(())
            }
            StmtKind::Break(label) | StmtKind::Continue(label) => {
                if let Some(label) = label {
                    self.check_label_name(*label, span)?;
                }
                Ok(())
            }
            StmtKind::Labeled { label, body } => {
                self.check_label_name(*label, span)?;
                self.validate_stmt(*body)
            }
            StmtKind::FunctionDecl(_) | StmtKind::ClassDecl(_) => Ok(()),
            StmtKind::Import { specifiers, .. } => {
                for spec in specifiers {
                    let local = match spec {
                        ImportSpecifier::Namespace(l)
                        | ImportSpecifier::Default(l)
                        | ImportSpecifier::Named { local: l, .. } => *l,
                    };
                    self.check_binding_name(local, span)?;
                }
                Ok(())
            }
            StmtKind::ExportNamed {
                decl,
                specifiers,
                source,
            } => {
                if let Some(decl) = decl {
                    self.validate_stmt(*decl)?;
                }
                for spec in specifiers {
                    if source.is_none() {
                        self.check_reference_name(spec.local, span)?;
                    }
                }
                Ok(())
            }
            StmtKind::ExportAll { .. } => Ok(()),
            StmtKind::ExportDefault(expr) => self.validate_expr(*expr),
            StmtKind::ExportDefaultDecl(inner) => self.validate_stmt(*inner),
        }
    }

    fn validate_assignment_pattern(
        &self,
        pattern: &BindingPattern,
        span: Span,
    ) -> Result<(), ParseError> {
        match pattern {
            BindingPattern::Ident(atom) => self.check_assigned_ident(*atom, span),
            BindingPattern::Expr(expr) => self.validate_assign_target(*expr),
            BindingPattern::Array { elems, rest } => {
                for elem in elems.iter().flatten() {
                    self.validate_assignment_pattern(&elem.target, span)?;
                    if let Some(default) = elem.default {
                        self.validate_expr(default)?;
                    }
                }
                if let Some(rest) = rest {
                    self.validate_assignment_pattern(rest, span)?;
                }
                Ok(())
            }
            BindingPattern::Object { props, rest } => {
                for prop in props {
                    if let PropKeyKind::Computed(expr) = &prop.key {
                        self.validate_expr(*expr)?;
                    }
                    self.validate_assignment_pattern(&prop.target, span)?;
                    if let Some(default) = prop.default {
                        self.validate_expr(default)?;
                    }
                }
                if let Some(rest) = rest {
                    self.check_assigned_ident(*rest, span)?;
                }
                Ok(())
            }
        }
    }

    fn validate_expr(&self, expr_id: ExprId) -> Result<(), ParseError> {
        let expr = self.arena.expr(expr_id);
        let span = expr.span;
        match &expr.kind {
            ExprKind::Undefined
            | ExprKind::Null
            | ExprKind::Bool(_)
            | ExprKind::Int(_)
            | ExprKind::Number(_)
            | ExprKind::BigInt(_)
            | ExprKind::String(_)
            | ExprKind::RegExp { .. }
            | ExprKind::This
            | ExprKind::Super
            | ExprKind::NewTarget
            | ExprKind::ImportMeta => Ok(()),
            ExprKind::Ident(atom) => self.check_reference_name(*atom, span),
            ExprKind::Await(inner) => self.validate_expr(*inner),
            ExprKind::Yield { arg, .. } => {
                if let Some(arg) = arg {
                    self.validate_expr(*arg)?;
                }
                Ok(())
            }
            ExprKind::ImportCall(spec) => self.validate_expr(*spec),
            ExprKind::TemplateLiteral { exprs, .. } => {
                for expr in exprs {
                    self.validate_expr(*expr)?;
                }
                Ok(())
            }
            ExprKind::TaggedTemplate { tag, exprs, .. } => {
                self.validate_expr(*tag)?;
                for expr in exprs {
                    self.validate_expr(*expr)?;
                }
                Ok(())
            }
            ExprKind::Binary { left, right, .. } | ExprKind::Logical { left, right, .. } => {
                // Walk the left-associative spine iteratively so long minified
                // chains do not overflow the native stack during validation.
                let mut spine = Vec::new();
                let mut current = *left;
                spine.push(*right);
                while let ExprKind::Binary { left, right, .. }
                | ExprKind::Logical { left, right, .. } = &self.arena.expr(current).kind
                {
                    spine.push(*right);
                    current = *left;
                }
                self.validate_expr(current)?;
                for right in spine.into_iter().rev() {
                    self.validate_expr(right)?;
                }
                Ok(())
            }
            ExprKind::Unary { op, expr } => {
                if *op == UnaryOp::Delete
                    && self.strict
                    && matches!(self.arena.expr(*expr).kind, ExprKind::Ident(_))
                {
                    return Err(ParseError {
                        message: "Delete of an unqualified identifier in strict mode".into(),
                        span,
                    });
                }
                self.validate_expr(*expr)
            }
            ExprKind::Assign { target, value, .. } => {
                self.validate_assign_target(*target)?;
                self.validate_expr(*value)
            }
            ExprKind::Update { target, .. } => self.validate_assign_target(*target),
            ExprKind::Conditional {
                test,
                consequent,
                alternate,
            } => {
                self.validate_expr(*test)?;
                self.validate_expr(*consequent)?;
                self.validate_expr(*alternate)
            }
            ExprKind::Sequence(exprs) => {
                for expr in exprs {
                    self.validate_expr(*expr)?;
                }
                Ok(())
            }
            ExprKind::Call { callee, args, .. } | ExprKind::New { callee, args } => {
                self.validate_expr(*callee)?;
                for arg in args {
                    match arg {
                        CallArg::Expr(expr) | CallArg::Spread(expr) => {
                            self.validate_expr(*expr)?;
                        }
                    }
                }
                Ok(())
            }
            ExprKind::MemberProp { object, .. } => self.validate_expr(*object),
            ExprKind::MemberElem { object, index, .. } => {
                self.validate_expr(*object)?;
                self.validate_expr(*index)
            }
            ExprKind::ObjectLiteral(props) => {
                for prop in props {
                    if let PropKeyKind::Computed(expr) = &prop.key {
                        self.validate_expr(*expr)?;
                    }
                    self.validate_expr(prop.value)?;
                }
                Ok(())
            }
            ExprKind::ArrayLiteral(elems) => {
                for elem in elems {
                    match elem {
                        ArrayElem::Hole => {}
                        ArrayElem::Expr(expr) | ArrayElem::Spread(expr) => {
                            self.validate_expr(*expr)?;
                        }
                    }
                }
                Ok(())
            }
            ExprKind::Function(_) | ExprKind::Class(_) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> (Program, AstArena, AtomTable) {
        let mut atoms = AtomTable::new();
        let mut arena = AstArena::new();
        let program = parse_program(src, &mut atoms, &mut arena)
            .unwrap_or_else(|e| panic!("parse failed for {src:?}: {} at {:?}", e.message, e.span));
        (program, arena, atoms)
    }

    fn parse_module_src(src: &str) -> (Program, AstArena, AtomTable) {
        let mut atoms = AtomTable::new();
        let mut arena = AstArena::new();
        let program = parse_module(src, &mut atoms, &mut arena).unwrap_or_else(|e| {
            panic!(
                "module parse failed for {src:?}: {} at {:?}",
                e.message, e.span
            )
        });
        (program, arena, atoms)
    }

    fn parse_err(src: &str) -> ParseError {
        let mut atoms = AtomTable::new();
        let mut arena = AstArena::new();
        parse_program(src, &mut atoms, &mut arena).expect_err("expected parse error")
    }

    fn parse_module_err(src: &str) -> ParseError {
        let mut atoms = AtomTable::new();
        let mut arena = AstArena::new();
        parse_module(src, &mut atoms, &mut arena).expect_err("expected module parse error")
    }

    fn expr_stmt_expr(arena: &AstArena, stmt: StmtId) -> ExprId {
        match &arena.stmt(stmt).kind {
            StmtKind::ExprStmt(expr) => *expr,
            other => panic!("expected expression statement, got {other:?}"),
        }
    }

    fn var_init(arena: &AstArena, program: &Program, index: usize) -> ExprId {
        match &arena.stmt(program.body[index]).kind {
            StmtKind::VarDecl { decls, .. } => decls[0].init.expect("missing initializer"),
            other => panic!("expected variable declaration, got {other:?}"),
        }
    }

    #[test]
    fn parses_operator_precedence_and_associativity() {
        let (program, arena, _) = parse("1 + 2 * 3;");
        let root = expr_stmt_expr(&arena, program.body[0]);
        let ExprKind::Binary {
            op: BinaryOp::Add,
            left,
            right,
        } = &arena.expr(root).kind
        else {
            panic!("expected addition");
        };
        assert!(matches!(&arena.expr(*left).kind, ExprKind::Int(1)));
        let ExprKind::Binary {
            op: BinaryOp::Mul,
            left: l2,
            right: r2,
        } = &arena.expr(*right).kind
        else {
            panic!("expected multiplication");
        };
        assert!(matches!(&arena.expr(*l2).kind, ExprKind::Int(2)));
        assert!(matches!(&arena.expr(*r2).kind, ExprKind::Int(3)));

        let (program, arena, _) = parse("2 ** 3 ** 2;");
        let root = expr_stmt_expr(&arena, program.body[0]);
        let ExprKind::Binary {
            op: BinaryOp::Pow,
            left,
            right,
        } = &arena.expr(root).kind
        else {
            panic!("expected exponentiation");
        };
        assert!(matches!(&arena.expr(*left).kind, ExprKind::Int(2)));
        let ExprKind::Binary {
            op: BinaryOp::Pow,
            left: l2,
            right: r2,
        } = &arena.expr(*right).kind
        else {
            panic!("expected right-associative exponentiation");
        };
        assert!(matches!(&arena.expr(*l2).kind, ExprKind::Int(3)));
        assert!(matches!(&arena.expr(*r2).kind, ExprKind::Int(2)));

        let (program, arena, atoms) = parse("a = b = 1;");
        let root = expr_stmt_expr(&arena, program.body[0]);
        let ExprKind::Assign {
            op: AssignOp::Assign,
            target,
            value,
        } = &arena.expr(root).kind
        else {
            panic!("expected assignment");
        };
        assert!(matches!(&arena.expr(*target).kind, ExprKind::Ident(a) if atoms.get(*a) == "a"));
        let ExprKind::Assign {
            target: inner_target,
            value: inner_value,
            ..
        } = &arena.expr(*value).kind
        else {
            panic!("expected nested assignment");
        };
        assert!(
            matches!(&arena.expr(*inner_target).kind, ExprKind::Ident(a) if atoms.get(*a) == "b")
        );
        assert!(matches!(&arena.expr(*inner_value).kind, ExprKind::Int(1)));

        let (program, arena, atoms) = parse("a || b && c;");
        let root = expr_stmt_expr(&arena, program.body[0]);
        let ExprKind::Logical {
            op: LogicalOp::Or,
            left,
            right,
        } = &arena.expr(root).kind
        else {
            panic!("expected logical or");
        };
        assert!(matches!(&arena.expr(*left).kind, ExprKind::Ident(a) if atoms.get(*a) == "a"));
        let ExprKind::Logical {
            op: LogicalOp::And,
            left: l2,
            right: r2,
        } = &arena.expr(*right).kind
        else {
            panic!("expected logical and");
        };
        assert!(matches!(&arena.expr(*l2).kind, ExprKind::Ident(a) if atoms.get(*a) == "b"));
        assert!(matches!(&arena.expr(*r2).kind, ExprKind::Ident(a) if atoms.get(*a) == "c"));
    }

    #[test]
    fn handles_asi_and_throw_newline_errors() {
        let (program, arena, atoms) = parse("function f() { return\n42; }");
        let StmtKind::FunctionDecl(data) = &arena.stmt(program.body[0]).kind else {
            panic!("expected function declaration");
        };
        assert_eq!(data.name.map(|a| atoms.get(a)), Some("f"));
        let StmtKind::Block(stmts) = &arena.stmt(data.body).kind else {
            panic!("expected function body block");
        };
        assert_eq!(stmts.len(), 2);
        assert!(matches!(&arena.stmt(stmts[0]).kind, StmtKind::Return(None)));
        let StmtKind::ExprStmt(expr_id) = &arena.stmt(stmts[1]).kind else {
            panic!("expected expression statement");
        };
        assert!(matches!(&arena.expr(*expr_id).kind, ExprKind::Int(42)));

        let (program, arena, atoms) = parse("let a = 1\nlet b = 2");
        assert_eq!(program.body.len(), 2);
        for (index, name) in ["a", "b"].iter().enumerate() {
            let StmtKind::VarDecl {
                kind: VarKind::Let,
                decls,
            } = &arena.stmt(program.body[index]).kind
            else {
                panic!("expected let declaration");
            };
            assert_eq!(decls.len(), 1);
            let BindingPattern::Ident(atom) = &decls[0].pattern else {
                panic!("expected identifier pattern");
            };
            assert_eq!(atoms.get(*atom), *name);
            let init = decls[0].init.expect("missing initializer");
            assert!(matches!(&arena.expr(init).kind, ExprKind::Int(_)));
        }

        let err = parse_err("throw\n1;");
        assert_eq!(err.message, "illegal newline after throw");
        assert_eq!(err.span.start, 0);
    }

    #[test]
    fn parses_arrow_functions_and_backtracks_parenthesized_expressions() {
        let (program, arena, atoms) = parse("const f = (a, b) => a + b;");
        let init = var_init(&arena, &program, 0);
        let ExprKind::Function(data) = &arena.expr(init).kind else {
            panic!("expected arrow function");
        };
        assert!(data.is_arrow);
        assert!(data.is_arrow_expr);
        assert!(!data.is_async);
        assert_eq!(data.params.len(), 2);
        assert!(
            matches!(&data.params[0].pattern, BindingPattern::Ident(a) if atoms.get(*a) == "a")
        );
        assert!(
            matches!(&data.params[1].pattern, BindingPattern::Ident(a) if atoms.get(*a) == "b")
        );
        let body_expr = data.expr_body.expect("missing expression body");
        assert!(matches!(
            &arena.expr(body_expr).kind,
            ExprKind::Binary {
                op: BinaryOp::Add,
                ..
            }
        ));

        let (program, arena, atoms) = parse("const g = async x => await x;");
        let init = var_init(&arena, &program, 0);
        let ExprKind::Function(data) = &arena.expr(init).kind else {
            panic!("expected async arrow function");
        };
        assert!(data.is_arrow && data.is_arrow_expr && data.is_async);
        assert_eq!(data.params.len(), 1);
        let body_expr = data.expr_body.expect("missing expression body");
        let ExprKind::Await(inner) = &arena.expr(body_expr).kind else {
            panic!("expected await expression");
        };
        assert!(matches!(&arena.expr(*inner).kind, ExprKind::Ident(a) if atoms.get(*a) == "x"));

        let (program, arena, _) = parse("const h = (a + b);");
        let init = var_init(&arena, &program, 0);
        assert!(matches!(
            &arena.expr(init).kind,
            ExprKind::Binary {
                op: BinaryOp::Add,
                ..
            }
        ));
        assert!(!matches!(&arena.expr(init).kind, ExprKind::Function(_)));

        let (program, arena, atoms) = parse("const k = x => ({ a: x });");
        let init = var_init(&arena, &program, 0);
        let ExprKind::Function(data) = &arena.expr(init).kind else {
            panic!("expected arrow function");
        };
        assert!(data.is_arrow_expr);
        let body_expr = data.expr_body.expect("missing expression body");
        let ExprKind::ObjectLiteral(props) = &arena.expr(body_expr).kind else {
            panic!("expected object literal body");
        };
        assert_single_object_prop(props, &arena, &atoms);

        let (program, arena, _) = parse("const m = (x) => { return x; };");
        let init = var_init(&arena, &program, 0);
        let ExprKind::Function(data) = &arena.expr(init).kind else {
            panic!("expected block arrow function");
        };
        assert!(data.is_arrow && !data.is_arrow_expr);
        assert!(data.expr_body.is_none());
        assert!(matches!(&arena.stmt(data.body).kind, StmtKind::Block(_)));
    }

    fn assert_single_object_prop(props: &[ObjectProp], arena: &AstArena, atoms: &AtomTable) {
        assert_eq!(props.len(), 1);
        assert!(matches!(&props[0].key, PropKeyKind::Atom(a) if atoms.get(*a) == "a"));
        assert!(
            matches!(&arena.expr(props[0].value).kind, ExprKind::Ident(a) if atoms.get(*a) == "x")
        );
    }

    #[test]
    fn parses_destructuring_binding_patterns() {
        let (program, arena, atoms) = parse("const {a, b: c = 1, ...rest} = obj;");
        let StmtKind::VarDecl {
            kind: VarKind::Const,
            decls,
        } = &arena.stmt(program.body[0]).kind
        else {
            panic!("expected const declaration");
        };
        assert_eq!(decls.len(), 1);
        let BindingPattern::Object { props, rest } = &decls[0].pattern else {
            panic!("expected object binding pattern");
        };
        assert_eq!(rest.as_ref().map(|a| atoms.get(*a)), Some("rest"));
        assert_eq!(props.len(), 2);
        assert!(matches!(&props[0].key, PropKeyKind::Atom(a) if atoms.get(*a) == "a"));
        assert!(matches!(&props[0].target, BindingPattern::Ident(a) if atoms.get(*a) == "a"));
        assert!(props[0].default.is_none());
        assert!(matches!(&props[1].key, PropKeyKind::Atom(a) if atoms.get(*a) == "b"));
        assert!(matches!(&props[1].target, BindingPattern::Ident(a) if atoms.get(*a) == "c"));
        let default = props[1].default.expect("missing default value");
        assert!(matches!(&arena.expr(default).kind, ExprKind::Int(1)));

        let (program, arena, atoms) = parse("const [x, , ...ys] = arr;");
        let StmtKind::VarDecl { decls, .. } = &arena.stmt(program.body[0]).kind else {
            panic!("expected const declaration");
        };
        let BindingPattern::Array { elems, rest } = &decls[0].pattern else {
            panic!("expected array binding pattern");
        };
        assert_eq!(elems.len(), 2);
        let first = elems[0].as_ref().expect("missing first element");
        assert!(matches!(&first.target, BindingPattern::Ident(a) if atoms.get(*a) == "x"));
        assert!(first.default.is_none());
        assert!(elems[1].is_none());
        assert!(matches!(rest.as_deref(), Some(BindingPattern::Ident(a)) if atoms.get(*a) == "ys"));
    }

    #[test]
    fn parses_import_and_export_forms() {
        let (program, arena, atoms) = parse_module_src(
            r#"import def, {a as b} from "m"; export {b as c}; export default 1;"#,
        );
        assert_eq!(program.body.len(), 3);
        let StmtKind::Import { specifiers, source } = &arena.stmt(program.body[0]).kind else {
            panic!("expected import declaration");
        };
        assert_eq!(atoms.get(*source), "m");
        assert_eq!(specifiers.len(), 2);
        assert!(matches!(&specifiers[0], ImportSpecifier::Default(a) if atoms.get(*a) == "def"));
        assert!(matches!(
            &specifiers[1],
            ImportSpecifier::Named { imported, local }
                if atoms.get(*imported) == "a" && atoms.get(*local) == "b"
        ));
        let StmtKind::ExportNamed {
            decl,
            specifiers,
            source,
        } = &arena.stmt(program.body[1]).kind
        else {
            panic!("expected named export");
        };
        assert!(decl.is_none());
        assert!(source.is_none());
        assert_eq!(specifiers.len(), 1);
        assert_eq!(atoms.get(specifiers[0].local), "b");
        assert_eq!(atoms.get(specifiers[0].exported), "c");
        let StmtKind::ExportDefault(expr) = &arena.stmt(program.body[2]).kind else {
            panic!("expected default export");
        };
        assert!(matches!(&arena.expr(*expr).kind, ExprKind::Int(1)));

        let (program, arena, atoms) =
            parse_module_src(r#"import * as ns from "m"; import "side"; export const v = 2;"#);
        assert_eq!(program.body.len(), 3);
        let StmtKind::Import { specifiers, source } = &arena.stmt(program.body[0]).kind else {
            panic!("expected namespace import");
        };
        assert_eq!(atoms.get(*source), "m");
        assert_eq!(specifiers.len(), 1);
        assert!(matches!(&specifiers[0], ImportSpecifier::Namespace(a) if atoms.get(*a) == "ns"));
        let StmtKind::Import { specifiers, source } = &arena.stmt(program.body[1]).kind else {
            panic!("expected side-effect import");
        };
        assert!(specifiers.is_empty());
        assert_eq!(atoms.get(*source), "side");
        let StmtKind::ExportNamed {
            decl,
            specifiers,
            source,
        } = &arena.stmt(program.body[2]).kind
        else {
            panic!("expected exported declaration");
        };
        assert!(specifiers.is_empty());
        assert!(source.is_none());
        let decl_id = decl.expect("missing exported declaration");
        let StmtKind::VarDecl {
            kind: VarKind::Const,
            decls,
        } = &arena.stmt(decl_id).kind
        else {
            panic!("expected exported const declaration");
        };
        assert_eq!(decls.len(), 1);
        let init = decls[0].init.expect("missing initializer");
        assert!(matches!(&arena.expr(init).kind, ExprKind::Int(2)));
    }

    #[test]
    fn parses_reexports_export_star_and_default_declarations() {
        let (program, arena, atoms) = parse_module_src(
            r#"
            import def, { default as d, a as b } from "m";
            export * from "a";
            export * as all from "c";
            export { x, y as z, default as d2 } from "b";
            export default function f() { return 1; }
            "#,
        );
        assert_eq!(program.body.len(), 5);
        let StmtKind::Import { specifiers, .. } = &arena.stmt(program.body[0]).kind else {
            panic!("expected import");
        };
        assert_eq!(specifiers.len(), 3);
        assert!(matches!(&specifiers[0], ImportSpecifier::Default(a) if atoms.get(*a) == "def"));
        assert!(matches!(
            &specifiers[1],
            ImportSpecifier::Named { imported, local }
                if *imported == AtomId::DEFAULT && atoms.get(*local) == "d"
        ));
        assert!(matches!(
            &specifiers[2],
            ImportSpecifier::Named { imported, local }
                if atoms.get(*imported) == "a" && atoms.get(*local) == "b"
        ));

        let StmtKind::ExportAll { exported, source } = &arena.stmt(program.body[1]).kind else {
            panic!("expected export *");
        };
        assert!(exported.is_none());
        assert_eq!(atoms.get(*source), "a");

        let StmtKind::ExportAll {
            exported: Some(all),
            source,
        } = &arena.stmt(program.body[2]).kind
        else {
            panic!("expected export * as");
        };
        assert_eq!(atoms.get(*all), "all");
        assert_eq!(atoms.get(*source), "c");

        let StmtKind::ExportNamed {
            decl,
            specifiers,
            source: Some(source),
        } = &arena.stmt(program.body[3]).kind
        else {
            panic!("expected named re-export");
        };
        assert!(decl.is_none());
        assert_eq!(atoms.get(*source), "b");
        assert_eq!(specifiers.len(), 3);
        assert_eq!(atoms.get(specifiers[0].local), "x");
        assert_eq!(atoms.get(specifiers[1].exported), "z");
        assert_eq!(specifiers[2].local, AtomId::DEFAULT);
        assert_eq!(atoms.get(specifiers[2].exported), "d2");

        let StmtKind::ExportDefaultDecl(inner) = &arena.stmt(program.body[4]).kind else {
            panic!("expected default function declaration");
        };
        let StmtKind::FunctionDecl(data) = &arena.stmt(*inner).kind else {
            panic!("expected function declaration");
        };
        assert_eq!(data.name.map(|a| atoms.get(a)), Some("f"));

        let (program, arena, _) = parse_module_src("export default class {}");
        assert_eq!(program.body.len(), 1);
        let StmtKind::ExportDefaultDecl(inner) = &arena.stmt(program.body[0]).kind else {
            panic!("expected default class declaration");
        };
        let StmtKind::ClassDecl(data) = &arena.stmt(*inner).kind else {
            panic!("expected class declaration");
        };
        assert!(data.name.is_none());

        let (program, arena, _) = parse_module_src("export default function () {}");
        assert_eq!(program.body.len(), 1);
        let StmtKind::ExportDefaultDecl(inner) = &arena.stmt(program.body[0]).kind else {
            panic!("expected default function declaration");
        };
        let StmtKind::FunctionDecl(data) = &arena.stmt(*inner).kind else {
            panic!("expected function declaration");
        };
        assert!(data.name.is_none());

        let (program, arena, _) = parse_module_src(
            r#"
            export const x = await Promise.resolve(1);
            async function f() { await 1; }
            function g() { return () => new.target; }
            "#,
        );
        assert_eq!(program.body.len(), 3);
        assert!(matches!(
            &arena.stmt(program.body[0]).kind,
            StmtKind::ExportNamed { .. }
        ));
    }

    #[test]
    fn rejects_invalid_module_await_new_target_and_duplicate_exports() {
        let _ = parse_err("await 1;");
        for src in [
            "function f() { await 1; }",
            "class C { static { await 1; } }",
            "export const x = 1; export { x };",
            "export default 1; export default 2;",
            "export * as ns from \"a\"; export const ns = 1;",
            "new.target;",
            "const f = () => new.target;",
        ] {
            let _ = parse_module_err(src);
        }
    }

    #[test]
    fn parses_class_fields_private_members_static_blocks_and_methods() {
        let src = "class C extends B { static x = 1; #p; static { this.y = 2; } get v() { return this.#p; } constructor() {} }";
        let (program, arena, atoms) = parse(src);
        let StmtKind::ClassDecl(data) = &arena.stmt(program.body[0]).kind else {
            panic!("expected class declaration");
        };
        assert_eq!(data.name.map(|a| atoms.get(a)), Some("C"));
        let super_expr = data.super_class.expect("missing super class");
        assert!(matches!(&arena.expr(super_expr).kind, ExprKind::Ident(a) if atoms.get(*a) == "B"));
        assert_eq!(data.fields.len(), 1);
        let field = &data.fields[0];
        assert!(!field.is_static);
        assert!(field.init.is_none());
        assert!(matches!(&field.key, PropKeyKind::Atom(a) if atoms.get(*a) == "\0#p"));

        assert_eq!(data.static_items.len(), 2);
        match &data.static_items[0] {
            ClassStaticItem::Field(f) => {
                assert!(f.is_static);
                assert!(matches!(&f.key, PropKeyKind::Atom(a) if atoms.get(*a) == "x"));
                let init = f.init.expect("missing static field initializer");
                assert!(matches!(&arena.expr(init).kind, ExprKind::Int(1)));
            }
            other => panic!("expected static field, got {other:?}"),
        }
        match &data.static_items[1] {
            ClassStaticItem::Block(stmt_id) => {
                let StmtKind::Block(stmts) = &arena.stmt(*stmt_id).kind else {
                    panic!("expected static block");
                };
                assert_eq!(stmts.len(), 1);
            }
            other => panic!("expected static block, got {other:?}"),
        }

        assert_eq!(data.members.len(), 1);
        let member = &data.members[0];
        assert_eq!(member.kind, PropKind::Get);
        assert!(!member.is_static);
        assert!(matches!(&member.key, PropKeyKind::Atom(a) if atoms.get(*a) == "v"));
        assert!(member.func.params.is_empty());
        let StmtKind::Block(body_stmts) = &arena.stmt(member.func.body).kind else {
            panic!("expected getter body");
        };
        assert_eq!(body_stmts.len(), 1);
        let StmtKind::Return(Some(ret_expr)) = &arena.stmt(body_stmts[0]).kind else {
            panic!("expected return statement");
        };
        let ExprKind::MemberProp { property, .. } = &arena.expr(*ret_expr).kind else {
            panic!("expected private member access");
        };
        assert_eq!(atoms.get(*property), "\0#p");
        assert!(data.constructor.is_some());
    }

    #[test]
    fn parses_template_literals_and_tagged_templates() {
        let (program, arena, atoms) = parse("`a${1 + 2}b${x}c`;");
        let root = expr_stmt_expr(&arena, program.body[0]);
        let ExprKind::TemplateLiteral { quasis, exprs } = &arena.expr(root).kind else {
            panic!("expected template literal");
        };
        assert_eq!(quasis.len(), 3);
        assert_eq!(atoms.get(quasis[0]), "a");
        assert_eq!(atoms.get(quasis[1]), "b");
        assert_eq!(atoms.get(quasis[2]), "c");
        assert_eq!(exprs.len(), 2);
        assert!(matches!(
            &arena.expr(exprs[0]).kind,
            ExprKind::Binary {
                op: BinaryOp::Add,
                ..
            }
        ));
        assert!(matches!(&arena.expr(exprs[1]).kind, ExprKind::Ident(a) if atoms.get(*a) == "x"));

        let (program, arena, atoms) = parse("tag`a${x}b`;");
        let root = expr_stmt_expr(&arena, program.body[0]);
        let ExprKind::TaggedTemplate {
            tag,
            quasis,
            raw_quasis,
            exprs,
        } = &arena.expr(root).kind
        else {
            panic!("expected tagged template");
        };
        assert!(matches!(&arena.expr(*tag).kind, ExprKind::Ident(a) if atoms.get(*a) == "tag"));
        assert_eq!(quasis.len(), 2);
        assert_eq!(raw_quasis.len(), 2);
        assert_eq!(exprs.len(), 1);
        assert_eq!(atoms.get(quasis[0]), "a");
        assert_eq!(atoms.get(raw_quasis[0]), "a");
        assert_eq!(atoms.get(quasis[1]), "b");
        assert!(matches!(&arena.expr(exprs[0]).kind, ExprKind::Ident(a) if atoms.get(*a) == "x"));
    }

    #[test]
    fn reports_parse_errors_with_messages_and_spans() {
        assert_eq!(
            parse_err("const x;").message,
            "const declaration requires initializer"
        );
        let err = parse_err("const = ;");
        assert_eq!(err.message, "expected binding pattern");
        assert_eq!(err.span, Span::new(6, 7));
        assert_eq!(
            parse_err("try {}").message,
            "missing catch or finally after try"
        );
        let err = parse_err("1 = 2;");
        assert_eq!(err.message, "invalid assignment target");
        assert_eq!(err.span, Span::new(0, 1));
        assert_eq!(
            parse_module_err("import x \"m\";").message,
            "expected 'from' in import"
        );
        assert_eq!(parse_err("class {}").message, "expected class name");
    }

    #[test]
    fn parses_leading_dot_and_trailing_dot_decimal_literals() {
        let (program, arena, _) = parse(".5; .5624; .01; .5e2; .5E-2;");
        assert_eq!(program.body.len(), 5);
        let expected = [0.5, 0.5624, 0.01, 50.0, 0.005];
        for (index, value) in expected.iter().enumerate() {
            let expr = expr_stmt_expr(&arena, program.body[index]);
            assert!(matches!(&arena.expr(expr).kind, ExprKind::Number(n) if *n == *value));
        }

        let (program, arena, atoms) = parse("1..toString();");
        let expr = expr_stmt_expr(&arena, program.body[0]);
        let ExprKind::Call { callee, .. } = &arena.expr(expr).kind else {
            panic!("expected call");
        };
        let ExprKind::MemberProp {
            object, property, ..
        } = &arena.expr(*callee).kind
        else {
            panic!("expected member access on number");
        };
        assert!(matches!(&arena.expr(*object).kind, ExprKind::Number(n) if *n == 1.0));
        assert_eq!(atoms.get(*property), "toString");

        let (program, arena, _) = parse("const x = .5;");
        let init = var_init(&arena, &program, 0);
        assert!(matches!(&arena.expr(init).kind, ExprKind::Number(n) if *n == 0.5));

        let _ = parse_err("a.5;");
        let _ = parse_err("a?.5;");
        let _ = parse_err("1.toString();");
    }

    #[test]
    fn parses_unicode_escaped_identifiers_properties_and_labels() {
        let (program, arena, atoms) = parse(
            r#"
            const o = { \u0275prov: 1 };
            o.\u0275prov;
            const \u{1D49C} = 2;
            \u0061: while (false) { break \u0061; }
            "#,
        );
        assert_eq!(program.body.len(), 4);
        let StmtKind::VarDecl { decls, .. } = &arena.stmt(program.body[0]).kind else {
            panic!("expected const declaration");
        };
        assert!(matches!(&decls[0].pattern, BindingPattern::Ident(a) if atoms.get(*a) == "o"));
        let init = decls[0].init.expect("missing initializer");
        let ExprKind::ObjectLiteral(props) = &arena.expr(init).kind else {
            panic!("expected object literal");
        };
        assert!(matches!(&props[0].key, PropKeyKind::Atom(a) if atoms.get(*a) == "ɵprov"));

        let expr = expr_stmt_expr(&arena, program.body[1]);
        let ExprKind::MemberProp { property, .. } = &arena.expr(expr).kind else {
            panic!("expected member access");
        };
        assert_eq!(atoms.get(*property), "ɵprov");

        let StmtKind::VarDecl { decls, .. } = &arena.stmt(program.body[2]).kind else {
            panic!("expected const declaration");
        };
        assert!(
            matches!(&decls[0].pattern, BindingPattern::Ident(a) if atoms.get(*a) == "\u{1D49C}")
        );

        let StmtKind::Labeled { label, body } = &arena.stmt(program.body[3]).kind else {
            panic!("expected labeled statement");
        };
        assert_eq!(atoms.get(*label), "a");
        let StmtKind::While {
            body: while_body, ..
        } = &arena.stmt(*body).kind
        else {
            panic!("expected while loop");
        };
        let StmtKind::Block(stmts) = &arena.stmt(*while_body).kind else {
            panic!("expected block");
        };
        let StmtKind::Break(Some(brk)) = &arena.stmt(stmts[0]).kind else {
            panic!("expected labeled break");
        };
        assert_eq!(atoms.get(*brk), "a");

        let (_, _, atoms) = parse(r"class C { #\u0078 = 1; m() { return this.#\u0078; } }");
        assert!(atoms.lookup("\0#x").is_some());

        // Escaped keywords are valid property names but not identifier references.
        let _ = parse(r"const o = {}; o.\u0069f = 1; const p = { \u0069f: 2 };");
        for src in [
            r"var \u0069f = 1;",
            r"\u0069f (true) {}",
            r"const { \u0069f } = o;",
            r"const o = { \u0069f };",
            r"function* g() { var \u0079ield = 1; }",
            r"async function f() { var \u0061wait = 1; }",
        ] {
            let err = parse_err(src);
            assert_eq!(
                err.message, "Keyword must not contain escaped characters",
                "unexpected error for {src:?}"
            );
        }
        // Escaped contextual keywords remain identifiers where the unescaped word is.
        let _ = parse(
            r"var \u006cet = 1; var \u0079ield = 2; var \u0061wait = 3; var \u0075ndefined = 4;",
        );
    }

    #[test]
    fn parses_module_export_aliases_and_string_names() {
        let (program, arena, atoms) = parse_module_src(
            r#"
            const x = 1;
            export { x as default, x as "foo-bar" };
            export { default as foo } from "./a.js";
            export { "foo-bar" as baz } from "./m.js";
            export * as "ns-x" from "./m.js";
            import { default as d, "foo-bar" as q } from "./m.js";
            "#,
        );
        assert_eq!(program.body.len(), 6);
        let StmtKind::ExportNamed { specifiers, .. } = &arena.stmt(program.body[1]).kind else {
            panic!("expected named export");
        };
        assert_eq!(specifiers.len(), 2);
        assert_eq!(specifiers[0].exported, AtomId::DEFAULT);
        assert_eq!(atoms.get(specifiers[1].exported), "foo-bar");

        let (_, _, escaped_atoms) =
            parse_module_src(r#"const x = 1; export { x as \u0064efault };"#);
        assert_eq!(escaped_atoms.lookup("default"), Some(AtomId::DEFAULT));

        let StmtKind::ExportNamed {
            specifiers,
            source: Some(_),
            ..
        } = &arena.stmt(program.body[2]).kind
        else {
            panic!("expected re-export");
        };
        assert_eq!(specifiers[0].local, AtomId::DEFAULT);
        assert_eq!(atoms.get(specifiers[0].exported), "foo");

        let StmtKind::ExportNamed { specifiers, .. } = &arena.stmt(program.body[3]).kind else {
            panic!("expected string re-export");
        };
        assert_eq!(atoms.get(specifiers[0].local), "foo-bar");
        assert_eq!(atoms.get(specifiers[0].exported), "baz");

        let StmtKind::ExportAll {
            exported: Some(name),
            ..
        } = &arena.stmt(program.body[4]).kind
        else {
            panic!("expected string namespace export");
        };
        assert_eq!(atoms.get(*name), "ns-x");

        let StmtKind::Import { specifiers, .. } = &arena.stmt(program.body[5]).kind else {
            panic!("expected import");
        };
        assert!(matches!(
            &specifiers[0],
            ImportSpecifier::Named { imported, local }
                if *imported == AtomId::DEFAULT && atoms.get(*local) == "d"
        ));
        assert!(matches!(
            &specifiers[1],
            ImportSpecifier::Named { imported, local }
                if atoms.get(*imported) == "foo-bar" && atoms.get(*local) == "q"
        ));

        assert_eq!(
            parse_module_err(r#"export { "foo-bar" };"#).message,
            "string module export name requires 'from'"
        );
        let _ = parse_module_err(r#"import { "foo-bar" } from "m";"#);
        let _ = parse_module_err(r#"import { default } from "m";"#);
    }

    #[test]
    fn parses_for_in_destructuring_declarations_and_assignments() {
        let (program, arena, _) = parse(
            r#"
            for (const [k] in obj) {}
            for (let {x} in obj) {}
            for (var [a, ...r] in obj) {}
            for ([a, b] in obj) {}
            for ({x} in obj) {}
            for (o.x in obj) {}
            for (key in obj) {}
            "#,
        );
        assert_eq!(program.body.len(), 7);
        let cases = [
            (0, true, "array"),
            (1, true, "object"),
            (2, true, "array"),
            (3, false, "expr"),
            (4, false, "expr"),
            (5, false, "expr"),
            (6, false, "expr"),
        ];
        for (idx, is_decl, shape) in cases {
            let StmtKind::ForIn {
                var_kind, target, ..
            } = &arena.stmt(program.body[idx]).kind
            else {
                panic!("expected for-in at {idx}");
            };
            assert_eq!(var_kind.is_some(), is_decl);
            match shape {
                "array" => assert!(matches!(target, BindingPattern::Array { .. })),
                "object" => assert!(matches!(target, BindingPattern::Object { .. })),
                "expr" => assert!(matches!(target, BindingPattern::Expr(_))),
                _ => unreachable!(),
            }
        }
        let _ = parse_err("for (a = 1 in obj) {}");
        let _ = parse_err("for (1 in obj) {}");
        let (program, _, _) = parse("for (a in obj) {} for (a of obj) {}");
        assert_eq!(program.body.len(), 2);
    }
}
