use js_common::{AtomId, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExprId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StmtId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VarKind {
    Let,
    Const,
    Var,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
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
    In,
    InstanceOf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogicalOp {
    And,
    Or,
    Nullish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Pos,
    Not,
    BitNot,
    TypeOf,
    Void,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    ModAssign,
    PowAssign,
    BitAndAssign,
    BitOrAssign,
    BitXorAssign,
    ShlAssign,
    ShrAssign,
    UShrAssign,
    AndAssign,
    OrAssign,
    NullishAssign,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOp {
    Inc,
    Dec,
}

#[derive(Clone, Debug)]
pub enum PropKeyKind {
    Atom(AtomId),
    Computed(ExprId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    Init,
    Get,
    Set,
    Method,
    Spread,
}

#[derive(Clone, Debug)]
pub struct ObjectProp {
    pub key: PropKeyKind,
    pub kind: PropKind,
    pub value: ExprId,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ArrayElem {
    Hole,
    Expr(ExprId),
    Spread(ExprId),
}

#[derive(Clone, Debug)]
pub enum CallArg {
    Expr(ExprId),
    Spread(ExprId),
}

#[derive(Clone, Debug)]
pub struct BindingProp {
    pub key: PropKeyKind,
    pub target: BindingPattern,
    pub default: Option<ExprId>,
}

#[derive(Clone, Debug)]
pub struct BindingArrayElem {
    pub target: BindingPattern,
    pub default: Option<ExprId>,
}

#[derive(Clone, Debug)]
pub enum BindingPattern {
    Ident(AtomId),
    Array {
        elems: Vec<Option<BindingArrayElem>>,
        rest: Option<Box<BindingPattern>>,
    },
    Object {
        props: Vec<BindingProp>,
        rest: Option<AtomId>,
    },
    /// Assignment-pattern expression used as a `for (lhs of rhs)` target
    /// (for example `for ([a, b] of iterable)` or `for (obj.x of iterable)`).
    Expr(ExprId),
}

#[derive(Clone, Debug)]
pub struct ParamSpec {
    pub pattern: BindingPattern,
    pub default: Option<ExprId>,
    pub is_rest: bool,
}

#[derive(Clone, Debug)]
pub struct FunctionData {
    pub name: Option<AtomId>,
    pub params: Vec<ParamSpec>,
    pub body: StmtId,
    pub is_arrow: bool,
    pub is_arrow_expr: bool,
    pub is_async: bool,
    pub is_generator: bool,
    pub is_strict: bool,
    pub is_method: bool,
    pub is_class_constructor: bool,
    pub expr_body: Option<ExprId>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ClassField {
    pub key: PropKeyKind,
    pub is_static: bool,
    pub init: Option<ExprId>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ClassMember {
    pub key: PropKeyKind,
    pub kind: PropKind,
    pub is_static: bool,
    pub func: FunctionData,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ClassStaticItem {
    Field(ClassField),
    Block(StmtId),
}

#[derive(Clone, Debug)]
pub struct ClassData {
    pub name: Option<AtomId>,
    pub super_class: Option<ExprId>,
    pub constructor: Option<FunctionData>,
    pub fields: Vec<ClassField>,
    pub static_items: Vec<ClassStaticItem>,
    pub members: Vec<ClassMember>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Undefined,
    Null,
    Bool(bool),
    Int(i32),
    Number(f64),
    BigInt(AtomId),
    String(AtomId),
    RegExp {
        pattern: AtomId,
        flags: AtomId,
    },
    TemplateLiteral {
        quasis: Vec<AtomId>,
        exprs: Vec<ExprId>,
    },
    TaggedTemplate {
        tag: ExprId,
        quasis: Vec<AtomId>,
        raw_quasis: Vec<AtomId>,
        exprs: Vec<ExprId>,
    },
    This,
    Super,
    NewTarget,
    ImportMeta,
    Ident(AtomId),
    Await(ExprId),
    Yield {
        arg: Option<ExprId>,
        delegate: bool,
    },
    ImportCall(ExprId),
    Binary {
        op: BinaryOp,
        left: ExprId,
        right: ExprId,
    },
    Logical {
        op: LogicalOp,
        left: ExprId,
        right: ExprId,
    },
    Unary {
        op: UnaryOp,
        expr: ExprId,
    },
    Assign {
        op: AssignOp,
        target: ExprId,
        value: ExprId,
    },
    Update {
        op: UpdateOp,
        prefix: bool,
        target: ExprId,
    },
    Conditional {
        test: ExprId,
        consequent: ExprId,
        alternate: ExprId,
    },
    Sequence(Vec<ExprId>),
    Call {
        callee: ExprId,
        args: Vec<CallArg>,
        optional: bool,
    },
    New {
        callee: ExprId,
        args: Vec<CallArg>,
    },
    MemberProp {
        object: ExprId,
        property: AtomId,
        optional: bool,
    },
    MemberElem {
        object: ExprId,
        index: ExprId,
        optional: bool,
    },
    ObjectLiteral(Vec<ObjectProp>),
    ArrayLiteral(Vec<ArrayElem>),
    Function(FunctionData),
    Class(ClassData),
}

#[derive(Clone, Debug)]
pub struct VarDeclarator {
    pub pattern: BindingPattern,
    pub init: Option<ExprId>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct SwitchCase {
    pub test: Option<ExprId>,
    pub body: Vec<StmtId>,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ImportSpecifier {
    Default(AtomId),
    Namespace(AtomId),
    Named { imported: AtomId, local: AtomId },
}

#[derive(Clone, Debug)]
pub struct ExportSpecifier {
    pub local: AtomId,
    pub exported: AtomId,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Empty,
    Block(Vec<StmtId>),
    VarDecl {
        kind: VarKind,
        decls: Vec<VarDeclarator>,
    },
    ExprStmt(ExprId),
    If {
        test: ExprId,
        consequent: StmtId,
        alternate: Option<StmtId>,
    },
    While {
        test: ExprId,
        body: StmtId,
    },
    DoWhile {
        body: StmtId,
        test: ExprId,
    },
    With {
        object: ExprId,
        body: StmtId,
    },
    For {
        init: Option<StmtId>,
        test: Option<ExprId>,
        update: Option<ExprId>,
        body: StmtId,
    },
    ForIn {
        var_kind: Option<VarKind>,
        target: BindingPattern,
        object: ExprId,
        body: StmtId,
    },
    ForOf {
        var_kind: Option<VarKind>,
        target: BindingPattern,
        iterable: ExprId,
        body: StmtId,
        is_await: bool,
    },
    Switch {
        discriminant: ExprId,
        cases: Vec<SwitchCase>,
    },
    Throw(ExprId),
    Try {
        block: StmtId,
        catch_param: Option<AtomId>,
        catch_body: Option<StmtId>,
        finally_body: Option<StmtId>,
    },
    Return(Option<ExprId>),
    Break(Option<AtomId>),
    Continue(Option<AtomId>),
    Labeled {
        label: AtomId,
        body: StmtId,
    },
    FunctionDecl(FunctionData),
    ClassDecl(ClassData),
    Import {
        specifiers: Vec<ImportSpecifier>,
        source: AtomId,
    },
    ExportNamed {
        decl: Option<StmtId>,
        specifiers: Vec<ExportSpecifier>,
        source: Option<AtomId>,
    },
    ExportAll {
        exported: Option<AtomId>,
        source: AtomId,
    },
    ExportDefault(ExprId),
    ExportDefaultDecl(StmtId),
}

#[derive(Debug, Default)]
pub struct AstArena {
    exprs: Vec<Expr>,
    stmts: Vec<Stmt>,
}

impl AstArena {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn alloc_expr(&mut self, kind: ExprKind, span: Span) -> ExprId {
        let id = ExprId(u32::try_from(self.exprs.len()).expect("AstArena expr overflow"));
        self.exprs.push(Expr { kind, span });
        id
    }

    #[inline]
    pub fn alloc_stmt(&mut self, kind: StmtKind, span: Span) -> StmtId {
        let id = StmtId(u32::try_from(self.stmts.len()).expect("AstArena stmt overflow"));
        self.stmts.push(Stmt { kind, span });
        id
    }

    #[inline]
    pub fn expr(&self, id: ExprId) -> &Expr {
        &self.exprs[id.0 as usize]
    }

    #[inline]
    pub fn stmt(&self, id: StmtId) -> &Stmt {
        &self.stmts[id.0 as usize]
    }

    #[inline]
    pub fn expr_count(&self) -> usize {
        self.exprs.len()
    }

    #[inline]
    pub fn stmt_count(&self) -> usize {
        self.stmts.len()
    }

    #[inline]
    pub fn clear(&mut self) {
        self.exprs.clear();
        self.stmts.clear();
    }
}

#[derive(Debug)]
pub struct Program {
    pub body: Vec<StmtId>,
    pub is_strict: bool,
}
