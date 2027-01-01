use js_common::{AtomId, AtomTable, Span};

use crate::ast::{
    ArrayElem, AssignOp, AstArena, BinaryOp, BindingArrayElem, BindingPattern, BindingProp,
    CallArg, ClassData, ClassField, ClassMember, ClassStaticItem, ExportSpecifier, ExprId,
    ExprKind, FunctionData, ImportSpecifier, LogicalOp, ObjectProp, ParamSpec, Program,
    PropKeyKind, PropKind, StmtId, StmtKind, SwitchCase, UnaryOp, UpdateOp, VarDeclarator, VarKind,
};
use crate::lexer::Lexer;
use crate::token::{Token, TokenKind};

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
    let tokens = Lexer::new(src, atoms).tokenize().map_err(|e| ParseError {
        message: e.message,
        span: e.span,
    })?;
    let mut parser = Parser::new(tokens, atoms, arena);
    parser.parse_program()
}

pub struct Parser<'a> {
    tokens: Vec<Token>,
    pos: usize,
    atoms: &'a mut AtomTable,
    arena: &'a mut AstArena,
}

impl<'a> Parser<'a> {
    pub fn new(tokens: Vec<Token>, atoms: &'a mut AtomTable, arena: &'a mut AstArena) -> Self {
        Self {
            tokens,
            pos: 0,
            atoms,
            arena,
        }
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
            TokenKind::Ident(atom) => self.atoms.get(atom) == text,
            _ => false,
        }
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
        match self.cur().kind {
            TokenKind::Ident(atom) => {
                let tok = self.advance();
                Ok((atom, tok.span))
            }
            _ => Err(ParseError {
                message: message.into(),
                span: self.cur().span,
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
        while !self.check(TokenKind::Eof) {
            body.push(self.parse_statement()?);
        }
        Ok(Program { body })
    }

    fn parse_statement(&mut self) -> Result<StmtId, ParseError> {
        if self.is_ident_text(self.cur(), "async")
            && self.peek_at(1).kind == TokenKind::Function
            && !self.peek_at(1).had_newline_before
        {
            let start = self.advance().span;
            return self.parse_function_decl(true, start);
        }

        if let TokenKind::Ident(label) = self.cur().kind {
            if self.peek_at(1).kind == TokenKind::Colon {
                let start = self.advance().span;
                self.advance(); // ':'
                let body = self.parse_statement()?;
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
            TokenKind::Import => self.parse_import(),
            TokenKind::Export => self.parse_export(),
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
        match self.cur().kind {
            TokenKind::Ident(atom) => {
                self.advance();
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
        self.expect(TokenKind::Function, "expected 'function'")?;
        let is_generator = self.eat(TokenKind::Star);
        let (name, _) = self.expect_ident("expected function name")?;
        let data =
            self.parse_function_params_and_body(Some(name), start, is_async, is_generator)?;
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
                    self.eat(TokenKind::Comma);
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
    ) -> Result<FunctionData, ParseError> {
        let params = self.parse_param_list()?;
        let body = self.parse_block()?;
        let end = self.arena.stmt(body).span;
        Ok(FunctionData {
            name,
            params,
            body,
            is_arrow: false,
            is_arrow_expr: false,
            is_async,
            is_generator,
            expr_body: None,
            span: start.merge(end),
        })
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
                    let (imported, _) = self.expect_ident("expected imported binding name")?;
                    let local = if self.is_ident_text(self.cur(), "as") {
                        self.advance();
                        self.expect_ident("expected local binding name")?.0
                    } else {
                        imported
                    };
                    specifiers.push(ImportSpecifier::Named { imported, local });
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(TokenKind::RBrace, "expected '}' in import")?;
            } else if let TokenKind::Ident(def) = self.cur().kind {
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
            let expr = self.parse_assignment()?;
            let end = self.arena.expr(expr).span;
            self.eat_semicolon_asi();
            return Ok(self
                .arena
                .alloc_stmt(StmtKind::ExportDefault(expr), start.merge(end)));
        }
        if self.eat(TokenKind::LBrace) {
            let mut specifiers = Vec::new();
            while !self.check(TokenKind::RBrace) && !self.check(TokenKind::Eof) {
                let (local, _) = self.expect_ident("expected export binding name")?;
                let exported = if self.is_ident_text(self.cur(), "as") {
                    self.advance();
                    self.expect_ident("expected exported alias name")?.0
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
            self.eat_semicolon_asi();
            return Ok(self.arena.alloc_stmt(
                StmtKind::ExportNamed {
                    decl: None,
                    specifiers,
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
        let start = self.expect(TokenKind::Class, "expected 'class'")?.span;
        let name = if let TokenKind::Ident(atom) = self.cur().kind {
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
                let block = self.parse_block()?;
                static_items.push(ClassStaticItem::Block(block));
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
                    Some(self.parse_assignment()?)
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
            let func =
                self.parse_function_params_and_body(None, m_start, is_async, is_generator)?;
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
        Ok(ClassData {
            name,
            super_class,
            constructor,
            fields,
            static_items,
            members,
            span: start.merge(end),
        })
    }

    fn parse_if(&mut self) -> Result<StmtId, ParseError> {
        let start = self.advance().span;
        self.expect(TokenKind::LParen, "expected '(' after 'if'")?;
        let test = self.parse_expression()?;
        self.expect(TokenKind::RParen, "expected ')' after if condition")?;
        let consequent = self.parse_statement()?;
        let alternate = if self.eat(TokenKind::Else) {
            Some(self.parse_statement()?)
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
        let body = self.parse_statement()?;
        let end = self.arena.stmt(body).span;
        Ok(self
            .arena
            .alloc_stmt(StmtKind::While { test, body }, start.merge(end)))
    }

    fn parse_do_while(&mut self) -> Result<StmtId, ParseError> {
        let start = self.advance().span;
        let body = self.parse_statement()?;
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
                        if let BindingPattern::Ident(name) = pattern {
                            let object = self.parse_expression()?;
                            self.expect(TokenKind::RParen, "expected ')' after for-in")?;
                            let body = self.parse_statement()?;
                            let end = self.arena.stmt(body).span;
                            return Ok(self.arena.alloc_stmt(
                                StmtKind::ForIn {
                                    var_kind: Some(vk),
                                    target_name: name,
                                    object,
                                    body,
                                },
                                start.merge(end),
                            ));
                        }
                    } else if self.is_ident_text(self.cur(), "of") {
                        self.advance();
                        let iterable = self.parse_expression()?;
                        self.expect(TokenKind::RParen, "expected ')' after for-of")?;
                        let body = self.parse_statement()?;
                        let end = self.arena.stmt(body).span;
                        return Ok(self.arena.alloc_stmt(
                            StmtKind::ForOf {
                                var_kind: Some(vk),
                                target: pattern,
                                iterable,
                                body,
                            },
                            start.merge(end),
                        ));
                    }
                }
            }
            self.pos = saved_pos;
        } else if matches!(self.cur().kind, TokenKind::Ident(_)) {
            if self.peek_at(1).kind == TokenKind::In {
                let (name, _) = self.expect_ident("expected loop variable")?;
                self.advance();
                let object = self.parse_expression()?;
                self.expect(TokenKind::RParen, "expected ')' after for-in")?;
                let body = self.parse_statement()?;
                let end = self.arena.stmt(body).span;
                return Ok(self.arena.alloc_stmt(
                    StmtKind::ForIn {
                        var_kind: None,
                        target_name: name,
                        object,
                        body,
                    },
                    start.merge(end),
                ));
            }
            if self.is_ident_text(self.peek_at(1), "of") {
                let (name, _) = self.expect_ident("expected loop variable")?;
                self.advance();
                let iterable = self.parse_expression()?;
                self.expect(TokenKind::RParen, "expected ')' after for-of")?;
                let body = self.parse_statement()?;
                let end = self.arena.stmt(body).span;
                return Ok(self.arena.alloc_stmt(
                    StmtKind::ForOf {
                        var_kind: None,
                        target: BindingPattern::Ident(name),
                        iterable,
                        body,
                    },
                    start.merge(end),
                ));
            }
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
        let body = self.parse_statement()?;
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
        let saved = self.pos;
        let start = self.cur().span;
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

        let params: Vec<ParamSpec> = match self.cur().kind {
            TokenKind::Ident(atom) => {
                self.advance();
                if !self.check(TokenKind::Arrow) || self.cur().had_newline_before {
                    self.pos = saved;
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
                    self.pos = saved;
                    return Ok(None);
                };
                if !self.check(TokenKind::Arrow) || self.cur().had_newline_before {
                    self.pos = saved;
                    return Ok(None);
                }
                ps
            }
            _ => {
                self.pos = saved;
                return Ok(None);
            }
        };

        self.expect(TokenKind::Arrow, "expected '=>'")?;
        let data = if self.check(TokenKind::LBrace) {
            let body = self.parse_block()?;
            let end = self.arena.stmt(body).span;
            FunctionData {
                name: None,
                params,
                body,
                is_arrow: true,
                is_arrow_expr: false,
                is_async,
                is_generator: false,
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
                expr_body: Some(expr),
                span: start.merge(end),
            }
        };
        let span = data.span;
        Ok(Some(self.arena.alloc_expr(ExprKind::Function(data), span)))
    }

    fn parse_assignment(&mut self) -> Result<ExprId, ParseError> {
        if self.check(TokenKind::Yield) {
            let start = self.advance().span;
            let delegate = self.eat(TokenKind::Star);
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
            self.advance();
            let next_min = if right_assoc { prec } else { prec + 1 };
            let right = self.parse_binary_precedence(next_min)?;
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

    fn parse_unary(&mut self) -> Result<ExprId, ParseError> {
        let start = self.cur().span;
        if self.eat(TokenKind::Await) {
            let expr = self.parse_unary()?;
            let span = start.merge(self.arena.expr(expr).span);
            return Ok(self.arena.alloc_expr(ExprKind::Await(expr), span));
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
            let expr = self.parse_unary()?;
            let span = start.merge(self.arena.expr(expr).span);
            return Ok(self.arena.alloc_expr(ExprKind::Unary { op, expr }, span));
        }
        match self.cur().kind {
            TokenKind::PlusPlus => {
                self.advance();
                let target = self.parse_unary()?;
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
                let target = self.parse_unary()?;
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
            TokenKind::New => self.parse_new(),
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
        let name = match tok.kind {
            TokenKind::Ident(atom) => {
                self.advance();
                atom
            }
            TokenKind::String(atom) => {
                self.advance();
                atom
            }
            TokenKind::Int(i) => {
                self.advance();
                self.atoms.intern(&i.to_string())
            }
            TokenKind::Number(n) => {
                self.advance();
                self.atoms.intern(&format!("{n}"))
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
            _ => {
                return Err(ParseError {
                    message: "expected property name".into(),
                    span: tok.span,
                });
            }
        };
        Ok(name)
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
                    self.advance();
                    Some(a)
                }
                _ => None,
            };
            let data = self.parse_function_params_and_body(name, start, true, is_generator)?;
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
                Ok(self.arena.alloc_expr(ExprKind::Super, tok.span))
            }
            TokenKind::Ident(atom) => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::Ident(atom), tok.span))
            }
            TokenKind::PrivateIdent(atom) if self.peek_at(1).kind == TokenKind::In => {
                self.advance();
                Ok(self.arena.alloc_expr(ExprKind::String(atom), tok.span))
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
                        self.advance();
                        Some(a)
                    }
                    _ => None,
                };
                let data = self.parse_function_params_and_body(name, start, false, is_generator)?;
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
        let end = self.expect(TokenKind::RBracket, "expected ']'")?.span;
        Ok(self
            .arena
            .alloc_expr(ExprKind::ArrayLiteral(elements), start.merge(end)))
    }

    fn parse_object_literal(&mut self) -> Result<ExprId, ParseError> {
        let start = self.advance().span;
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
                    if (text == "get" || text == "set")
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

            let key = if self.eat(TokenKind::LBracket) {
                let expr = self.parse_assignment()?;
                self.expect(TokenKind::RBracket, "expected ']' in computed property")?;
                PropKeyKind::Computed(expr)
            } else {
                PropKeyKind::Atom(self.parse_property_name()?)
            };

            let value = if prop_kind != PropKind::Init
                || is_generator
                || self.check(TokenKind::LParen)
            {
                if prop_kind == PropKind::Init {
                    prop_kind = PropKind::Method;
                }
                let data =
                    self.parse_function_params_and_body(None, prop_start, is_async, is_generator)?;
                let span = data.span;
                self.arena.alloc_expr(ExprKind::Function(data), span)
            } else if self.eat(TokenKind::Colon) {
                self.parse_assignment()?
            } else if let PropKeyKind::Atom(atom) = key {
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
