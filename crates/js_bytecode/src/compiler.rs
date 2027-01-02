use std::collections::HashMap;

use js_common::{AtomId, Span};
use js_syntax::{
    ArrayElem, AssignOp, AstArena, BinaryOp, BindingPattern, CallArg, ClassData, ClassField,
    ClassStaticItem, ExprId, ExprKind, FunctionData, ImportSpecifier, LogicalOp, Program,
    PropKeyKind, PropKind, StmtId, StmtKind, UnaryOp, UpdateOp, VarKind,
};

use crate::chunk::{
    BytecodeChunk, Constant, EvalBinding, EvalSite, EvalSource, EvalWithSource, ExceptionHandler,
    FunctionProto, UpvalueDesc,
};
use crate::isa::{Instruction, OpCode};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileError {
    pub message: String,
    pub span: Span,
}

const MAX_COMPILE_DEPTH: usize = 192;

pub fn compile_program(program: &Program, arena: &AstArena) -> Result<BytecodeChunk, CompileError> {
    let mut builder = ChunkBuilder { protos: Vec::new() };
    let mut ctx = FnCompiler::new(None, 0, false, false, false, None);
    ctx.is_script = true;
    ctx.is_strict = program.is_strict;

    let script_result_reg = ctx.alloc_reg(Span::DUMMY)?;
    ctx.emit(Instruction::abx(
        OpCode::LoadUndefined,
        script_result_reg,
        0,
    ));
    ctx.last_script_value_reg = Some(script_result_reg);

    ctx.hoist_statements(&program.body, arena, &mut builder, true)?;
    for &stmt_id in &program.body {
        ctx.compile_stmt(stmt_id, arena, &mut builder, true)?;
    }

    ctx.emit(Instruction::abx(OpCode::Return, script_result_reg, 0));

    let proto = ctx.finish();
    let entry_proto = builder.push_proto(proto);
    Ok(BytecodeChunk {
        protos: builder.protos,
        entry_proto,
    })
}

/// Compiles the source of a direct `eval` call. `outer_scopes` describes the
/// synthetic outer environment scopes supplied by the caller frame (synthetic
/// lexical-env objects and captured `with` objects, outermost first); each
/// boolean records whether that scope contributes a `with`-style receiver for
/// call expressions.
pub fn compile_eval_program(
    program: &Program,
    arena: &AstArena,
    outer_scopes: &[bool],
) -> Result<BytecodeChunk, CompileError> {
    let mut builder = ChunkBuilder { protos: Vec::new() };
    let mut ctx = FnCompiler::new(None, 0, false, false, false, None);
    ctx.is_script = true;
    ctx.is_eval = true;
    ctx.is_strict = program.is_strict;
    for &callable in outer_scopes {
        let slot = ctx.alloc_local_slot(Span::DUMMY)?;
        ctx.eval_scope_slots.push(slot);
        ctx.push_local(Local {
            name: AtomId::EMPTY,
            slot,
            scope_depth: 0,
            is_const: false,
            is_function_name: false,
            is_lexical: false,
            is_param: false,
            with_level: 0,
            is_captured: false,
            is_cell: false,
        });
        ctx.with_scopes.push(WithScope {
            source: WithSource::Local(slot),
            callable,
        });
    }

    let script_result_reg = ctx.alloc_reg(Span::DUMMY)?;
    ctx.emit(Instruction::abx(
        OpCode::LoadUndefined,
        script_result_reg,
        0,
    ));
    ctx.last_script_value_reg = Some(script_result_reg);

    ctx.hoist_statements(&program.body, arena, &mut builder, false)?;
    for &stmt_id in &program.body {
        ctx.compile_stmt(stmt_id, arena, &mut builder, true)?;
    }

    ctx.emit(Instruction::abx(OpCode::Return, script_result_reg, 0));

    let proto = ctx.finish();
    let entry_proto = builder.push_proto(proto);
    Ok(BytecodeChunk {
        protos: builder.protos,
        entry_proto,
    })
}

pub fn compile_module(program: &Program, arena: &AstArena) -> Result<BytecodeChunk, CompileError> {
    let mut builder = ChunkBuilder { protos: Vec::new() };
    let mut ctx = FnCompiler::new(None, 0, false, false, false, None);
    ctx.is_strict = true;
    ctx.is_module = true;
    ctx.is_async = true;

    let result_reg = ctx.alloc_reg(Span::DUMMY)?;
    ctx.emit(Instruction::abx(OpCode::LoadUndefined, result_reg, 0));

    ctx.hoist_module_body(&program.body, arena, &mut builder)?;
    for &stmt_id in &program.body {
        ctx.compile_module_stmt(stmt_id, arena, &mut builder)?;
    }

    ctx.emit(Instruction::abx(OpCode::Return, result_reg, 0));

    let proto = ctx.finish();
    let entry_proto = builder.push_proto(proto);
    Ok(BytecodeChunk {
        protos: builder.protos,
        entry_proto,
    })
}

fn add_module_lexical(
    lexicals: &mut Vec<(AtomId, bool, Span)>,
    names: &mut Vec<AtomId>,
    name: AtomId,
    is_const: bool,
    span: Span,
) -> Result<(), CompileError> {
    if names.contains(&name) {
        return Err(CompileError {
            message: "Identifier has already been declared".into(),
            span,
        });
    }
    names.push(name);
    lexicals.push((name, is_const, span));
    Ok(())
}

struct ChunkBuilder {
    protos: Vec<FunctionProto>,
}

impl ChunkBuilder {
    fn push_proto(&mut self, proto: FunctionProto) -> u32 {
        let idx = u32::try_from(self.protos.len()).expect("too many functions");
        self.protos.push(proto);
        idx
    }
}

#[derive(Clone, Debug)]
struct Local {
    name: AtomId,
    slot: u16,
    scope_depth: u32,
    is_const: bool,
    is_function_name: bool,
    is_lexical: bool,
    is_param: bool,
    /// Number of active with environments when this binding was created.
    with_level: usize,
    is_captured: bool,
    is_cell: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ConstantKey {
    Int(i32),
    Float(u64),
    Atom(AtomId),
    BigInt(AtomId),
}

impl ConstantKey {
    fn from_constant(c: Constant) -> Self {
        match c {
            Constant::Int(v) => Self::Int(v),
            Constant::Float(v) => Self::Float(v.to_bits()),
            Constant::Atom(v) => Self::Atom(v),
            Constant::BigInt(v) => Self::BigInt(v),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum WithSource {
    Local(u16),
    Upvalue(u16),
}

#[derive(Clone, Copy, Debug)]
struct WithScope {
    source: WithSource,
    callable: bool,
}

struct WithResolution {
    obj_reg: u8,
    flag_reg: u8,
    saved_next_reg: u8,
}

#[derive(Clone)]
struct FinallyCtx {
    stmt: StmtId,
    loop_level: usize,
    with_scopes: Vec<WithScope>,
}

#[derive(Clone, Copy)]
struct IterCloseInfo {
    iter_reg: u8,
    closed_reg: u8,
    is_async: bool,
}

struct LoopCtx {
    labels: Vec<AtomId>,
    scope_depth: u32,
    is_loop: bool,
    allow_unlabeled_break: bool,
    break_jumps: Vec<usize>,
    continue_jumps: Vec<usize>,
    iterator_close: Option<IterCloseInfo>,
}

struct FnCompiler {
    name: Option<AtomId>,
    param_count: u8,
    function_length: u8,
    is_async: bool,
    is_generator: bool,
    is_arrow: bool,
    is_strict: bool,
    is_method: bool,
    is_class_constructor: bool,
    is_derived_constructor: bool,
    /// True inside class field initializers and static blocks, where
    /// `new.target` evaluates to `undefined` and arrows inherit that.
    new_target_is_undefined: bool,
    is_script: bool,
    is_module: bool,
    is_eval: bool,
    in_params: bool,
    arguments_slot: Option<u16>,
    arguments_init_pc: Option<usize>,
    arguments_used: bool,
    default_export_slot: Option<u16>,
    pending_super_fields: Vec<ClassField>,
    pending_labels: Vec<AtomId>,
    code: Vec<Instruction>,
    constants: Vec<Constant>,
    constant_indices: HashMap<ConstantKey, u16>,
    locals: Vec<Local>,
    /// Indices into `locals` for each active name, in declaration order.
    local_names: HashMap<AtomId, Vec<usize>>,
    /// Active local index by slot, for O(1) slot metadata lookups.
    local_slots: HashMap<u16, usize>,
    upvalues: Vec<UpvalueDesc>,
    upvalue_with_levels: Vec<usize>,
    /// Active with environments in lexical scope order, outermost first.
    with_scopes: Vec<WithScope>,
    nested_protos: Vec<u32>,
    exception_handlers: Vec<ExceptionHandler>,
    scope_depth: u32,
    next_reg: u8,
    max_regs: u8,
    next_spill_slot: u16,
    max_spill_slot: u16,
    ic_count: u16,
    loops: Vec<LoopCtx>,
    finally_stack: Vec<FinallyCtx>,
    enclosing: Option<Box<FnCompiler>>,
    last_script_value_reg: Option<u8>,
    eval_sites: Vec<EvalSite>,
    eval_scope_slots: Vec<u16>,
    depth: usize,
    call_depth: usize,
}

struct ArrayCompileSnapshot {
    code_len: usize,
    constants_len: usize,
    ic_count: u16,
    handlers_len: usize,
    nested_len: usize,
    upvalues_len: usize,
    protos_len: usize,
    eval_sites_len: usize,
    next_reg: u8,
    max_regs: u8,
    next_spill_slot: u16,
    max_spill_slot: u16,
    call_depth: usize,
    captured: Vec<bool>,
}

type UpvalueResolution = (u16, bool, bool, bool, usize);

#[derive(Clone, Copy)]
enum ResolvedVar {
    Local {
        slot: u16,
        is_const: bool,
        is_cell: bool,
        is_function_name: bool,
        with_level: usize,
    },
    Upvalue {
        index: u16,
        is_const: bool,
        is_cell: bool,
        is_function_name: bool,
        with_level: usize,
    },
    Global,
}

#[derive(Clone, Copy)]
enum SpillTarget {
    Spill(u16),
    Reg(u8),
}

#[derive(Clone, Copy)]
enum CallShape {
    PlainExpr(ExprId),
    Ident {
        atom: AtomId,
        var: ResolvedVar,
        with_callable: bool,
    },
    MemberProp {
        object: ExprId,
        property: AtomId,
        mem_opt: bool,
    },
    MemberElem {
        object: ExprId,
        index: ExprId,
        mem_opt: bool,
    },
}

struct PendingCall {
    dst: SpillTarget,
    saved_next: u8,
    saved_spill: u16,
    span: Span,
    is_method: bool,
    use_array: bool,
    optional: bool,
    args_len: usize,
    receiver_slot: u16,
    callee_slot: u16,
    key_slot: Option<u16>,
    args_base_slot: u16,
    args_arr_slot: u16,
    args_scratch_slot: u16,
    property: Option<AtomId>,
    mem_opt: bool,
    opt_jmp: Option<usize>,
    call_opt: Option<usize>,
    eval_site: Option<u16>,
}

struct PendingNew {
    dst: SpillTarget,
    saved_next: u8,
    saved_spill: u16,
    span: Span,
    use_array: bool,
    args_len: usize,
    callee_slot: u16,
    args_base_slot: u16,
    args_arr_slot: u16,
    args_scratch_slot: u16,
}

enum PendingNode {
    Call(PendingCall),
    New(PendingNew),
}

enum SpillTask {
    Eval { expr: ExprId, target: SpillTarget },
    NewArgsArray { state: usize },
    SpreadPush { state: usize, spread: bool },
    ReceiverCheck { state: usize },
    MemberPropGet { state: usize },
    MemberElemGet { state: usize },
    CalleeCheck { state: usize },
    FinishCall { state: usize },
    FinishNew { state: usize },
}

impl ResolvedVar {
    fn is_function_name(&self) -> bool {
        match self {
            ResolvedVar::Local {
                is_function_name, ..
            }
            | ResolvedVar::Upvalue {
                is_function_name, ..
            } => *is_function_name,
            ResolvedVar::Global => false,
        }
    }

    fn with_level(&self) -> usize {
        match self {
            ResolvedVar::Local { with_level, .. } | ResolvedVar::Upvalue { with_level, .. } => {
                *with_level
            }
            ResolvedVar::Global => 0,
        }
    }

    fn is_const(&self) -> bool {
        match self {
            ResolvedVar::Local { is_const, .. } | ResolvedVar::Upvalue { is_const, .. } => {
                *is_const
            }
            ResolvedVar::Global => false,
        }
    }
}

fn is_anonymous_function_definition(arena: &AstArena, expr_id: ExprId) -> bool {
    match &arena.expr(expr_id).kind {
        ExprKind::Function(data) => data.name.is_none(),
        ExprKind::Class(data) => data.name.is_none(),
        _ => false,
    }
}

fn collect_pattern_idents(pattern: &BindingPattern, out: &mut Vec<AtomId>) {
    match pattern {
        BindingPattern::Ident(a) => out.push(*a),
        BindingPattern::Expr(_) => {}
        BindingPattern::Array { elems, rest } => {
            for e in elems.iter().flatten() {
                collect_pattern_idents(&e.target, out);
            }
            if let Some(r) = rest {
                collect_pattern_idents(r, out);
            }
        }
        BindingPattern::Object { props, rest } => {
            for p in props {
                collect_pattern_idents(&p.target, out);
            }
            if let Some(r) = rest {
                out.push(*r);
            }
        }
    }
}

fn collect_hoisted_var_names(stmt_id: StmtId, arena: &AstArena, out: &mut Vec<(AtomId, Span)>) {
    let stmt = arena.stmt(stmt_id);
    match &stmt.kind {
        StmtKind::VarDecl {
            kind: VarKind::Var,
            decls,
        } => {
            let mut names = Vec::new();
            for d in decls {
                names.clear();
                collect_pattern_idents(&d.pattern, &mut names);
                for &name in &names {
                    out.push((name, d.span));
                }
            }
        }
        StmtKind::Block(list) => {
            for &s in list {
                collect_hoisted_var_names(s, arena, out);
            }
        }
        StmtKind::If {
            consequent,
            alternate,
            ..
        } => {
            collect_hoisted_var_names(*consequent, arena, out);
            if let Some(alt) = alternate {
                collect_hoisted_var_names(*alt, arena, out);
            }
        }
        StmtKind::While { body, .. } | StmtKind::DoWhile { body, .. } => {
            collect_hoisted_var_names(*body, arena, out);
        }
        StmtKind::For { init, body, .. } => {
            if let Some(init_stmt) = init {
                collect_hoisted_var_names(*init_stmt, arena, out);
            }
            collect_hoisted_var_names(*body, arena, out);
        }
        StmtKind::ForIn {
            var_kind: Some(VarKind::Var),
            target,
            body,
            ..
        } => {
            let mut names = Vec::new();
            collect_pattern_idents(target, &mut names);
            for name in names {
                out.push((name, stmt.span));
            }
            collect_hoisted_var_names(*body, arena, out);
        }
        StmtKind::ForOf {
            var_kind: Some(VarKind::Var),
            target,
            body,
            ..
        } => {
            let mut names = Vec::new();
            collect_pattern_idents(target, &mut names);
            for name in names {
                out.push((name, stmt.span));
            }
            collect_hoisted_var_names(*body, arena, out);
        }
        StmtKind::Switch { cases, .. } => {
            for c in cases {
                for &s in &c.body {
                    collect_hoisted_var_names(s, arena, out);
                }
            }
        }
        StmtKind::Try {
            block,
            catch_body,
            finally_body,
            ..
        } => {
            collect_hoisted_var_names(*block, arena, out);
            if let Some(cb) = catch_body {
                collect_hoisted_var_names(*cb, arena, out);
            }
            if let Some(fb) = finally_body {
                collect_hoisted_var_names(*fb, arena, out);
            }
        }
        StmtKind::Labeled { body, .. } => {
            collect_hoisted_var_names(*body, arena, out);
        }
        StmtKind::With { body, .. } => {
            collect_hoisted_var_names(*body, arena, out);
        }
        StmtKind::ExportNamed {
            decl: Some(inner), ..
        } => {
            collect_hoisted_var_names(*inner, arena, out);
        }
        _ => {}
    }
}

/// Collects the `var`-declared names (including hoisted `var` declarations in
/// nested blocks and top-level function declarations) of an eval script.
pub fn eval_var_declared_names(program: &Program, arena: &AstArena) -> Vec<AtomId> {
    let mut raw = Vec::new();
    for &stmt_id in &program.body {
        let stmt = arena.stmt(stmt_id);
        match &stmt.kind {
            StmtKind::FunctionDecl(data) => {
                if let Some(name) = data.name {
                    raw.push((name, stmt.span));
                }
            }
            _ => collect_hoisted_var_names(stmt_id, arena, &mut raw),
        }
    }
    let mut names = Vec::new();
    for (name, _) in raw {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

fn push_script_lexical(
    lexicals: &mut Vec<(AtomId, bool, Span)>,
    name: AtomId,
    is_const: bool,
    span: Span,
) -> Result<(), CompileError> {
    if lexicals.iter().any(|&(existing, _, _)| existing == name) {
        return Err(CompileError {
            message: "Identifier has already been declared".into(),
            span,
        });
    }
    lexicals.push((name, is_const, span));
    Ok(())
}

impl FnCompiler {
    fn new(
        name: Option<AtomId>,
        param_count: u8,
        is_async: bool,
        is_generator: bool,
        is_arrow: bool,
        enclosing: Option<FnCompiler>,
    ) -> Self {
        Self {
            name,
            param_count,
            function_length: param_count,
            is_async,
            is_generator,
            is_arrow,
            is_strict: false,
            is_method: false,
            is_class_constructor: false,
            is_derived_constructor: false,
            new_target_is_undefined: false,
            is_script: false,
            is_module: false,
            is_eval: false,
            in_params: false,
            arguments_slot: None,
            arguments_init_pc: None,
            arguments_used: false,
            default_export_slot: None,
            pending_super_fields: Vec::new(),
            pending_labels: Vec::new(),
            code: Vec::new(),
            constants: Vec::new(),
            constant_indices: HashMap::new(),
            locals: Vec::new(),
            local_names: HashMap::new(),
            local_slots: HashMap::new(),
            upvalues: Vec::new(),
            upvalue_with_levels: Vec::new(),
            with_scopes: Vec::new(),
            nested_protos: Vec::new(),
            exception_handlers: Vec::new(),
            scope_depth: 0,
            next_reg: 0,
            max_regs: 0,
            next_spill_slot: 256,
            max_spill_slot: 256,
            ic_count: 0,
            loops: Vec::new(),
            finally_stack: Vec::new(),
            enclosing: enclosing.map(Box::new),
            last_script_value_reg: None,
            eval_sites: Vec::new(),
            eval_scope_slots: Vec::new(),
            depth: 0,
            call_depth: 0,
        }
    }

    fn enter_compile_depth(&mut self, span: Span) -> Result<(), CompileError> {
        if self.depth >= MAX_COMPILE_DEPTH {
            return Err(CompileError {
                message: "maximum compiler nesting depth exceeded".into(),
                span,
            });
        }
        self.depth += 1;
        Ok(())
    }

    fn alloc_reg(&mut self, span: Span) -> Result<u8, CompileError> {
        let r = self.next_reg;
        if r == u8::MAX {
            return Err(CompileError {
                message: "function exceeded 255 register limit".into(),
                span,
            });
        }
        self.next_reg += 1;
        if self.next_reg > self.max_regs {
            self.max_regs = self.next_reg;
        }
        Ok(r)
    }

    fn alloc_temp(&mut self, span: Span) -> Result<u8, CompileError> {
        self.alloc_reg(span)
    }

    fn array_compile_snapshot(&self, builder: &ChunkBuilder) -> ArrayCompileSnapshot {
        ArrayCompileSnapshot {
            code_len: self.code.len(),
            constants_len: self.constants.len(),
            ic_count: self.ic_count,
            handlers_len: self.exception_handlers.len(),
            nested_len: self.nested_protos.len(),
            upvalues_len: self.upvalues.len(),
            protos_len: builder.protos.len(),
            eval_sites_len: self.eval_sites.len(),
            next_reg: self.next_reg,
            max_regs: self.max_regs,
            next_spill_slot: self.next_spill_slot,
            max_spill_slot: self.max_spill_slot,
            call_depth: self.call_depth,
            captured: self.locals.iter().map(|local| local.is_captured).collect(),
        }
    }

    fn restore_array_compile_snapshot(
        &mut self,
        builder: &mut ChunkBuilder,
        snapshot: ArrayCompileSnapshot,
    ) {
        self.code.truncate(snapshot.code_len);
        self.constants.truncate(snapshot.constants_len);
        self.constant_indices
            .retain(|_, idx| usize::from(*idx) < snapshot.constants_len);
        self.ic_count = snapshot.ic_count;
        self.exception_handlers.truncate(snapshot.handlers_len);
        self.nested_protos.truncate(snapshot.nested_len);
        self.upvalues.truncate(snapshot.upvalues_len);
        self.upvalue_with_levels.truncate(snapshot.upvalues_len);
        builder.protos.truncate(snapshot.protos_len);
        self.eval_sites.truncate(snapshot.eval_sites_len);
        self.next_reg = snapshot.next_reg;
        self.max_regs = snapshot.max_regs;
        self.next_spill_slot = snapshot.next_spill_slot;
        self.max_spill_slot = snapshot.max_spill_slot;
        self.call_depth = snapshot.call_depth;
        for (local, captured) in self.locals.iter_mut().zip(snapshot.captured) {
            local.is_captured = captured;
        }
    }

    fn compile_array_literal_fast(
        &mut self,
        elems: &[ArrayElem],
        dst: u8,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
        span: Span,
    ) -> Result<(), CompileError> {
        let start_reg = self.alloc_temp_block(elems.len() as u8, span)?;
        for (i, el) in elems.iter().enumerate() {
            match el {
                ArrayElem::Hole => {
                    self.emit(Instruction::abx(OpCode::LoadTdz, start_reg + i as u8, 0));
                }
                ArrayElem::Expr(e) => {
                    self.compile_expr(*e, start_reg + i as u8, arena, builder)?;
                }
                ArrayElem::Spread(_) => unreachable!(),
            }
        }
        self.emit(Instruction::abc(
            OpCode::NewArray,
            dst,
            start_reg,
            elems.len() as u8,
        ));
        Ok(())
    }

    fn compile_array_literal_slow(
        &mut self,
        elems: &[ArrayElem],
        dst: u8,
        saved: u8,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
        span: Span,
    ) -> Result<(), CompileError> {
        let arr_reg = if dst < saved {
            self.alloc_temp(span)?
        } else {
            if dst >= self.next_reg {
                self.next_reg = dst + 1;
                if self.next_reg > self.max_regs {
                    self.max_regs = self.next_reg;
                }
            }
            dst
        };
        let tmp = self.alloc_temp(span)?;
        self.emit(Instruction::abc(OpCode::NewArray, arr_reg, 0, 0));
        for el in elems {
            match el {
                ArrayElem::Hole => {
                    self.emit(Instruction::abx(OpCode::LoadTdz, tmp, 0));
                    self.emit(Instruction::abc(OpCode::SpreadPush, arr_reg, tmp, 1));
                }
                ArrayElem::Expr(e) => {
                    self.compile_expr(*e, tmp, arena, builder)?;
                    self.emit(Instruction::abc(OpCode::SpreadPush, arr_reg, tmp, 1));
                }
                ArrayElem::Spread(e) => {
                    self.compile_expr(*e, tmp, arena, builder)?;
                    self.emit(Instruction::abc(OpCode::SpreadPush, arr_reg, tmp, 0));
                }
            }
        }
        if arr_reg != dst {
            self.emit(Instruction::abc(OpCode::Move, dst, arr_reg, 0));
        }
        Ok(())
    }

    fn reserve_spill_slots(&mut self, count: usize, span: Span) -> Result<u16, CompileError> {
        let start = self.next_spill_slot;
        let end = (start as usize)
            .checked_add(count)
            .and_then(|v| u16::try_from(v).ok())
            .ok_or(CompileError {
                message: "function exceeded 65535 local slot limit".into(),
                span,
            })?;
        self.next_spill_slot = end;
        if end > self.max_spill_slot {
            self.max_spill_slot = end;
        }
        Ok(start)
    }

    fn compile_expr_to_spill(
        &mut self,
        expr: ExprId,
        slot: u16,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let span = arena.expr(expr).span;
        if let ExprKind::Call {
            callee,
            args,
            optional,
        } = &arena.expr(expr).kind
        {
            let is_super = matches!(arena.expr(*callee).kind, ExprKind::Super);
            let is_super_method = matches!(
                &arena.expr(*callee).kind,
                ExprKind::MemberProp { object, .. }
                    if matches!(arena.expr(*object).kind, ExprKind::Super)
            );
            if !is_super && !is_super_method {
                return self.compile_spilled_call_iter(
                    *callee,
                    args,
                    *optional,
                    SpillTarget::Spill(slot),
                    span,
                    arena,
                    builder,
                );
            }
        } else if let ExprKind::New { callee, args } = &arena.expr(expr).kind {
            return self.compile_spilled_new_iter(
                *callee,
                args,
                SpillTarget::Spill(slot),
                span,
                arena,
                builder,
            );
        }
        let saved = self.next_reg;
        let tmp = self.alloc_temp(span)?;
        self.compile_expr(expr, tmp, arena, builder)?;
        self.emit_store_local(slot, tmp);
        self.next_reg = saved;
        Ok(())
    }

    fn emit_spill_nullish_jump(&mut self, slot: u16, span: Span) -> Result<usize, CompileError> {
        let saved = self.next_reg;
        let tmp = self.alloc_temp(span)?;
        self.emit_load_local(tmp, slot);
        let jmp = self.emit_jump(OpCode::JumpIfNullish, tmp);
        self.next_reg = saved;
        Ok(jmp)
    }

    fn alloc_temp_block(&mut self, count: u8, span: Span) -> Result<u8, CompileError> {
        let start = self.next_reg;
        if (start as u16) + (count as u16) > 255 {
            return Err(CompileError {
                message: "expression exceeded 255 register limit".into(),
                span,
            });
        }
        self.next_reg += count;
        if self.next_reg > self.max_regs {
            self.max_regs = self.next_reg;
        }
        Ok(start)
    }

    fn emit(&mut self, inst: Instruction) -> usize {
        let idx = self.code.len();
        self.code.push(inst);
        idx
    }

    fn emit_call_instruction(
        &mut self,
        normal: OpCode,
        direct_eval: OpCode,
        dst: u8,
        callee: u8,
        third: u8,
        eval_site: Option<u16>,
    ) {
        if let Some(site) = eval_site {
            self.emit(Instruction::abc(direct_eval, dst, callee, third));
            self.emit(Instruction::prop_extra(site, 0));
        } else {
            self.emit(Instruction::abc(normal, dst, callee, third));
        }
    }

    fn emit_jump(&mut self, op: OpCode, cond_reg: u8) -> usize {
        self.emit(Instruction::asbx(op, cond_reg, 0))
    }

    fn emit_set_function_name(
        &mut self,
        value_reg: u8,
        name: AtomId,
        span: Span,
    ) -> Result<(), CompileError> {
        let c = self.add_const(Constant::Atom(name), span)?;
        self.emit(Instruction::abx(OpCode::SetFunctionName, value_reg, c));
        Ok(())
    }

    fn patch_jump(
        &mut self,
        jump_idx: usize,
        target_idx: usize,
        span: Span,
    ) -> Result<(), CompileError> {
        let rel = (target_idx as isize) - ((jump_idx + 1) as isize);
        let sbx = i16::try_from(rel).map_err(|_| CompileError {
            message: "jump offset out of 16-bit signed range".into(),
            span,
        })?;
        let orig = self.code[jump_idx];
        self.code[jump_idx] = Instruction::asbx(orig.op(), orig.a(), sbx);
        Ok(())
    }

    fn add_const(&mut self, c: Constant, span: Span) -> Result<u16, CompileError> {
        let key = ConstantKey::from_constant(c);
        if let Some(&idx) = self.constant_indices.get(&key) {
            return Ok(idx);
        }
        let idx = u16::try_from(self.constants.len()).map_err(|_| CompileError {
            message: "constant pool exceeded u16::MAX".into(),
            span,
        })?;
        self.constants.push(c);
        self.constant_indices.insert(key, idx);
        Ok(idx)
    }

    fn alloc_ic_slot(&mut self, span: Span) -> Result<u16, CompileError> {
        let slot = self.ic_count;
        if slot == u16::MAX {
            return Err(CompileError {
                message: "inline cache slot overflow".into(),
                span,
            });
        }
        self.ic_count += 1;
        Ok(slot)
    }

    fn add_nested_proto(&mut self, proto_id: u32, span: Span) -> Result<u16, CompileError> {
        let idx = u16::try_from(self.nested_protos.len()).map_err(|_| CompileError {
            message: "nested function count exceeded u16::MAX".into(),
            span,
        })?;
        self.nested_protos.push(proto_id);
        Ok(idx)
    }

    fn begin_scope(&mut self) {
        self.scope_depth += 1;
    }

    fn alloc_local_slot(&mut self, span: Span) -> Result<u16, CompileError> {
        if self.next_spill_slot == 256 && self.next_reg < 160 {
            let r = self.alloc_reg(span)?;
            return Ok(u16::from(r));
        }
        let s = self.next_spill_slot;
        if s == u16::MAX {
            return Err(CompileError {
                message: "function exceeded 65535 local slot limit".into(),
                span,
            });
        }
        self.next_spill_slot += 1;
        if self.next_spill_slot > self.max_spill_slot {
            self.max_spill_slot = self.next_spill_slot;
        }
        Ok(s)
    }

    fn emit_load_local(&mut self, dst: u8, slot: u16) {
        if let Ok(r) = u8::try_from(slot) {
            if dst != r {
                self.emit(Instruction::abc(OpCode::Move, dst, r, 0));
            }
        } else {
            self.emit(Instruction::abx(OpCode::GetLocalWide, dst, slot));
        }
    }

    fn emit_store_local(&mut self, slot: u16, src: u8) {
        if let Ok(r) = u8::try_from(slot) {
            if r != src {
                self.emit(Instruction::abc(OpCode::Move, r, src, 0));
            }
        } else {
            self.emit(Instruction::abx(OpCode::SetLocalWide, src, slot));
        }
    }

    fn binding_is_cell(&self) -> bool {
        self.is_module && self.enclosing.is_none() && self.scope_depth == 0
    }

    fn emit_new_cell_slot(
        &mut self,
        slot: u16,
        is_tdz: bool,
        span: Span,
    ) -> Result<(), CompileError> {
        let flag = if is_tdz { 1 } else { 0 };
        if let Ok(reg) = u8::try_from(slot) {
            self.emit(Instruction::abx(OpCode::NewCell, reg, flag));
        } else {
            let saved = self.next_reg;
            let tmp = self.alloc_temp(span)?;
            self.emit(Instruction::abx(OpCode::NewCell, tmp, flag));
            self.emit(Instruction::abx(OpCode::SetLocalWide, tmp, slot));
            self.next_reg = saved;
        }
        Ok(())
    }

    fn emit_set_cell_slot(
        &mut self,
        slot: u16,
        src: u8,
        checked: bool,
        span: Span,
    ) -> Result<(), CompileError> {
        let op = if checked {
            OpCode::SetCell
        } else {
            OpCode::InitCell
        };
        if let Ok(reg) = u8::try_from(slot) {
            self.emit(Instruction::abc(op, reg, src, 0));
        } else {
            let saved = self.next_reg;
            let tmp = self.alloc_temp(span)?;
            self.emit(Instruction::abx(OpCode::GetLocalWide, tmp, slot));
            self.emit(Instruction::abc(op, tmp, src, 0));
            self.next_reg = saved;
        }
        Ok(())
    }

    fn emit_load_resolved(
        &mut self,
        dst: u8,
        name: AtomId,
        var: &ResolvedVar,
        span: Span,
    ) -> Result<(), CompileError> {
        match *var {
            ResolvedVar::Local {
                slot,
                is_cell,
                is_const: _,
                is_function_name: _,
                with_level: _,
            } => {
                if is_cell {
                    if let Ok(cell_reg) = u8::try_from(slot) {
                        self.emit(Instruction::abc(OpCode::GetCell, dst, cell_reg, 0));
                    } else {
                        let saved = self.next_reg;
                        let tmp = self.alloc_temp(span)?;
                        self.emit(Instruction::abx(OpCode::GetLocalWide, tmp, slot));
                        self.emit(Instruction::abc(OpCode::GetCell, dst, tmp, 0));
                        self.next_reg = saved;
                    }
                } else {
                    self.emit_check_tdz(slot);
                    self.emit_load_local(dst, slot);
                }
            }
            ResolvedVar::Upvalue {
                index,
                is_cell,
                is_const: _,
                is_function_name: _,
                with_level: _,
            } => {
                if is_cell {
                    let saved = self.next_reg;
                    let tmp = self.alloc_temp(span)?;
                    self.emit(Instruction::abx(OpCode::GetUpval, tmp, index));
                    self.emit(Instruction::abc(OpCode::GetCell, dst, tmp, 0));
                    self.next_reg = saved;
                } else {
                    self.emit(Instruction::abx(OpCode::GetUpval, dst, index));
                }
            }
            ResolvedVar::Global => {
                if name == AtomId::ARGUMENTS && self.enclosing.is_some() {
                    self.emit(Instruction::abx(OpCode::LoadArguments, dst, 0));
                } else {
                    let c = self.add_const(Constant::Atom(name), span)?;
                    self.emit(Instruction::abx(OpCode::GetGlobal, dst, c));
                }
            }
        }
        Ok(())
    }

    fn local_slot_is_cell(&self, slot: u16) -> bool {
        self.local_by_slot(slot).is_some_and(|l| l.is_cell)
    }

    fn emit_store_resolved(
        &mut self,
        src: u8,
        name: AtomId,
        var: &ResolvedVar,
        checked: bool,
        span: Span,
    ) -> Result<(), CompileError> {
        let cell_op = if checked {
            OpCode::SetCell
        } else {
            OpCode::InitCell
        };
        match *var {
            ResolvedVar::Local {
                slot,
                is_cell,
                is_const: _,
                is_function_name: _,
                with_level: _,
            } => {
                if is_cell {
                    self.emit_set_cell_slot(slot, src, checked, span)?;
                } else {
                    self.emit_store_local(slot, src);
                }
            }
            ResolvedVar::Upvalue {
                index,
                is_cell,
                is_const: _,
                is_function_name: _,
                with_level: _,
            } => {
                if is_cell {
                    let saved = self.next_reg;
                    let tmp = self.alloc_temp(span)?;
                    self.emit(Instruction::abx(OpCode::GetUpval, tmp, index));
                    self.emit(Instruction::abc(cell_op, tmp, src, 0));
                    self.next_reg = saved;
                } else {
                    self.emit(Instruction::abx(OpCode::SetUpval, src, index));
                }
            }
            ResolvedVar::Global => {
                let c = self.add_const(Constant::Atom(name), span)?;
                self.emit(Instruction::abx(OpCode::SetGlobal, src, c));
            }
        }
        Ok(())
    }

    fn emit_load_special_to_slot(
        &mut self,
        op: OpCode,
        slot: u16,
        span: Span,
    ) -> Result<(), CompileError> {
        if let Ok(reg) = u8::try_from(slot) {
            self.emit(Instruction::abx(op, reg, 0));
        } else {
            let saved = self.next_reg;
            let tmp = self.alloc_temp(span)?;
            self.emit(Instruction::abx(op, tmp, 0));
            self.emit(Instruction::abx(OpCode::SetLocalWide, tmp, slot));
            self.next_reg = saved;
        }
        Ok(())
    }

    fn emit_assignment_store(
        &mut self,
        src: u8,
        name: AtomId,
        var: &ResolvedVar,
        span: Span,
    ) -> Result<(), CompileError> {
        if var.is_function_name() {
            if self.is_strict {
                self.emit(Instruction::abx(OpCode::ThrowTypeError, 0, 0));
            }
            return Ok(());
        }
        self.emit_store_resolved(src, name, var, true, span)
    }

    fn emit_get_prop_atom(
        &mut self,
        dst: u8,
        obj_reg: u8,
        atom: AtomId,
        span: Span,
    ) -> Result<(), CompileError> {
        let c = self.add_const(Constant::Atom(atom), span)?;
        self.emit(Instruction::abc(
            OpCode::WithGetBindingValue,
            dst,
            obj_reg,
            0,
        ));
        self.emit(Instruction::prop_extra(c, 0));
        Ok(())
    }

    fn emit_set_prop_atom(
        &mut self,
        obj_reg: u8,
        val_reg: u8,
        atom: AtomId,
        span: Span,
    ) -> Result<(), CompileError> {
        let c = self.add_const(Constant::Atom(atom), span)?;
        let ic = self.alloc_ic_slot(span)?;
        self.emit(Instruction::abc(
            OpCode::WithSetBindingValue,
            obj_reg,
            val_reg,
            0,
        ));
        self.emit(Instruction::prop_extra(c, ic));
        Ok(())
    }

    /// Resolves `atom` against with environments entered after the static
    /// binding was created. Checks run innermost-first and leave the matching
    /// object in `obj_reg` with `flag_reg` set to true.
    fn emit_with_resolution(
        &mut self,
        atom: AtomId,
        binding_with_level: usize,
        span: Span,
    ) -> Result<Option<WithResolution>, CompileError> {
        let total = self.with_scopes.len();
        if total <= binding_with_level {
            return Ok(None);
        }
        let saved = self.next_reg;
        let obj_reg = self.alloc_temp(span)?;
        let flag_reg = self.alloc_temp(span)?;
        self.emit(Instruction::abx(OpCode::LoadBool, flag_reg, 0));
        let mut found_jumps = Vec::new();
        for idx in (binding_with_level..total).rev() {
            let scope = self.with_scopes[idx];
            match scope.source {
                WithSource::Local(slot) => self.emit_load_local(obj_reg, slot),
                WithSource::Upvalue(index) => {
                    self.emit(Instruction::abx(OpCode::GetUpval, obj_reg, index));
                }
            }
            let c = self.add_const(Constant::Atom(atom), span)?;
            self.emit(Instruction::abc(
                OpCode::WithHasBinding,
                flag_reg,
                obj_reg,
                0,
            ));
            self.emit(Instruction::prop_extra(c, 0));
            found_jumps.push(self.emit_jump(OpCode::JumpIfTrue, flag_reg));
        }
        let resolved_pc = self.code.len();
        for jump in found_jumps {
            self.patch_jump(jump, resolved_pc, span)?;
        }
        Ok(Some(WithResolution {
            obj_reg,
            flag_reg,
            saved_next_reg: saved,
        }))
    }

    fn emit_static_typeof_ident(
        &mut self,
        dst: u8,
        atom: AtomId,
        var: &ResolvedVar,
        span: Span,
    ) -> Result<(), CompileError> {
        if matches!(var, ResolvedVar::Global)
            && !(atom == AtomId::ARGUMENTS && self.enclosing.is_some())
        {
            let c = self.add_const(Constant::Atom(atom), span)?;
            self.emit(Instruction::abx(OpCode::GetGlobalOrUndef, dst, c));
        } else {
            self.emit_load_resolved(dst, atom, var, span)?;
        }
        self.emit(Instruction::abc(OpCode::TypeOf, dst, dst, 0));
        Ok(())
    }

    fn emit_load_var_with(
        &mut self,
        dst: u8,
        atom: AtomId,
        var: &ResolvedVar,
        span: Span,
    ) -> Result<(), CompileError> {
        if let Some(res) = self.emit_with_resolution(atom, var.with_level(), span)? {
            let jmp_fallback = self.emit_jump(OpCode::JumpIfFalse, res.flag_reg);
            self.emit_get_prop_atom(dst, res.obj_reg, atom, span)?;
            let jmp_end = self.emit_jump(OpCode::Jump, 0);
            let fallback_pc = self.code.len();
            self.patch_jump(jmp_fallback, fallback_pc, span)?;
            self.emit_load_resolved(dst, atom, var, span)?;
            let end_pc = self.code.len();
            self.patch_jump(jmp_end, end_pc, span)?;
            self.next_reg = res.saved_next_reg;
        } else {
            self.emit_load_resolved(dst, atom, var, span)?;
        }
        Ok(())
    }

    fn emit_typeof_ident_with(
        &mut self,
        dst: u8,
        atom: AtomId,
        span: Span,
    ) -> Result<(), CompileError> {
        let var = self.resolve_var(atom, span)?;
        if let Some(res) = self.emit_with_resolution(atom, var.with_level(), span)? {
            let jmp_fallback = self.emit_jump(OpCode::JumpIfFalse, res.flag_reg);
            self.emit_get_prop_atom(dst, res.obj_reg, atom, span)?;
            self.emit(Instruction::abc(OpCode::TypeOf, dst, dst, 0));
            let jmp_end = self.emit_jump(OpCode::Jump, 0);
            let fallback_pc = self.code.len();
            self.patch_jump(jmp_fallback, fallback_pc, span)?;
            self.emit_static_typeof_ident(dst, atom, &var, span)?;
            let end_pc = self.code.len();
            self.patch_jump(jmp_end, end_pc, span)?;
            self.next_reg = res.saved_next_reg;
        } else {
            self.emit_static_typeof_ident(dst, atom, &var, span)?;
        }
        Ok(())
    }

    fn emit_static_delete_ident(
        &mut self,
        dst: u8,
        atom: AtomId,
        var: &ResolvedVar,
        span: Span,
    ) -> Result<(), CompileError> {
        match var {
            ResolvedVar::Local { .. } | ResolvedVar::Upvalue { .. } => {
                self.emit(Instruction::abx(OpCode::LoadBool, dst, 0));
            }
            ResolvedVar::Global => {
                let c = self.add_const(Constant::Atom(atom), span)?;
                self.emit(Instruction::abx(OpCode::DeleteGlobal, dst, c));
            }
        }
        Ok(())
    }

    fn emit_delete_ident_with(
        &mut self,
        dst: u8,
        atom: AtomId,
        span: Span,
    ) -> Result<(), CompileError> {
        let var = self.resolve_var(atom, span)?;
        if let Some(res) = self.emit_with_resolution(atom, var.with_level(), span)? {
            let jmp_fallback = self.emit_jump(OpCode::JumpIfFalse, res.flag_reg);
            let del_reg = self.alloc_temp(span)?;
            self.emit(Instruction::abc(OpCode::Move, del_reg, res.obj_reg, 0));
            let c = self.add_const(Constant::Atom(atom), span)?;
            self.emit(Instruction::abx(OpCode::DeleteProp, del_reg, c));
            if dst != del_reg {
                self.emit(Instruction::abc(OpCode::Move, dst, del_reg, 0));
            }
            let jmp_end = self.emit_jump(OpCode::Jump, 0);
            let fallback_pc = self.code.len();
            self.patch_jump(jmp_fallback, fallback_pc, span)?;
            self.emit_static_delete_ident(dst, atom, &var, span)?;
            let end_pc = self.code.len();
            self.patch_jump(jmp_end, end_pc, span)?;
            self.next_reg = res.saved_next_reg;
        } else {
            self.emit_static_delete_ident(dst, atom, &var, span)?;
        }
        Ok(())
    }

    fn emit_dynamic_store_fallback(
        &mut self,
        src: u8,
        atom: AtomId,
        var: &ResolvedVar,
        span: Span,
    ) -> Result<(), CompileError> {
        if var.is_const() {
            self.emit(Instruction::abx(OpCode::ThrowTypeError, 0, 0));
        } else {
            self.emit_assignment_store(src, atom, var, span)?;
        }
        Ok(())
    }

    fn emit_store_ident_from_reg(
        &mut self,
        atom: AtomId,
        src_reg: u8,
        var: &ResolvedVar,
        span: Span,
    ) -> Result<(), CompileError> {
        if let Some(res) = self.emit_with_resolution(atom, var.with_level(), span)? {
            let jmp_fallback = self.emit_jump(OpCode::JumpIfFalse, res.flag_reg);
            self.emit_set_prop_atom(res.obj_reg, src_reg, atom, span)?;
            let jmp_end = self.emit_jump(OpCode::Jump, 0);
            let fallback_pc = self.code.len();
            self.patch_jump(jmp_fallback, fallback_pc, span)?;
            self.emit_dynamic_store_fallback(src_reg, atom, var, span)?;
            let end_pc = self.code.len();
            self.patch_jump(jmp_end, end_pc, span)?;
            self.next_reg = res.saved_next_reg;
        } else {
            if var.is_const() {
                return Err(CompileError {
                    message: "assignment to constant variable".into(),
                    span,
                });
            }
            self.emit_assignment_store(src_reg, atom, var, span)?;
        }
        Ok(())
    }

    fn emit_resolve_ident_callable(
        &mut self,
        atom: AtomId,
        var: &ResolvedVar,
        this_reg: u8,
        callee_reg: u8,
        span: Span,
    ) -> Result<(), CompileError> {
        self.emit(Instruction::abx(OpCode::LoadUndefined, this_reg, 0));
        let total = self.with_scopes.len();
        let binding_with_level = var.with_level();
        if total <= binding_with_level {
            self.emit_load_resolved(callee_reg, atom, var, span)?;
            return Ok(());
        }
        let saved = self.next_reg;
        let obj_reg = self.alloc_temp(span)?;
        let flag_reg = self.alloc_temp(span)?;
        self.emit(Instruction::abx(OpCode::LoadBool, flag_reg, 0));
        let mut found_jumps = Vec::new();
        for idx in (binding_with_level..total).rev() {
            let scope = self.with_scopes[idx];
            match scope.source {
                WithSource::Local(slot) => self.emit_load_local(obj_reg, slot),
                WithSource::Upvalue(index) => {
                    self.emit(Instruction::abx(OpCode::GetUpval, obj_reg, index));
                }
            }
            let c = self.add_const(Constant::Atom(atom), span)?;
            self.emit(Instruction::abc(
                OpCode::WithHasBinding,
                flag_reg,
                obj_reg,
                0,
            ));
            self.emit(Instruction::prop_extra(c, 0));
            if scope.callable {
                self.emit(Instruction::abc(OpCode::Move, this_reg, obj_reg, 0));
            } else {
                self.emit(Instruction::abx(OpCode::LoadUndefined, this_reg, 0));
            }
            found_jumps.push(self.emit_jump(OpCode::JumpIfTrue, flag_reg));
        }
        let resolved_pc = self.code.len();
        for jump in found_jumps {
            self.patch_jump(jump, resolved_pc, span)?;
        }
        let jmp_fallback = self.emit_jump(OpCode::JumpIfFalse, flag_reg);
        self.emit_get_prop_atom(callee_reg, obj_reg, atom, span)?;
        let jmp_resolved = self.emit_jump(OpCode::Jump, 0);
        let fallback_pc = self.code.len();
        self.patch_jump(jmp_fallback, fallback_pc, span)?;
        self.emit(Instruction::abx(OpCode::LoadUndefined, this_reg, 0));
        self.emit_load_resolved(callee_reg, atom, var, span)?;
        let end_pc = self.code.len();
        self.patch_jump(jmp_resolved, end_pc, span)?;
        self.next_reg = saved;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_ident_assign_with(
        &mut self,
        op: AssignOp,
        atom: AtomId,
        value: ExprId,
        dst: u8,
        var: &ResolvedVar,
        span: Span,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let res = self
            .emit_with_resolution(atom, var.with_level(), span)?
            .expect("with resolution must be available");
        let logical_skip = match op {
            AssignOp::AndAssign => Some(OpCode::JumpIfFalse),
            AssignOp::OrAssign => Some(OpCode::JumpIfTrue),
            AssignOp::NullishAssign => Some(OpCode::JumpIfNotNullish),
            _ => None,
        };
        if let Some(skip_op) = logical_skip {
            let jmp_fallback_load = self.emit_jump(OpCode::JumpIfFalse, res.flag_reg);
            self.emit_get_prop_atom(dst, res.obj_reg, atom, span)?;
            let jmp_loaded = self.emit_jump(OpCode::Jump, 0);
            let fallback_load_pc = self.code.len();
            self.patch_jump(jmp_fallback_load, fallback_load_pc, span)?;
            self.emit_load_resolved(dst, atom, var, span)?;
            let loaded_pc = self.code.len();
            self.patch_jump(jmp_loaded, loaded_pc, span)?;
            let skip_jmp = self.emit_jump(skip_op, dst);
            self.compile_expr(value, dst, arena, builder)?;
            if is_anonymous_function_definition(arena, value) {
                self.emit_set_function_name(dst, atom, span)?;
            }
            let jmp_fallback_store = self.emit_jump(OpCode::JumpIfFalse, res.flag_reg);
            self.emit_set_prop_atom(res.obj_reg, dst, atom, span)?;
            let jmp_end_store = self.emit_jump(OpCode::Jump, 0);
            let fallback_store_pc = self.code.len();
            self.patch_jump(jmp_fallback_store, fallback_store_pc, span)?;
            self.emit_dynamic_store_fallback(dst, atom, var, span)?;
            let end_store_pc = self.code.len();
            self.patch_jump(jmp_end_store, end_store_pc, span)?;
            let end_pc = self.code.len();
            self.patch_jump(skip_jmp, end_pc, span)?;
            self.next_reg = res.saved_next_reg;
            return Ok(());
        }
        let compound_op = match op {
            AssignOp::Assign => None,
            AssignOp::AddAssign => Some(OpCode::Add),
            AssignOp::SubAssign => Some(OpCode::Sub),
            AssignOp::MulAssign => Some(OpCode::Mul),
            AssignOp::DivAssign => Some(OpCode::Div),
            AssignOp::ModAssign => Some(OpCode::Mod),
            AssignOp::PowAssign => Some(OpCode::Pow),
            AssignOp::BitAndAssign => Some(OpCode::BitAnd),
            AssignOp::BitOrAssign => Some(OpCode::BitOr),
            AssignOp::BitXorAssign => Some(OpCode::BitXor),
            AssignOp::ShlAssign => Some(OpCode::Shl),
            AssignOp::ShrAssign => Some(OpCode::Shr),
            AssignOp::UShrAssign => Some(OpCode::UShr),
            AssignOp::AndAssign | AssignOp::OrAssign | AssignOp::NullishAssign => unreachable!(),
        };
        if let Some(bin_op) = compound_op {
            let old_reg = self.alloc_temp(span)?;
            let jmp_fallback_load = self.emit_jump(OpCode::JumpIfFalse, res.flag_reg);
            self.emit_get_prop_atom(old_reg, res.obj_reg, atom, span)?;
            let jmp_loaded = self.emit_jump(OpCode::Jump, 0);
            let fallback_load_pc = self.code.len();
            self.patch_jump(jmp_fallback_load, fallback_load_pc, span)?;
            self.emit_load_resolved(old_reg, atom, var, span)?;
            let loaded_pc = self.code.len();
            self.patch_jump(jmp_loaded, loaded_pc, span)?;
            let rhs_reg = self.alloc_temp(span)?;
            self.compile_expr(value, rhs_reg, arena, builder)?;
            self.emit(Instruction::abc(bin_op, dst, old_reg, rhs_reg));
            let jmp_fallback_store = self.emit_jump(OpCode::JumpIfFalse, res.flag_reg);
            self.emit_set_prop_atom(res.obj_reg, dst, atom, span)?;
            let jmp_end_store = self.emit_jump(OpCode::Jump, 0);
            let fallback_store_pc = self.code.len();
            self.patch_jump(jmp_fallback_store, fallback_store_pc, span)?;
            self.emit_dynamic_store_fallback(dst, atom, var, span)?;
            let end_store_pc = self.code.len();
            self.patch_jump(jmp_end_store, end_store_pc, span)?;
            self.next_reg = res.saved_next_reg;
            return Ok(());
        }
        self.compile_expr(value, dst, arena, builder)?;
        if is_anonymous_function_definition(arena, value) {
            self.emit_set_function_name(dst, atom, span)?;
        }
        let jmp_fallback_store = self.emit_jump(OpCode::JumpIfFalse, res.flag_reg);
        self.emit_set_prop_atom(res.obj_reg, dst, atom, span)?;
        let jmp_end_store = self.emit_jump(OpCode::Jump, 0);
        let fallback_store_pc = self.code.len();
        self.patch_jump(jmp_fallback_store, fallback_store_pc, span)?;
        self.emit_dynamic_store_fallback(dst, atom, var, span)?;
        let end_store_pc = self.code.len();
        self.patch_jump(jmp_end_store, end_store_pc, span)?;
        self.next_reg = res.saved_next_reg;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_ident_call_with(
        &mut self,
        atom: AtomId,
        var: &ResolvedVar,
        args: &[CallArg],
        optional: bool,
        dst: u8,
        eval_site: Option<u16>,
        span: Span,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let saved = self.next_reg;
        let has_spread = args.iter().any(|a| matches!(a, CallArg::Spread(_)));
        if has_spread || args.len() > 240 {
            let base = self.alloc_temp_block(2, span)?;
            let args_arr = self.alloc_temp(span)?;
            self.emit_resolve_ident_callable(atom, var, base, base + 1, span)?;
            let call_opt = if optional {
                Some(self.emit_jump(OpCode::JumpIfNullish, base + 1))
            } else {
                None
            };
            self.compile_call_args_array(args, args_arr, span, arena, builder)?;
            self.emit_call_instruction(
                OpCode::CallMethodSpread,
                OpCode::CallEvalMethodSpread,
                dst,
                base + 1,
                args_arr,
                eval_site,
            );
            if let Some(jump) = call_opt {
                let skip_end = self.emit_jump(OpCode::Jump, 0);
                let null_pc = self.code.len();
                self.patch_jump(jump, null_pc, span)?;
                self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
                let end = self.code.len();
                self.patch_jump(skip_end, end, span)?;
            }
        } else {
            let base = self.alloc_temp_block((args.len() as u8) + 2, span)?;
            self.emit_resolve_ident_callable(atom, var, base, base + 1, span)?;
            let call_opt = if optional {
                Some(self.emit_jump(OpCode::JumpIfNullish, base + 1))
            } else {
                None
            };
            for (i, arg) in args.iter().enumerate() {
                if let CallArg::Expr(expr) = arg {
                    self.compile_expr(*expr, base + 2 + i as u8, arena, builder)?;
                }
            }
            self.emit_call_instruction(
                OpCode::CallMethod,
                OpCode::CallEvalMethod,
                dst,
                base + 1,
                args.len() as u8,
                eval_site,
            );
            if let Some(jump) = call_opt {
                let skip_end = self.emit_jump(OpCode::Jump, 0);
                let null_pc = self.code.len();
                self.patch_jump(jump, null_pc, span)?;
                self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
                let end = self.code.len();
                self.patch_jump(skip_end, end, span)?;
            }
        }
        self.next_reg = saved;
        Ok(())
    }

    fn emit_load_tdz(&mut self, slot: u16) {
        if let Ok(r) = u8::try_from(slot) {
            self.emit(Instruction::abx(OpCode::LoadTdz, r, 0));
        } else {
            self.emit(Instruction::abx(OpCode::LoadTdzWide, 0, slot));
        }
    }

    fn emit_check_tdz(&mut self, slot: u16) {
        if let Ok(r) = u8::try_from(slot) {
            self.emit(Instruction::abx(OpCode::CheckTdz, r, 0));
        } else {
            self.emit(Instruction::abx(OpCode::CheckTdzWide, 0, slot));
        }
    }

    fn emit_load_undefined_local(&mut self, slot: u16, span: Span) -> Result<(), CompileError> {
        if let Ok(r) = u8::try_from(slot) {
            self.emit(Instruction::abx(OpCode::LoadUndefined, r, 0));
        } else {
            let saved = self.next_reg;
            let tmp = self.alloc_temp(span)?;
            self.emit(Instruction::abx(OpCode::LoadUndefined, tmp, 0));
            self.emit(Instruction::abx(OpCode::SetLocalWide, tmp, slot));
            self.next_reg = saved;
        }
        Ok(())
    }

    fn push_local(&mut self, local: Local) {
        let idx = self.locals.len();
        debug_assert!(!self.local_slots.contains_key(&local.slot));
        self.local_slots.insert(local.slot, idx);
        self.local_names.entry(local.name).or_default().push(idx);
        self.locals.push(local);
    }

    fn pop_local(&mut self) -> Option<Local> {
        let local = self.locals.pop()?;
        let idx = self.locals.len();
        debug_assert_eq!(self.local_slots.get(&local.slot), Some(&idx));
        self.local_slots.remove(&local.slot);
        if let Some(indices) = self.local_names.get_mut(&local.name) {
            debug_assert_eq!(indices.last(), Some(&idx));
            indices.pop();
            if indices.is_empty() {
                self.local_names.remove(&local.name);
            }
        }
        Some(local)
    }

    fn end_scope(&mut self) {
        let depth = self.scope_depth;
        let mut first_captured: Option<u16> = None;
        let mut pop_count = 0usize;
        for local in self.locals.iter().rev() {
            if local.scope_depth < depth {
                break;
            }
            if local.is_captured {
                first_captured = Some(local.slot);
            }
            pop_count += 1;
        }
        if let Some(first_slot) = first_captured {
            self.emit(Instruction::abx(OpCode::CloseUpvalues, 0, first_slot));
        }
        for _ in 0..pop_count {
            let local = self.pop_local().unwrap();
            if let Ok(r) = u8::try_from(local.slot) {
                if r + 1 == self.next_reg {
                    self.next_reg = r;
                }
            } else if local.slot + 1 == self.next_spill_slot {
                self.next_spill_slot = local.slot;
            }
        }
        self.scope_depth -= 1;
    }

    fn emit_close_to_depth(&mut self, target_depth: u32) {
        let mut first_captured: Option<u16> = None;
        for local in self.locals.iter().rev() {
            if local.scope_depth <= target_depth {
                break;
            }
            if local.is_captured {
                first_captured = Some(local.slot);
            }
        }
        if let Some(slot) = first_captured {
            self.emit(Instruction::abx(OpCode::CloseUpvalues, 0, slot));
        }
    }

    fn declare_local(
        &mut self,
        name: AtomId,
        is_const: bool,
        span: Span,
    ) -> Result<u16, CompileError> {
        let depth = self.scope_depth;
        if let Some(indices) = self.local_names.get(&name) {
            for &idx in indices.iter().rev() {
                let local = &self.locals[idx];
                if local.scope_depth < depth {
                    break;
                }
                if !local.is_function_name {
                    return Ok(local.slot);
                }
            }
        }
        let slot = self.alloc_local_slot(span)?;
        self.push_local(Local {
            name,
            slot,
            scope_depth: depth,
            is_const,
            is_function_name: false,
            is_lexical: false,
            is_param: false,
            with_level: self.with_scopes.len(),
            is_captured: false,
            is_cell: self.binding_is_cell(),
        });
        Ok(slot)
    }

    fn declare_param_tdz_local(&mut self, name: AtomId, span: Span) -> Result<u16, CompileError> {
        let depth = self.scope_depth;
        if let Some(indices) = self.local_names.get(&name) {
            for &idx in indices.iter().rev() {
                let local = &self.locals[idx];
                if local.scope_depth < depth {
                    break;
                }
                if !local.is_function_name {
                    return Ok(local.slot);
                }
            }
        }
        let slot = self.alloc_local_slot(span)?;
        let is_cell = self.binding_is_cell();
        self.push_local(Local {
            name,
            slot,
            scope_depth: depth,
            is_const: false,
            is_function_name: false,
            is_lexical: false,
            is_param: true,
            with_level: self.with_scopes.len(),
            is_captured: false,
            is_cell,
        });
        if is_cell {
            self.emit_new_cell_slot(slot, true, span)?;
        } else {
            self.emit_load_tdz(slot);
        }
        Ok(slot)
    }

    fn emit_init_binding_slot(
        &mut self,
        slot: u16,
        src: u8,
        span: Span,
    ) -> Result<(), CompileError> {
        if self.local_slot_is_cell(slot) {
            self.emit_set_cell_slot(slot, src, false, span)?;
        } else {
            self.emit_store_local(slot, src);
        }
        Ok(())
    }

    fn declare_lexical_in_current_scope(
        &mut self,
        name: AtomId,
        is_const: bool,
        span: Span,
    ) -> Result<u16, CompileError> {
        let depth = self.scope_depth;
        if let Some(indices) = self.local_names.get(&name) {
            for &idx in indices.iter().rev() {
                let local = &self.locals[idx];
                if local.scope_depth < depth {
                    break;
                }
                if !local.is_function_name && self.arguments_slot != Some(local.slot) {
                    return Err(CompileError {
                        message: "duplicate lexical declaration in same scope".into(),
                        span,
                    });
                }
            }
        }
        let slot = self.alloc_local_slot(span)?;
        let is_cell = self.binding_is_cell();
        self.push_local(Local {
            name,
            slot,
            scope_depth: depth,
            is_const,
            is_function_name: false,
            is_lexical: true,
            is_param: false,
            with_level: self.with_scopes.len(),
            is_captured: false,
            is_cell,
        });
        if is_cell {
            self.emit_new_cell_slot(slot, true, span)?;
        } else {
            self.emit_load_tdz(slot);
        }
        Ok(slot)
    }

    fn lookup_local_in_self(&self, name: AtomId) -> Option<(usize, u16, bool, bool)> {
        let &i = self.local_names.get(&name)?.last()?;
        let local = &self.locals[i];
        Some((i, local.slot, local.is_const, local.is_cell))
    }

    fn local_by_slot(&self, slot: u16) -> Option<&Local> {
        let &idx = self.local_slots.get(&slot)?;
        self.locals.get(idx)
    }

    fn add_upvalue(
        &mut self,
        is_local: bool,
        index: u16,
        with_level: usize,
        span: Span,
    ) -> Result<u16, CompileError> {
        for (i, uv) in self.upvalues.iter().enumerate() {
            if uv.is_local == is_local && uv.index == index {
                return Ok(i as u16);
            }
        }
        if self.upvalues.len() >= u16::MAX as usize {
            return Err(CompileError {
                message: "closure exceeded 65535 upvalue limit".into(),
                span,
            });
        }
        let idx = self.upvalues.len() as u16;
        self.upvalues.push(UpvalueDesc { is_local, index });
        self.upvalue_with_levels.push(with_level);
        Ok(idx)
    }

    fn resolve_upvalue(
        &mut self,
        name: AtomId,
        span: Span,
    ) -> Result<Option<UpvalueResolution>, CompileError> {
        let Some(enclosing) = self.enclosing.as_deref_mut() else {
            return Ok(None);
        };
        if let Some((local_idx, slot, is_const, is_cell)) = enclosing.lookup_local_in_self(name) {
            enclosing.locals[local_idx].is_captured = true;
            if name == AtomId::ARGUMENTS && enclosing.arguments_slot == Some(slot) {
                enclosing.arguments_used = true;
            }
            let is_function_name = enclosing.locals[local_idx].is_function_name;
            let with_level = enclosing.locals[local_idx].with_level;
            let uv_idx = self.add_upvalue(true, slot, with_level, span)?;
            return Ok(Some((
                uv_idx,
                is_const,
                is_cell,
                is_function_name,
                with_level,
            )));
        }
        if let Some((parent_uv_idx, is_const, is_cell, is_function_name, with_level)) =
            enclosing.resolve_upvalue(name, span)?
        {
            let uv_idx = self.add_upvalue(false, parent_uv_idx, with_level, span)?;
            return Ok(Some((
                uv_idx,
                is_const,
                is_cell,
                is_function_name,
                with_level,
            )));
        }
        Ok(None)
    }

    fn capture_enclosing_with_scopes(
        &mut self,
        span: Span,
    ) -> Result<Vec<WithScope>, CompileError> {
        let scopes = self
            .enclosing
            .as_ref()
            .map(|enclosing| enclosing.with_scopes.clone())
            .unwrap_or_default();
        let mut captured = Vec::with_capacity(scopes.len());
        for scope in scopes {
            let uv_idx = match scope.source {
                WithSource::Local(slot) => {
                    if let Some(enclosing) = self.enclosing.as_deref_mut() {
                        if let Some(local) =
                            enclosing.locals.iter_mut().rev().find(|l| l.slot == slot)
                        {
                            local.is_captured = true;
                        }
                    }
                    self.add_upvalue(true, slot, 0, span)?
                }
                WithSource::Upvalue(index) => self.add_upvalue(false, index, 0, span)?,
            };
            captured.push(WithScope {
                source: WithSource::Upvalue(uv_idx),
                callable: scope.callable,
            });
        }
        Ok(captured)
    }

    fn resolve_var(&mut self, name: AtomId, span: Span) -> Result<ResolvedVar, CompileError> {
        if let Some((local_idx, slot, is_const, is_cell)) = self.lookup_local_in_self(name) {
            let is_function_name = self.locals[local_idx].is_function_name;
            let with_level = self.locals[local_idx].with_level;
            if name == AtomId::ARGUMENTS && self.arguments_slot == Some(slot) {
                self.arguments_used = true;
            }
            return Ok(ResolvedVar::Local {
                slot,
                is_const,
                is_cell,
                is_function_name,
                with_level,
            });
        }
        if let Some((index, is_const, is_cell, is_function_name, with_level)) =
            self.resolve_upvalue(name, span)?
        {
            return Ok(ResolvedVar::Upvalue {
                index,
                is_const,
                is_cell,
                is_function_name,
                with_level,
            });
        }
        Ok(ResolvedVar::Global)
    }

    fn build_eval_site(&mut self, span: Span) -> Result<u16, CompileError> {
        struct RawBinding {
            name: AtomId,
            slot: u16,
            is_const: bool,
            is_cell: bool,
            is_function_name: bool,
            is_lexical: bool,
            is_param: bool,
            with_level: usize,
            owner_self: bool,
            local_idx: usize,
            is_arguments: bool,
        }

        let mut chain: Vec<&FnCompiler> = Vec::new();
        let mut cur = Some(&*self);
        while let Some(fc) = cur {
            chain.push(fc);
            cur = fc.enclosing.as_deref();
        }
        chain.reverse();
        let self_pos = chain.len() - 1;
        let mut raw = Vec::new();
        for (pos, fc) in chain.iter().enumerate() {
            for (local_idx, local) in fc.locals.iter().enumerate() {
                if local.name == AtomId::EMPTY {
                    continue;
                }
                raw.push(RawBinding {
                    name: local.name,
                    slot: local.slot,
                    is_const: local.is_const,
                    is_cell: local.is_cell,
                    is_function_name: local.is_function_name,
                    is_lexical: local.is_lexical,
                    is_param: local.is_param,
                    with_level: local.with_level,
                    owner_self: pos == self_pos,
                    local_idx,
                    is_arguments: fc.arguments_slot == Some(local.slot),
                });
            }
        }
        drop(chain);

        let with_sources: Vec<EvalWithSource> = self
            .with_scopes
            .iter()
            .map(|scope| EvalWithSource {
                source: match scope.source {
                    WithSource::Local(slot) => EvalSource::Local(slot),
                    WithSource::Upvalue(index) => EvalSource::Upvalue(index),
                },
                callable: scope.callable,
            })
            .collect();

        // Keep only the innermost visible binding for each name while preserving
        // its lexical position relative to `with` environments.
        let mut seen: Vec<AtomId> = Vec::new();
        let mut kept = Vec::new();
        for binding in raw.into_iter().rev() {
            if seen.contains(&binding.name) {
                continue;
            }
            seen.push(binding.name);
            kept.push(binding);
        }
        kept.reverse();

        let mut bindings = Vec::with_capacity(kept.len());
        for binding in kept {
            let (source, is_const, is_cell, is_function_name, with_level) = if binding.owner_self {
                if let Some(local) = self.locals.get_mut(binding.local_idx) {
                    local.is_captured = true;
                }
                if binding.is_arguments && self.arguments_slot == Some(binding.slot) {
                    self.arguments_used = true;
                }
                (
                    EvalSource::Local(binding.slot),
                    binding.is_const,
                    binding.is_cell,
                    binding.is_function_name,
                    binding.with_level,
                )
            } else {
                let (index, is_const, is_cell, is_function_name, with_level) = self
                    .resolve_upvalue(binding.name, span)?
                    .ok_or_else(|| CompileError {
                        message: "direct eval binding is not reachable".into(),
                        span,
                    })?;
                (
                    EvalSource::Upvalue(index),
                    is_const,
                    is_cell,
                    is_function_name,
                    with_level,
                )
            };
            bindings.push(EvalBinding {
                name: binding.name,
                source,
                is_const,
                is_cell,
                is_function_name,
                is_lexical: binding.is_lexical,
                is_param: binding.is_param,
                with_level: u16::try_from(with_level).unwrap_or(u16::MAX),
            });
        }

        let site_idx = u16::try_from(self.eval_sites.len()).map_err(|_| CompileError {
            message: "too many direct eval sites".into(),
            span,
        })?;
        self.eval_sites.push(EvalSite {
            bindings,
            with_sources,
            in_params: self.in_params,
        });
        Ok(site_idx)
    }

    fn alloc_raw_module_cell(&mut self, is_tdz: bool, span: Span) -> Result<u16, CompileError> {
        let slot = self.alloc_local_slot(span)?;
        self.emit_new_cell_slot(slot, is_tdz, span)?;
        Ok(slot)
    }

    fn emit_export_cell(
        &mut self,
        exported: AtomId,
        slot: u16,
        span: Span,
    ) -> Result<(), CompileError> {
        let c = self.add_const(Constant::Atom(exported), span)?;
        if let Ok(reg) = u8::try_from(slot) {
            self.emit(Instruction::abx(OpCode::ExportBinding, reg, c));
        } else {
            let saved = self.next_reg;
            let tmp = self.alloc_temp(span)?;
            self.emit(Instruction::abx(OpCode::GetLocalWide, tmp, slot));
            self.emit(Instruction::abx(OpCode::ExportBinding, tmp, c));
            self.next_reg = saved;
        }
        Ok(())
    }

    fn emit_export_local(
        &mut self,
        exported: AtomId,
        local: AtomId,
        span: Span,
    ) -> Result<(), CompileError> {
        let Some((_, slot, _, _)) = self.lookup_local_in_self(local) else {
            return Err(CompileError {
                message: "Export binding is not defined in module".into(),
                span,
            });
        };
        self.emit_export_cell(exported, slot, span)
    }

    fn emit_register_reexport(
        &mut self,
        exported: AtomId,
        specifier: AtomId,
        imported: AtomId,
        span: Span,
    ) -> Result<(), CompileError> {
        let ec = self.add_const(Constant::Atom(exported), span)?;
        let sc = self.add_const(Constant::Atom(specifier), span)?;
        let ic = self.add_const(Constant::Atom(imported), span)?;
        self.emit(Instruction::abx(OpCode::RegisterReExport, 0, ec));
        self.emit(Instruction::prop_extra(sc, ic));
        Ok(())
    }

    fn emit_register_star(&mut self, specifier: AtomId, span: Span) -> Result<(), CompileError> {
        let sc = self.add_const(Constant::Atom(specifier), span)?;
        self.emit(Instruction::abx(OpCode::RegisterStarExport, 0, sc));
        Ok(())
    }

    fn emit_import_module(
        &mut self,
        specifier: AtomId,
        dst: u8,
        span: Span,
    ) -> Result<(), CompileError> {
        let c = self.add_const(Constant::Atom(specifier), span)?;
        self.emit(Instruction::abx(OpCode::ImportModule, dst, c));
        Ok(())
    }

    fn emit_import_binding(
        &mut self,
        slot: u16,
        ns_reg: u8,
        imported: AtomId,
        span: Span,
    ) -> Result<(), CompileError> {
        let c = self.add_const(Constant::Atom(imported), span)?;
        if let Ok(dst) = u8::try_from(slot) {
            self.emit(Instruction::abc(OpCode::ImportBinding, dst, ns_reg, 0));
            self.emit(Instruction::prop_extra(c, 0));
        } else {
            let saved = self.next_reg;
            let tmp = self.alloc_temp(span)?;
            self.emit(Instruction::abc(OpCode::ImportBinding, tmp, ns_reg, 0));
            self.emit(Instruction::prop_extra(c, 0));
            self.emit(Instruction::abx(OpCode::SetLocalWide, tmp, slot));
            self.next_reg = saved;
        }
        Ok(())
    }

    fn hoist_module_body(
        &mut self,
        stmts: &[StmtId],
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let mut var_names: Vec<(AtomId, Span)> = Vec::new();
        for &stmt_id in stmts {
            collect_hoisted_var_names(stmt_id, arena, &mut var_names);
        }

        let mut lexicals: Vec<(AtomId, bool, Span)> = Vec::new();
        let mut lexical_names: Vec<AtomId> = Vec::new();
        let mut imported_bindings: HashMap<AtomId, (AtomId, AtomId)> = HashMap::new();
        for &stmt_id in stmts {
            let stmt = arena.stmt(stmt_id);
            match &stmt.kind {
                StmtKind::VarDecl {
                    kind: VarKind::Let | VarKind::Const,
                    decls,
                } => {
                    let is_const = matches!(
                        &stmt.kind,
                        StmtKind::VarDecl {
                            kind: VarKind::Const,
                            ..
                        }
                    );
                    let mut names = Vec::new();
                    for d in decls {
                        names.clear();
                        collect_pattern_idents(&d.pattern, &mut names);
                        for &name in &names {
                            add_module_lexical(
                                &mut lexicals,
                                &mut lexical_names,
                                name,
                                is_const,
                                d.span,
                            )?;
                        }
                    }
                }
                StmtKind::ClassDecl(data) => {
                    if let Some(name) = data.name {
                        add_module_lexical(
                            &mut lexicals,
                            &mut lexical_names,
                            name,
                            false,
                            data.span,
                        )?;
                    }
                }
                StmtKind::ExportNamed {
                    decl: Some(d_id), ..
                } => {
                    let inner = arena.stmt(*d_id);
                    match &inner.kind {
                        StmtKind::VarDecl {
                            kind: VarKind::Let | VarKind::Const,
                            decls,
                        } => {
                            let is_const = matches!(
                                &inner.kind,
                                StmtKind::VarDecl {
                                    kind: VarKind::Const,
                                    ..
                                }
                            );
                            let mut names = Vec::new();
                            for d in decls {
                                names.clear();
                                collect_pattern_idents(&d.pattern, &mut names);
                                for &name in &names {
                                    add_module_lexical(
                                        &mut lexicals,
                                        &mut lexical_names,
                                        name,
                                        is_const,
                                        d.span,
                                    )?;
                                }
                            }
                        }
                        StmtKind::ClassDecl(data) => {
                            if let Some(name) = data.name {
                                add_module_lexical(
                                    &mut lexicals,
                                    &mut lexical_names,
                                    name,
                                    false,
                                    data.span,
                                )?;
                            }
                        }
                        _ => {}
                    }
                }
                StmtKind::ExportDefaultDecl(inner) => {
                    if let StmtKind::ClassDecl(data) = &arena.stmt(*inner).kind {
                        if let Some(name) = data.name {
                            add_module_lexical(
                                &mut lexicals,
                                &mut lexical_names,
                                name,
                                false,
                                data.span,
                            )?;
                        }
                    }
                }
                StmtKind::Import { specifiers, source } => {
                    for spec in specifiers {
                        match spec {
                            ImportSpecifier::Namespace(local) => {
                                add_module_lexical(
                                    &mut lexicals,
                                    &mut lexical_names,
                                    *local,
                                    true,
                                    stmt.span,
                                )?;
                            }
                            ImportSpecifier::Default(local) => {
                                add_module_lexical(
                                    &mut lexicals,
                                    &mut lexical_names,
                                    *local,
                                    true,
                                    stmt.span,
                                )?;
                                imported_bindings.insert(*local, (*source, AtomId::DEFAULT));
                            }
                            ImportSpecifier::Named { imported, local } => {
                                add_module_lexical(
                                    &mut lexicals,
                                    &mut lexical_names,
                                    *local,
                                    true,
                                    stmt.span,
                                )?;
                                imported_bindings.insert(*local, (*source, *imported));
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        let mut function_items: Vec<(Option<AtomId>, StmtId, Span)> = Vec::new();
        for &stmt_id in stmts {
            let stmt = arena.stmt(stmt_id);
            match &stmt.kind {
                StmtKind::FunctionDecl(data) => {
                    if data.name.is_some() {
                        function_items.push((data.name, stmt_id, stmt.span));
                    }
                }
                StmtKind::ExportNamed {
                    decl: Some(d_id), ..
                } => {
                    if let StmtKind::FunctionDecl(data) = &arena.stmt(*d_id).kind {
                        if data.name.is_some() {
                            function_items.push((data.name, *d_id, arena.stmt(*d_id).span));
                        }
                    }
                }
                StmtKind::ExportDefaultDecl(inner) => {
                    if let StmtKind::FunctionDecl(data) = &arena.stmt(*inner).kind {
                        function_items.push((data.name, *inner, arena.stmt(*inner).span));
                    }
                }
                _ => {}
            }
        }

        for &(name, span) in &var_names {
            if lexical_names.contains(&name) {
                return Err(CompileError {
                    message: "Identifier has already been declared".into(),
                    span,
                });
            }
        }
        for &(name_opt, _, span) in &function_items {
            if let Some(name) = name_opt {
                if lexical_names.contains(&name) {
                    return Err(CompileError {
                        message: "Identifier has already been declared".into(),
                        span,
                    });
                }
            }
        }

        let mut declared_vars: Vec<AtomId> = Vec::new();
        for &(name, span) in &var_names {
            if declared_vars.contains(&name) {
                continue;
            }
            declared_vars.push(name);
            let slot = self.declare_local(name, false, span)?;
            self.emit_new_cell_slot(slot, false, span)?;
        }
        for &(name, is_const, span) in &lexicals {
            self.declare_lexical_in_current_scope(name, is_const, span)?;
        }
        for &(name_opt, _, span) in &function_items {
            if let Some(name) = name_opt {
                if self.lookup_local_in_self(name).is_none() {
                    let slot = self.declare_local(name, false, span)?;
                    self.emit_new_cell_slot(slot, false, span)?;
                }
            }
        }

        self.default_export_slot = None;
        for &stmt_id in stmts {
            let stmt = arena.stmt(stmt_id);
            match &stmt.kind {
                StmtKind::ExportDefault(_) => {
                    let slot = self.alloc_raw_module_cell(true, stmt.span)?;
                    self.default_export_slot = Some(slot);
                }
                StmtKind::ExportDefaultDecl(inner) => match &arena.stmt(*inner).kind {
                    StmtKind::FunctionDecl(data) => {
                        if let Some(name) = data.name {
                            let slot = self
                                .lookup_local_in_self(name)
                                .expect("default function binding must be hoisted")
                                .1;
                            self.default_export_slot = Some(slot);
                        } else {
                            let slot = self.alloc_raw_module_cell(true, stmt.span)?;
                            self.default_export_slot = Some(slot);
                        }
                    }
                    StmtKind::ClassDecl(data) => {
                        if let Some(name) = data.name {
                            let slot = self
                                .lookup_local_in_self(name)
                                .expect("default class binding must be hoisted")
                                .1;
                            self.default_export_slot = Some(slot);
                        } else {
                            let slot = self.alloc_raw_module_cell(true, stmt.span)?;
                            self.default_export_slot = Some(slot);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }

        let mut namespace_exports: HashMap<StmtId, u16> = HashMap::new();
        for &stmt_id in stmts {
            let stmt = arena.stmt(stmt_id);
            match &stmt.kind {
                StmtKind::ExportNamed {
                    decl,
                    specifiers,
                    source,
                } => {
                    if let Some(decl_id) = decl {
                        let decl_stmt = arena.stmt(*decl_id);
                        match &decl_stmt.kind {
                            StmtKind::FunctionDecl(data) => {
                                if let Some(name) = data.name {
                                    self.emit_export_local(name, name, stmt.span)?;
                                }
                            }
                            StmtKind::ClassDecl(data) => {
                                if let Some(name) = data.name {
                                    self.emit_export_local(name, name, stmt.span)?;
                                }
                            }
                            StmtKind::VarDecl { decls, .. } => {
                                let mut names = Vec::new();
                                for d in decls {
                                    names.clear();
                                    collect_pattern_idents(&d.pattern, &mut names);
                                    for &name in &names {
                                        self.emit_export_local(name, name, stmt.span)?;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    if let Some(src) = source {
                        for spec in specifiers {
                            self.emit_register_reexport(
                                spec.exported,
                                *src,
                                spec.local,
                                stmt.span,
                            )?;
                        }
                    } else {
                        for spec in specifiers {
                            if let Some(&(spec_atom, imported_atom)) =
                                imported_bindings.get(&spec.local)
                            {
                                self.emit_register_reexport(
                                    spec.exported,
                                    spec_atom,
                                    imported_atom,
                                    stmt.span,
                                )?;
                            } else {
                                self.emit_export_local(spec.exported, spec.local, stmt.span)?;
                            }
                        }
                    }
                }
                StmtKind::ExportAll { exported, source } => {
                    if let Some(name) = exported {
                        let slot = self.alloc_raw_module_cell(true, stmt.span)?;
                        self.emit_export_cell(*name, slot, stmt.span)?;
                        namespace_exports.insert(stmt_id, slot);
                    } else {
                        self.emit_register_star(*source, stmt.span)?;
                    }
                }
                StmtKind::ExportDefault(_) => {
                    let slot = self.default_export_slot.expect("default cell missing");
                    self.emit_export_cell(AtomId::DEFAULT, slot, stmt.span)?;
                }
                StmtKind::ExportDefaultDecl(inner) => match &arena.stmt(*inner).kind {
                    StmtKind::FunctionDecl(data) => {
                        if let Some(name) = data.name {
                            self.emit_export_local(AtomId::DEFAULT, name, stmt.span)?;
                        } else {
                            let slot = self.default_export_slot.expect("default cell missing");
                            self.emit_export_cell(AtomId::DEFAULT, slot, stmt.span)?;
                        }
                    }
                    StmtKind::ClassDecl(data) => {
                        if let Some(name) = data.name {
                            self.emit_export_local(AtomId::DEFAULT, name, stmt.span)?;
                        } else {
                            let slot = self.default_export_slot.expect("default cell missing");
                            self.emit_export_cell(AtomId::DEFAULT, slot, stmt.span)?;
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }

        for &(name_opt, inner_id, span) in &function_items {
            let StmtKind::FunctionDecl(data) = &arena.stmt(inner_id).kind else {
                unreachable!("function item must be a function declaration");
            };
            let slot = if let Some(name) = name_opt {
                self.lookup_local_in_self(name)
                    .expect("function binding must be hoisted")
                    .1
            } else {
                self.default_export_slot
                    .expect("default function cell missing")
            };
            let proto_id = self.compile_function_proto(data, arena, builder)?;
            let nested_idx = self.add_nested_proto(proto_id, span)?;
            let saved = self.next_reg;
            let tmp = self.alloc_temp(span)?;
            self.emit(Instruction::abx(OpCode::Closure, tmp, nested_idx));
            self.emit_set_cell_slot(slot, tmp, false, span)?;
            self.next_reg = saved;
        }

        // Define namespace properties for direct local exports before evaluating
        // dependencies so TDZ reads during cycles/TLA report ReferenceError
        // instead of seeing a missing property.
        self.emit(Instruction::abx(OpCode::FinalizeModule, 0, 1));
        for &stmt_id in stmts {
            let stmt = arena.stmt(stmt_id);
            match &stmt.kind {
                StmtKind::Import { specifiers, source } => {
                    let saved = self.next_reg;
                    let ns_reg = self.alloc_temp(stmt.span)?;
                    self.emit_import_module(*source, ns_reg, stmt.span)?;
                    for spec in specifiers {
                        match spec {
                            ImportSpecifier::Namespace(local) => {
                                let slot = self
                                    .lookup_local_in_self(*local)
                                    .expect("namespace import must be hoisted")
                                    .1;
                                self.emit_set_cell_slot(slot, ns_reg, false, stmt.span)?;
                            }
                            ImportSpecifier::Default(local) => {
                                let slot = self
                                    .lookup_local_in_self(*local)
                                    .expect("default import must be hoisted")
                                    .1;
                                self.emit_import_binding(slot, ns_reg, AtomId::DEFAULT, stmt.span)?;
                            }
                            ImportSpecifier::Named { imported, local } => {
                                let slot = self
                                    .lookup_local_in_self(*local)
                                    .expect("named import must be hoisted")
                                    .1;
                                self.emit_import_binding(slot, ns_reg, *imported, stmt.span)?;
                            }
                        }
                    }
                    self.next_reg = saved;
                }
                StmtKind::ExportNamed {
                    source: Some(source),
                    ..
                } => {
                    let saved = self.next_reg;
                    let ns_reg = self.alloc_temp(stmt.span)?;
                    self.emit_import_module(*source, ns_reg, stmt.span)?;
                    self.next_reg = saved;
                }
                StmtKind::ExportAll { exported, source } => {
                    let saved = self.next_reg;
                    let ns_reg = self.alloc_temp(stmt.span)?;
                    self.emit_import_module(*source, ns_reg, stmt.span)?;
                    if exported.is_some() {
                        let slot = namespace_exports
                            .get(&stmt_id)
                            .copied()
                            .expect("namespace export cell missing");
                        self.emit_set_cell_slot(slot, ns_reg, false, stmt.span)?;
                    }
                    self.next_reg = saved;
                }
                _ => {}
            }
        }

        self.emit(Instruction::abx(OpCode::FinalizeModule, 0, 0));
        Ok(())
    }

    fn compile_module_stmt(
        &mut self,
        stmt_id: StmtId,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let stmt = arena.stmt(stmt_id);
        match &stmt.kind {
            StmtKind::Import { .. } | StmtKind::ExportAll { .. } => Ok(()),
            StmtKind::ExportNamed { decl, source, .. } => {
                if source.is_some() {
                    return Ok(());
                }
                let Some(decl_id) = decl else {
                    return Ok(());
                };
                if matches!(&arena.stmt(*decl_id).kind, StmtKind::FunctionDecl(_)) {
                    return Ok(());
                }
                self.compile_stmt(*decl_id, arena, builder, false)
            }
            StmtKind::ExportDefault(expr_id) => {
                let Some(slot) = self.default_export_slot else {
                    return Err(CompileError {
                        message: "default export cell missing".into(),
                        span: stmt.span,
                    });
                };
                let saved = self.next_reg;
                let val_reg = self.alloc_temp(stmt.span)?;
                self.compile_expr(*expr_id, val_reg, arena, builder)?;
                self.emit_set_cell_slot(slot, val_reg, false, stmt.span)?;
                self.next_reg = saved;
                Ok(())
            }
            StmtKind::ExportDefaultDecl(inner) => {
                let inner_stmt = arena.stmt(*inner);
                match &inner_stmt.kind {
                    StmtKind::FunctionDecl(_) => Ok(()),
                    StmtKind::ClassDecl(data) => {
                        let slot = if let Some(name) = data.name {
                            self.lookup_local_in_self(name)
                                .expect("default class binding must be hoisted")
                                .1
                        } else {
                            self.default_export_slot.ok_or_else(|| CompileError {
                                message: "default class cell missing".into(),
                                span: stmt.span,
                            })?
                        };
                        let saved = self.next_reg;
                        let tmp = self.alloc_temp(stmt.span)?;
                        self.compile_class(data, tmp, arena, builder)?;
                        self.emit_set_cell_slot(slot, tmp, false, stmt.span)?;
                        self.next_reg = saved;
                        Ok(())
                    }
                    _ => Ok(()),
                }
            }
            _ => self.compile_stmt(stmt_id, arena, builder, false),
        }
    }

    fn hoist_statements(
        &mut self,
        stmts: &[StmtId],
        arena: &AstArena,
        builder: &mut ChunkBuilder,
        is_script: bool,
    ) -> Result<(), CompileError> {
        if is_script {
            // Script declarations are global. `let`/`const`/`class` bindings live
            // in the global lexical environment and are instantiated uninitialized
            // (TDZ) before any script statement runs; `var`/function declarations
            // become properties of the global object.
            let mut lexicals: Vec<(AtomId, bool, Span)> = Vec::new();
            for &stmt_id in stmts {
                let stmt = arena.stmt(stmt_id);
                match &stmt.kind {
                    StmtKind::VarDecl { kind, decls }
                        if matches!(kind, VarKind::Let | VarKind::Const) =>
                    {
                        let is_const = *kind == VarKind::Const;
                        let mut names = Vec::new();
                        for d in decls {
                            names.clear();
                            collect_pattern_idents(&d.pattern, &mut names);
                            for &name in &names {
                                push_script_lexical(&mut lexicals, name, is_const, d.span)?;
                            }
                        }
                    }
                    StmtKind::ClassDecl(data) => {
                        if let Some(name) = data.name {
                            push_script_lexical(&mut lexicals, name, false, data.span)?;
                        }
                    }
                    _ => {}
                }
            }

            let mut var_decls: Vec<(AtomId, Span)> = Vec::new();
            for &stmt_id in stmts {
                let stmt = arena.stmt(stmt_id);
                match &stmt.kind {
                    StmtKind::FunctionDecl(data) => {
                        var_decls
                            .push((data.name.expect("function decl must have name"), data.span));
                    }
                    _ => collect_hoisted_var_names(stmt_id, arena, &mut var_decls),
                }
            }
            for &(name, span) in &var_decls {
                if lexicals.iter().any(|&(lex, _, _)| lex == name) {
                    return Err(CompileError {
                        message: "Identifier has already been declared".into(),
                        span,
                    });
                }
            }

            for &(name, is_const, span) in &lexicals {
                let atom_idx = self.add_const(Constant::Atom(name), span)?;
                let flags = if is_const { 1u8 } else { 0u8 };
                self.emit(Instruction::abx(
                    OpCode::DeclareGlobalLexical,
                    flags,
                    atom_idx,
                ));
            }

            let mut seen_vars: Vec<AtomId> = Vec::new();
            for &(name, span) in &var_decls {
                if seen_vars.contains(&name) {
                    continue;
                }
                seen_vars.push(name);
                let atom_idx = self.add_const(Constant::Atom(name), span)?;
                self.emit(Instruction::abx(OpCode::DeclareGlobalVar, 0, atom_idx));
            }

            for &stmt_id in stmts {
                let stmt = arena.stmt(stmt_id);
                if let StmtKind::FunctionDecl(data) = &stmt.kind {
                    let name = data.name.expect("function decl must have name");
                    let proto_id = self.compile_function_proto(data, arena, builder)?;
                    let nested_idx = self.add_nested_proto(proto_id, data.span)?;
                    let tmp = self.alloc_temp(data.span)?;
                    self.emit(Instruction::abx(OpCode::Closure, tmp, nested_idx));
                    let atom_idx = self.add_const(Constant::Atom(name), data.span)?;
                    self.emit(Instruction::abx(OpCode::SetGlobal, tmp, atom_idx));
                    self.next_reg = tmp;
                }
            }
            return Ok(());
        }

        for &stmt_id in stmts {
            self.hoist_vars_in_stmt(stmt_id, arena)?;
        }
        for &stmt_id in stmts {
            let stmt = arena.stmt(stmt_id);
            match &stmt.kind {
                StmtKind::Import { specifiers, .. } => {
                    for spec in specifiers {
                        let local = match spec {
                            ImportSpecifier::Namespace(l)
                            | ImportSpecifier::Default(l)
                            | ImportSpecifier::Named { local: l, .. } => *l,
                        };
                        self.declare_local(local, true, stmt.span)?;
                    }
                }
                StmtKind::ExportNamed {
                    decl: Some(d_id), ..
                } => {
                    let inner = arena.stmt(*d_id);
                    match &inner.kind {
                        StmtKind::VarDecl { kind, decls }
                            if matches!(kind, VarKind::Let | VarKind::Const) =>
                        {
                            let mut names = Vec::new();
                            for d in decls {
                                collect_pattern_idents(&d.pattern, &mut names);
                                for name in names.drain(..) {
                                    self.declare_lexical_in_current_scope(
                                        name,
                                        *kind == VarKind::Const,
                                        d.span,
                                    )?;
                                }
                            }
                        }
                        StmtKind::ClassDecl(data) => {
                            if let Some(name) = data.name {
                                self.declare_lexical_in_current_scope(name, false, data.span)?;
                            }
                        }
                        _ => {}
                    }
                }
                StmtKind::VarDecl { kind, decls }
                    if matches!(kind, VarKind::Let | VarKind::Const) =>
                {
                    let mut names = Vec::new();
                    for d in decls {
                        collect_pattern_idents(&d.pattern, &mut names);
                        for name in names.drain(..) {
                            self.declare_lexical_in_current_scope(
                                name,
                                *kind == VarKind::Const,
                                d.span,
                            )?;
                        }
                    }
                }
                StmtKind::ClassDecl(data) => {
                    if let Some(name) = data.name {
                        self.declare_lexical_in_current_scope(name, false, data.span)?;
                    }
                }
                _ => {}
            }
        }
        for &stmt_id in stmts {
            let stmt = arena.stmt(stmt_id);
            match &stmt.kind {
                StmtKind::FunctionDecl(data) => {
                    let name = data.name.expect("function decl must have name");
                    self.declare_local(name, false, data.span)?;
                }
                StmtKind::ExportNamed {
                    decl: Some(d_id), ..
                } => {
                    if let StmtKind::FunctionDecl(data) = &arena.stmt(*d_id).kind {
                        let name = data.name.expect("function decl must have name");
                        self.declare_local(name, false, data.span)?;
                    }
                }
                _ => {}
            }
        }
        for &stmt_id in stmts {
            let stmt = arena.stmt(stmt_id);
            match &stmt.kind {
                StmtKind::FunctionDecl(data) => {
                    let name = data.name.expect("function decl must have name");
                    let (_, slot, _, _) =
                        self.lookup_local_in_self(name)
                            .ok_or_else(|| CompileError {
                                message: "function binding is not hoisted in this scope".into(),
                                span: data.span,
                            })?;
                    let proto_id = self.compile_function_proto(data, arena, builder)?;
                    let nested_idx = self.add_nested_proto(proto_id, data.span)?;
                    if let Ok(reg) = u8::try_from(slot) {
                        self.emit(Instruction::abx(OpCode::Closure, reg, nested_idx));
                    } else {
                        let saved = self.next_reg;
                        let tmp = self.alloc_temp(data.span)?;
                        self.emit(Instruction::abx(OpCode::Closure, tmp, nested_idx));
                        self.emit_store_local(slot, tmp);
                        self.next_reg = saved;
                    }
                }
                StmtKind::ExportNamed {
                    decl: Some(d_id), ..
                } => {
                    if let StmtKind::FunctionDecl(data) = &arena.stmt(*d_id).kind {
                        let name = data.name.expect("function decl must have name");
                        let (_, slot, _, _) = self.lookup_local_in_self(name).unwrap();
                        let proto_id = self.compile_function_proto(data, arena, builder)?;
                        let nested_idx = self.add_nested_proto(proto_id, data.span)?;
                        let atom_idx = self.add_const(Constant::Atom(name), data.span)?;
                        if let Ok(reg) = u8::try_from(slot) {
                            self.emit(Instruction::abx(OpCode::Closure, reg, nested_idx));
                            self.emit(Instruction::abx(OpCode::ExportBinding, reg, atom_idx));
                        } else {
                            let saved = self.next_reg;
                            let tmp = self.alloc_temp(data.span)?;
                            self.emit(Instruction::abx(OpCode::Closure, tmp, nested_idx));
                            self.emit_store_local(slot, tmp);
                            self.emit(Instruction::abx(OpCode::ExportBinding, tmp, atom_idx));
                            self.next_reg = saved;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn hoist_vars_in_stmt(
        &mut self,
        stmt_id: StmtId,
        arena: &AstArena,
    ) -> Result<(), CompileError> {
        let stmt = arena.stmt(stmt_id);
        match &stmt.kind {
            StmtKind::VarDecl {
                kind: VarKind::Var,
                decls,
            } => {
                let mut names = Vec::new();
                for d in decls {
                    names.clear();
                    collect_pattern_idents(&d.pattern, &mut names);
                    for name in names.drain(..) {
                        let slot = self.declare_local(name, false, d.span)?;
                        self.emit_load_undefined_local(slot, d.span)?;
                    }
                }
            }
            StmtKind::Block(list) => {
                for &s in list {
                    self.hoist_vars_in_stmt(s, arena)?;
                }
            }
            StmtKind::If {
                consequent,
                alternate,
                ..
            } => {
                self.hoist_vars_in_stmt(*consequent, arena)?;
                if let Some(alt) = alternate {
                    self.hoist_vars_in_stmt(*alt, arena)?;
                }
            }
            StmtKind::While { body, .. } | StmtKind::DoWhile { body, .. } => {
                self.hoist_vars_in_stmt(*body, arena)?;
            }
            StmtKind::With { body, .. } => {
                self.hoist_vars_in_stmt(*body, arena)?;
            }
            StmtKind::For { init, body, .. } => {
                if let Some(init_stmt) = init {
                    self.hoist_vars_in_stmt(*init_stmt, arena)?;
                }
                self.hoist_vars_in_stmt(*body, arena)?;
            }
            StmtKind::ForIn {
                var_kind: Some(VarKind::Var),
                target,
                body,
                ..
            } => {
                let mut names = Vec::new();
                collect_pattern_idents(target, &mut names);
                for name in names {
                    let slot = self.declare_local(name, false, stmt.span)?;
                    self.emit_load_undefined_local(slot, stmt.span)?;
                }
                self.hoist_vars_in_stmt(*body, arena)?;
            }
            StmtKind::ForOf {
                var_kind: Some(VarKind::Var),
                target,
                body,
                ..
            } => {
                let mut names = Vec::new();
                collect_pattern_idents(target, &mut names);
                for name in names {
                    let slot = self.declare_local(name, false, stmt.span)?;
                    self.emit_load_undefined_local(slot, stmt.span)?;
                }
                self.hoist_vars_in_stmt(*body, arena)?;
            }
            StmtKind::Switch { cases, .. } => {
                for c in cases {
                    for &s in &c.body {
                        self.hoist_vars_in_stmt(s, arena)?;
                    }
                }
            }
            StmtKind::Try {
                block,
                catch_body,
                finally_body,
                ..
            } => {
                self.hoist_vars_in_stmt(*block, arena)?;
                if let Some(cb) = catch_body {
                    self.hoist_vars_in_stmt(*cb, arena)?;
                }
                if let Some(fb) = finally_body {
                    self.hoist_vars_in_stmt(*fb, arena)?;
                }
            }
            StmtKind::Labeled { body, .. } => {
                self.hoist_vars_in_stmt(*body, arena)?;
            }
            StmtKind::ExportNamed {
                decl: Some(inner), ..
            } => {
                self.hoist_vars_in_stmt(*inner, arena)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn hoist_lexical_only(
        &mut self,
        stmts: &[StmtId],
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        for &stmt_id in stmts {
            let stmt = arena.stmt(stmt_id);
            match &stmt.kind {
                StmtKind::VarDecl { kind, decls }
                    if matches!(kind, VarKind::Let | VarKind::Const) =>
                {
                    let mut names = Vec::new();
                    for d in decls {
                        collect_pattern_idents(&d.pattern, &mut names);
                        for name in names.drain(..) {
                            self.declare_lexical_in_current_scope(
                                name,
                                *kind == VarKind::Const,
                                d.span,
                            )?;
                        }
                    }
                }
                StmtKind::ClassDecl(data) => {
                    if let Some(name) = data.name {
                        self.declare_lexical_in_current_scope(name, false, data.span)?;
                    }
                }
                _ => {}
            }
        }
        for &stmt_id in stmts {
            let stmt = arena.stmt(stmt_id);
            if let StmtKind::FunctionDecl(data) = &stmt.kind {
                let name = data.name.expect("function decl must have name");
                self.declare_local(name, false, data.span)?;
            }
        }
        for &stmt_id in stmts {
            let stmt = arena.stmt(stmt_id);
            if let StmtKind::FunctionDecl(data) = &stmt.kind {
                let name = data.name.expect("function decl must have name");
                let (_, slot, _, _) = self.lookup_local_in_self(name).unwrap();
                let proto_id = self.compile_function_proto(data, arena, builder)?;
                let nested_idx = self.add_nested_proto(proto_id, data.span)?;
                if let Ok(reg) = u8::try_from(slot) {
                    self.emit(Instruction::abx(OpCode::Closure, reg, nested_idx));
                } else {
                    let saved = self.next_reg;
                    let tmp = self.alloc_temp(data.span)?;
                    self.emit(Instruction::abx(OpCode::Closure, tmp, nested_idx));
                    self.emit_store_local(slot, tmp);
                    self.next_reg = saved;
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn bind_pattern(
        &mut self,
        pattern: &BindingPattern,
        src_reg: u8,
        var_kind: Option<VarKind>,
        is_script_top: bool,
        span: Span,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        match pattern {
            BindingPattern::Expr(expr) => {
                if var_kind.is_some() {
                    return Err(CompileError {
                        message: "invalid binding pattern".into(),
                        span,
                    });
                }
                self.compile_destructure_assign_target(*expr, src_reg, arena, builder)?;
            }
            BindingPattern::Ident(name) => {
                if var_kind == Some(VarKind::Var) {
                    if self.lookup_local_in_self(*name).is_none()
                        && (!self.is_script || self.is_eval)
                    {
                        self.declare_local(*name, false, span)?;
                    }
                    let var = self.resolve_var(*name, span)?;
                    self.emit_store_ident_from_reg(*name, src_reg, &var, span)?;
                } else if is_script_top && self.scope_depth == 0 {
                    let atom_idx = self.add_const(Constant::Atom(*name), span)?;
                    if matches!(var_kind, Some(VarKind::Let | VarKind::Const)) {
                        self.emit(Instruction::abx(
                            OpCode::InitGlobalLexical,
                            src_reg,
                            atom_idx,
                        ));
                    } else {
                        self.emit(Instruction::abx(OpCode::SetGlobal, src_reg, atom_idx));
                    }
                } else if var_kind.is_some() {
                    let slot = match self.lookup_local_in_self(*name) {
                        Some((_, slot, _, _)) => slot,
                        None => {
                            return Err(CompileError {
                                message: "lexical binding is not initialized in this scope".into(),
                                span,
                            });
                        }
                    };
                    if self.local_slot_is_cell(slot) {
                        self.emit_set_cell_slot(slot, src_reg, false, span)?;
                    } else {
                        self.emit_store_local(slot, src_reg);
                    }
                } else {
                    let var = self.resolve_var(*name, span)?;
                    self.emit_store_ident_from_reg(*name, src_reg, &var, span)?;
                }
            }
            BindingPattern::Array { elems, rest } => {
                let scope_close_reg = if self.next_spill_slot > 256 {
                    self.next_spill_slot
                } else {
                    u16::from(self.next_reg)
                };
                let saved = self.next_reg;
                let iter_reg = self.alloc_temp(span)?;
                let val_reg = self.alloc_temp(span)?;
                let done_reg = self.alloc_temp(span)?;
                let exc_reg = self.alloc_temp(span)?;
                self.emit(Instruction::abc(OpCode::GetIterator, iter_reg, src_reg, 0));
                self.emit(Instruction::abx(OpCode::LoadBool, done_reg, 0));
                let try_start = self.code.len() as u32;
                let handler_index = self.exception_handlers.len();
                self.exception_handlers.push(ExceptionHandler {
                    try_start,
                    try_end: try_start,
                    handler_pc: 0,
                    exception_reg: exc_reg,
                    scope_close_reg,
                    is_finally: false,
                    runs_on_return: true,
                });
                for elem_opt in elems {
                    if let Some(elem) = elem_opt {
                        self.emit(Instruction::abx(OpCode::LoadUndefined, val_reg, 0));
                        let skip_next = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                        self.emit(Instruction::abc(
                            OpCode::IteratorNext,
                            val_reg,
                            done_reg,
                            iter_reg,
                        ));
                        let after_next = self.code.len();
                        self.patch_jump(skip_next, after_next, span)?;
                        if let Some(def_expr) = elem.default {
                            let skip = self.emit_jump(OpCode::JumpIfNotUndef, val_reg);
                            self.compile_expr(def_expr, val_reg, arena, builder)?;
                            if let BindingPattern::Ident(name) = &elem.target {
                                if is_anonymous_function_definition(arena, def_expr) {
                                    self.emit_set_function_name(val_reg, *name, span)?;
                                }
                            }
                            let end = self.code.len();
                            self.patch_jump(skip, end, span)?;
                        }
                        self.bind_pattern(
                            &elem.target,
                            val_reg,
                            var_kind,
                            is_script_top,
                            span,
                            arena,
                            builder,
                        )?;
                    } else {
                        let skip_next = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                        self.emit(Instruction::abc(
                            OpCode::IteratorNext,
                            val_reg,
                            done_reg,
                            iter_reg,
                        ));
                        let after_next = self.code.len();
                        self.patch_jump(skip_next, after_next, span)?;
                    }
                }
                if let Some(rest_pat) = rest {
                    let rest_arr = self.alloc_temp(span)?;
                    self.emit(Instruction::abc(OpCode::NewArray, rest_arr, 0, 0));
                    let loop_start = self.code.len();
                    let exit = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                    self.emit(Instruction::abc(
                        OpCode::IteratorNext,
                        val_reg,
                        done_reg,
                        iter_reg,
                    ));
                    let exit_done = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                    self.emit(Instruction::abc(OpCode::SpreadPush, rest_arr, val_reg, 1));
                    let back = self.emit_jump(OpCode::Jump, 0);
                    self.patch_jump(back, loop_start, span)?;
                    let loop_end = self.code.len();
                    self.patch_jump(exit, loop_end, span)?;
                    self.patch_jump(exit_done, loop_end, span)?;
                    self.bind_pattern(
                        rest_pat,
                        rest_arr,
                        var_kind,
                        is_script_top,
                        span,
                        arena,
                        builder,
                    )?;
                }
                let try_end = self.code.len() as u32;
                let skip_close = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                self.emit(Instruction::abc(OpCode::IteratorClose, 0, iter_reg, 0));
                let after_close = self.code.len();
                self.patch_jump(skip_close, after_close, span)?;
                let jmp_over_handler = self.emit_jump(OpCode::Jump, 0);
                let handler_pc = self.code.len() as u32;
                let skip_handler_close = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                self.emit(Instruction::abc(
                    OpCode::IteratorClose,
                    exc_reg,
                    iter_reg,
                    2,
                ));
                let after_handler_close = self.code.len();
                self.patch_jump(skip_handler_close, after_handler_close, span)?;
                self.emit(Instruction::abx(OpCode::Throw, exc_reg, 0));
                let after_handler = self.code.len();
                self.patch_jump(jmp_over_handler, after_handler, span)?;
                self.exception_handlers[handler_index].try_end = try_end;
                self.exception_handlers[handler_index].handler_pc = handler_pc;
                self.next_reg = saved;
            }
            BindingPattern::Object { props, rest } => {
                let saved = self.next_reg;
                self.emit(Instruction::abc(
                    OpCode::RequireObjectCoercible,
                    src_reg,
                    0,
                    0,
                ));
                let val_reg = self.alloc_temp(span)?;
                let key_reg = self.alloc_temp(span)?;
                let excluded_reg = if rest.is_some() {
                    let reg = self.alloc_temp(span)?;
                    self.emit(Instruction::abc(OpCode::NewArray, reg, 0, 0));
                    Some(reg)
                } else {
                    None
                };
                for prop in props {
                    match &prop.key {
                        PropKeyKind::Atom(atom) => {
                            if let Some(excluded_reg) = excluded_reg {
                                let c = self.add_const(Constant::Atom(*atom), span)?;
                                self.emit(Instruction::abx(OpCode::LoadConst, key_reg, c));
                                self.emit(Instruction::abc(
                                    OpCode::SpreadPush,
                                    excluded_reg,
                                    key_reg,
                                    1,
                                ));
                            }
                            let c = self.add_const(Constant::Atom(*atom), span)?;
                            let ic = self.alloc_ic_slot(span)?;
                            self.emit(Instruction::abc(OpCode::GetProp, val_reg, src_reg, 0));
                            self.emit(Instruction::prop_extra(c, ic));
                        }
                        PropKeyKind::Computed(k_expr) => {
                            self.compile_expr(*k_expr, key_reg, arena, builder)?;
                            if let Some(excluded_reg) = excluded_reg {
                                self.emit(Instruction::abc(
                                    OpCode::ToPropertyKey,
                                    key_reg,
                                    key_reg,
                                    0,
                                ));
                                self.emit(Instruction::abc(
                                    OpCode::SpreadPush,
                                    excluded_reg,
                                    key_reg,
                                    1,
                                ));
                            }
                            self.emit(Instruction::abc(OpCode::GetElem, val_reg, src_reg, key_reg));
                        }
                    }
                    if let Some(def_expr) = prop.default {
                        let skip = self.emit_jump(OpCode::JumpIfNotUndef, val_reg);
                        self.compile_expr(def_expr, val_reg, arena, builder)?;
                        if let BindingPattern::Ident(name) = &prop.target {
                            if is_anonymous_function_definition(arena, def_expr) {
                                self.emit_set_function_name(val_reg, *name, span)?;
                            }
                        }
                        let end = self.code.len();
                        self.patch_jump(skip, end, span)?;
                    }
                    self.bind_pattern(
                        &prop.target,
                        val_reg,
                        var_kind,
                        is_script_top,
                        span,
                        arena,
                        builder,
                    )?;
                }
                if let Some(rest_name) = rest {
                    let rest_obj = self.alloc_temp(span)?;
                    self.emit(Instruction::abx(OpCode::NewObject, rest_obj, 0));
                    let excluded_sel = excluded_reg.expect("rest excluded key array missing") + 1;
                    self.emit(Instruction::abc(
                        OpCode::CopyProps,
                        rest_obj,
                        src_reg,
                        excluded_sel,
                    ));
                    self.bind_pattern(
                        &BindingPattern::Ident(*rest_name),
                        rest_obj,
                        var_kind,
                        is_script_top,
                        span,
                        arena,
                        builder,
                    )?;
                }
                self.next_reg = saved;
            }
        }
        Ok(())
    }

    fn compile_function_proto(
        &mut self,
        data: &FunctionData,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<u32, CompileError> {
        self.compile_function_proto_with_fields(data, &[], &[], arena, builder, false, false)
    }

    fn compile_function_proto_expr(
        &mut self,
        data: &FunctionData,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<u32, CompileError> {
        self.compile_function_proto_with_fields(data, &[], &[], arena, builder, true, false)
    }

    fn emit_class_fields(
        &mut self,
        fields: &[ClassField],
        target_reg: u8,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        if fields.is_empty() {
            return Ok(());
        }
        let saved = self.next_reg;
        let val_reg = self.alloc_temp(fields[0].span)?;
        let key_reg = self.alloc_temp(fields[0].span)?;
        let outer_new_target_is_undefined = self.new_target_is_undefined;
        for field in fields {
            if let Some(init) = field.init {
                self.new_target_is_undefined = true;
                let init_result = self.compile_expr(init, val_reg, arena, builder);
                self.new_target_is_undefined = outer_new_target_is_undefined;
                init_result?;
                if let PropKeyKind::Atom(atom) = &field.key {
                    if is_anonymous_function_definition(arena, init) {
                        self.emit_set_function_name(val_reg, *atom, field.span)?;
                    }
                }
            } else {
                self.emit(Instruction::abx(OpCode::LoadUndefined, val_reg, 0));
            }
            match &field.key {
                PropKeyKind::Atom(atom) => {
                    let c = self.add_const(Constant::Atom(*atom), field.span)?;
                    let ic = self.alloc_ic_slot(field.span)?;
                    self.emit(Instruction::abc(OpCode::SetProp, target_reg, val_reg, 0));
                    self.emit(Instruction::prop_extra(c, ic));
                }
                PropKeyKind::Computed(expr_id) => {
                    self.compile_expr(*expr_id, key_reg, arena, builder)?;
                    self.emit(Instruction::abc(
                        OpCode::SetElem,
                        target_reg,
                        key_reg,
                        val_reg,
                    ));
                }
            }
        }
        self.next_reg = saved;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_function_proto_with_fields(
        &mut self,
        data: &FunctionData,
        init_this_fields: &[ClassField],
        pending_super_fields: &[ClassField],
        arena: &AstArena,
        builder: &mut ChunkBuilder,
        is_named_expression: bool,
        is_derived_constructor: bool,
    ) -> Result<u32, CompileError> {
        let fixed_params = data.params.iter().filter(|p| !p.is_rest).count();
        let function_length = data
            .params
            .iter()
            .take_while(|p| !p.is_rest && p.default.is_none())
            .count();
        if fixed_params > 250 {
            return Err(CompileError {
                message: "function exceeded parameter limit".into(),
                span: data.span,
            });
        }
        let parent_new_target_is_undefined = self.new_target_is_undefined;
        let parent = std::mem::replace(self, FnCompiler::new(None, 0, false, false, false, None));
        let mut child = FnCompiler::new(
            data.name,
            fixed_params as u8,
            data.is_async,
            data.is_generator,
            data.is_arrow,
            Some(parent),
        );
        child.is_strict = data.is_strict;
        child.is_method = data.is_method;
        child.is_class_constructor = data.is_class_constructor;
        child.is_derived_constructor = is_derived_constructor;
        child.new_target_is_undefined = data.is_arrow && parent_new_target_is_undefined;
        child.function_length = function_length as u8;
        child.pending_super_fields = pending_super_fields.to_vec();
        child.with_scopes = child.capture_enclosing_with_scopes(data.span)?;

        // Incoming arguments are copied into the first `fixed_params`
        // registers by the VM. Parameter bindings are then initialized in
        // order in their own TDZ slots so default initializers observe TDZ for
        // later (and self-referential) parameters.
        let mut incoming_regs = Vec::with_capacity(fixed_params);
        for _ in data.params.iter().filter(|p| !p.is_rest) {
            incoming_regs.push(child.alloc_reg(data.span)?);
        }
        if is_named_expression {
            if let Some(name) = data.name {
                let slot = child.alloc_local_slot(data.span)?;
                child.push_local(Local {
                    name,
                    slot,
                    scope_depth: 0,
                    is_const: false,
                    is_function_name: true,
                    is_lexical: false,
                    is_param: false,
                    with_level: child.with_scopes.len(),
                    is_captured: false,
                    is_cell: false,
                });
                child.emit_load_special_to_slot(OpCode::LoadCallee, slot, data.span)?;
            }
        }
        for p in &data.params {
            let mut names = Vec::new();
            collect_pattern_idents(&p.pattern, &mut names);
            for name in names {
                child.declare_param_tdz_local(name, data.span)?;
            }
        }
        if !data.is_arrow {
            let slot = child.alloc_local_slot(data.span)?;
            child.push_local(Local {
                name: AtomId::ARGUMENTS,
                slot,
                scope_depth: 0,
                is_const: false,
                is_function_name: false,
                is_lexical: false,
                is_param: false,
                with_level: child.with_scopes.len(),
                is_captured: false,
                is_cell: false,
            });
            child.arguments_slot = Some(slot);
            if let Ok(reg) = u8::try_from(slot) {
                child.emit(Instruction::abx(OpCode::LoadUndefined, reg, 0));
                child.arguments_init_pc = Some(child.code.len() - 1);
            } else {
                child.emit_load_special_to_slot(OpCode::LoadArguments, slot, data.span)?;
            }
        }
        let rest_param = data.params.iter().find(|p| p.is_rest);

        let result = (|| -> Result<(), CompileError> {
            child.in_params = true;
            for (p, &reg) in data
                .params
                .iter()
                .filter(|p| !p.is_rest)
                .zip(&incoming_regs)
            {
                if let Some(def_expr) = p.default {
                    let skip = child.emit_jump(OpCode::JumpIfNotUndef, reg);
                    child.compile_expr(def_expr, reg, arena, builder)?;
                    if let BindingPattern::Ident(name) = &p.pattern {
                        if is_anonymous_function_definition(arena, def_expr) {
                            child.emit_set_function_name(reg, *name, data.span)?;
                        }
                    }
                    let end = child.code.len();
                    child.patch_jump(skip, end, data.span)?;
                }
                match &p.pattern {
                    BindingPattern::Ident(name) => {
                        let slot = child
                            .lookup_local_in_self(*name)
                            .expect("parameter binding must be declared")
                            .1;
                        child.emit_init_binding_slot(slot, reg, data.span)?;
                    }
                    _ => {
                        child.bind_pattern(
                            &p.pattern,
                            reg,
                            Some(VarKind::Let),
                            false,
                            data.span,
                            arena,
                            builder,
                        )?;
                    }
                }
            }
            if let Some(rp) = rest_param {
                let saved = child.next_reg;
                let rest_reg = child.alloc_temp(data.span)?;
                child.emit(Instruction::abc(
                    OpCode::RestArgs,
                    rest_reg,
                    fixed_params as u8,
                    0,
                ));
                match &rp.pattern {
                    BindingPattern::Ident(name) => {
                        let slot = child
                            .lookup_local_in_self(*name)
                            .expect("rest binding must be declared")
                            .1;
                        child.emit_init_binding_slot(slot, rest_reg, data.span)?;
                    }
                    _ => {
                        child.bind_pattern(
                            &rp.pattern,
                            rest_reg,
                            Some(VarKind::Let),
                            false,
                            data.span,
                            arena,
                            builder,
                        )?;
                    }
                }
                child.next_reg = saved;
            }
            child.in_params = false;

            if !init_this_fields.is_empty() {
                let saved = child.next_reg;
                let this_reg = child.alloc_temp(data.span)?;
                child.emit(Instruction::abx(OpCode::LoadThis, this_reg, 0));
                child.emit_class_fields(init_this_fields, this_reg, arena, builder)?;
                child.next_reg = saved;
            }

            if data.is_generator {
                child.emit(Instruction::abx(OpCode::SuspendGeneratorStart, 0, 0));
            }

            if data.is_arrow_expr {
                let expr_id = data.expr_body.expect("arrow expr missing body");
                let ret_reg = child.alloc_temp(data.span)?;
                child.compile_expr(expr_id, ret_reg, arena, builder)?;
                child.emit(Instruction::abx(OpCode::Return, ret_reg, 0));
            } else {
                let body_stmt = arena.stmt(data.body);
                if let StmtKind::Block(stmts) = &body_stmt.kind {
                    child.hoist_statements(stmts, arena, builder, false)?;
                    for &s in stmts {
                        child.compile_stmt(s, arena, builder, false)?;
                    }
                } else {
                    child.compile_stmt(data.body, arena, builder, false)?;
                }
                let ret_reg = child.alloc_temp(data.span)?;
                child.emit(Instruction::abx(OpCode::LoadUndefined, ret_reg, 0));
                child.emit(Instruction::abx(OpCode::Return, ret_reg, 0));
            }
            Ok(())
        })();

        let parent = *child.enclosing.take().unwrap();
        *self = parent;
        result?;
        if child.arguments_used {
            if let (Some(pc), Some(slot)) = (child.arguments_init_pc, child.arguments_slot) {
                if let Ok(reg) = u8::try_from(slot) {
                    child.code[pc] = Instruction::abx(OpCode::LoadArguments, reg, 0);
                }
            }
        }

        let proto = child.finish();
        Ok(builder.push_proto(proto))
    }

    fn compile_class(
        &mut self,
        data: &ClassData,
        dst: u8,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let saved = self.next_reg;
        let ctor_reg = if dst < saved {
            self.alloc_temp(data.span)?
        } else {
            if dst >= self.next_reg {
                self.next_reg = dst + 1;
                if self.next_reg > self.max_regs {
                    self.max_regs = self.next_reg;
                }
            }
            dst
        };

        let instance_fields: Vec<ClassField> = data
            .fields
            .iter()
            .filter(|f| !f.is_static)
            .cloned()
            .collect();

        // Compile constructor (or default empty constructor calling super(...args) if subclass).
        if let Some(ctor) = &data.constructor {
            let mut ctor_data = ctor.clone();
            if ctor_data.name.is_none() {
                ctor_data.name = data.name;
            }
            let pid = if data.super_class.is_some() {
                self.compile_function_proto_with_fields(
                    &ctor_data,
                    &[],
                    &instance_fields,
                    arena,
                    builder,
                    false,
                    true,
                )?
            } else {
                self.compile_function_proto_with_fields(
                    &ctor_data,
                    &instance_fields,
                    &[],
                    arena,
                    builder,
                    false,
                    false,
                )?
            };
            let idx = self.add_nested_proto(pid, data.span)?;
            self.emit(Instruction::abx(OpCode::Closure, ctor_reg, idx));
        } else {
            let parent =
                std::mem::replace(self, FnCompiler::new(None, 0, false, false, false, None));
            let mut default_ctor = FnCompiler::new(data.name, 0, false, false, false, Some(parent));
            default_ctor.is_strict = true;
            default_ctor.is_class_constructor = true;
            default_ctor.is_derived_constructor = data.super_class.is_some();
            let res = (|| -> Result<(), CompileError> {
                if data.super_class.is_some() {
                    let args_reg = default_ctor.alloc_temp(data.span)?;
                    let ret_reg = default_ctor.alloc_temp(data.span)?;
                    default_ctor.emit(Instruction::abc(OpCode::RestArgs, args_reg, 0, 0));
                    default_ctor.emit(Instruction::abc(
                        OpCode::SuperConstruct,
                        ret_reg,
                        args_reg,
                        0,
                    ));
                }
                if !instance_fields.is_empty() {
                    let saved = default_ctor.next_reg;
                    let this_reg = default_ctor.alloc_temp(data.span)?;
                    default_ctor.emit(Instruction::abx(OpCode::LoadThis, this_reg, 0));
                    default_ctor.emit_class_fields(&instance_fields, this_reg, arena, builder)?;
                    default_ctor.next_reg = saved;
                }
                let r = default_ctor.alloc_temp(data.span)?;
                default_ctor.emit(Instruction::abx(OpCode::LoadUndefined, r, 0));
                default_ctor.emit(Instruction::abx(OpCode::Return, r, 0));
                Ok(())
            })();
            let parent = *default_ctor.enclosing.take().unwrap();
            *self = parent;
            res?;
            let pid = builder.push_proto(default_ctor.finish());
            let idx = self.add_nested_proto(pid, data.span)?;
            self.emit(Instruction::abx(OpCode::Closure, ctor_reg, idx));
        }

        // Link inheritance chain if `extends` present.
        if let Some(super_expr) = data.super_class {
            let super_reg = self.alloc_temp(data.span)?;
            self.compile_expr(super_expr, super_reg, arena, builder)?;
            self.emit(Instruction::abc(
                OpCode::SetClassProto,
                ctor_reg,
                super_reg,
                0,
            ));
            self.next_reg = super_reg;
        }

        let proto_reg = self.alloc_temp(data.span)?;
        let proto_atom = self.add_const(Constant::Atom(AtomId::PROTOTYPE), data.span)?;
        let ic = self.alloc_ic_slot(data.span)?;
        self.emit(Instruction::abc(OpCode::GetProp, proto_reg, ctor_reg, 0));
        self.emit(Instruction::prop_extra(proto_atom, ic));
        self.emit(Instruction::abc(
            OpCode::SetHomeObject,
            ctor_reg,
            proto_reg,
            0,
        ));

        let key_reg = self.alloc_temp(data.span)?;
        let fn_reg = self.alloc_temp(data.span)?;
        for m in &data.members {
            let target_obj = if m.is_static { ctor_reg } else { proto_reg };
            match &m.key {
                PropKeyKind::Atom(atom) => {
                    let c = self.add_const(Constant::Atom(*atom), m.span)?;
                    self.emit(Instruction::abx(OpCode::LoadConst, key_reg, c));
                }
                PropKeyKind::Computed(expr_id) => {
                    self.compile_expr(*expr_id, key_reg, arena, builder)?;
                }
            }
            let pid = self.compile_function_proto(&m.func, arena, builder)?;
            let idx = self.add_nested_proto(pid, m.span)?;
            self.emit(Instruction::abx(OpCode::Closure, fn_reg, idx));
            match m.kind {
                PropKind::Get => {
                    self.emit(Instruction::abc(
                        OpCode::DefineAccessor,
                        target_obj,
                        key_reg,
                        fn_reg,
                    ));
                    self.emit(Instruction(0));
                }
                PropKind::Set => {
                    self.emit(Instruction::abc(
                        OpCode::DefineAccessor,
                        target_obj,
                        key_reg,
                        fn_reg,
                    ));
                    self.emit(Instruction(1));
                }
                _ => {
                    self.emit(Instruction::abc(
                        OpCode::DefineMethod,
                        target_obj,
                        key_reg,
                        fn_reg,
                    ));
                }
            }
        }

        if !data.static_items.is_empty() {
            let parent =
                std::mem::replace(self, FnCompiler::new(None, 0, false, false, false, None));
            let mut static_init = FnCompiler::new(None, 0, false, false, false, Some(parent));
            static_init.is_strict = true;
            static_init.is_method = true;
            static_init.new_target_is_undefined = true;
            let res = (|| -> Result<(), CompileError> {
                let this_reg = static_init.alloc_temp(data.span)?;
                static_init.emit(Instruction::abx(OpCode::LoadThis, this_reg, 0));
                for item in &data.static_items {
                    match item {
                        ClassStaticItem::Field(field) => {
                            static_init.emit_class_fields(
                                std::slice::from_ref(field),
                                this_reg,
                                arena,
                                builder,
                            )?;
                        }
                        ClassStaticItem::Block(block_id) => {
                            let block_stmt = arena.stmt(*block_id);
                            if let StmtKind::Block(stmts) = &block_stmt.kind {
                                static_init.begin_scope();
                                static_init.hoist_lexical_only(stmts, arena, builder)?;
                                for &s in stmts {
                                    static_init.compile_stmt(s, arena, builder, false)?;
                                }
                                static_init.end_scope();
                            } else {
                                static_init.compile_stmt(*block_id, arena, builder, false)?;
                            }
                        }
                    }
                }
                let ret_reg = static_init.alloc_temp(data.span)?;
                static_init.emit(Instruction::abx(OpCode::LoadUndefined, ret_reg, 0));
                static_init.emit(Instruction::abx(OpCode::Return, ret_reg, 0));
                Ok(())
            })();
            let parent = *static_init.enclosing.take().unwrap();
            *self = parent;
            res?;
            let pid = builder.push_proto(static_init.finish());
            let idx = self.add_nested_proto(pid, data.span)?;
            let call_saved = self.next_reg;
            let call_base = self.alloc_temp_block(2, data.span)?;
            let call_dst = self.alloc_temp(data.span)?;
            self.emit(Instruction::abc(OpCode::Move, call_base, ctor_reg, 0));
            self.emit(Instruction::abx(OpCode::Closure, call_base + 1, idx));
            self.emit(Instruction::abc(
                OpCode::SetHomeObject,
                call_base + 1,
                ctor_reg,
                0,
            ));
            self.emit(Instruction::abc(
                OpCode::CallMethod,
                call_dst,
                call_base + 1,
                0,
            ));
            self.next_reg = call_saved;
        }

        if ctor_reg != dst {
            self.emit(Instruction::abc(OpCode::Move, dst, ctor_reg, 0));
        }
        self.next_reg = saved;
        Ok(())
    }

    fn finish(self) -> FunctionProto {
        let total_regs = if self.max_spill_slot > 256 {
            self.max_spill_slot
        } else {
            u16::from(self.max_regs)
        };
        FunctionProto {
            name: self.name,
            param_count: self.param_count,
            function_length: self.function_length,
            max_regs: total_regs.max(u16::from(self.param_count)).max(1),
            ic_count: self.ic_count,
            is_async: self.is_async,
            is_generator: self.is_generator,
            is_arrow: self.is_arrow,
            is_strict: self.is_strict,
            is_method: self.is_method,
            is_class_constructor: self.is_class_constructor,
            is_derived_constructor: self.is_derived_constructor,
            code: self.code,
            constants: self.constants,
            upvalues: self.upvalues,
            nested_protos: self.nested_protos,
            exception_handlers: self.exception_handlers,
            eval_sites: self.eval_sites,
            eval_scope_slots: self.eval_scope_slots,
        }
    }

    fn emit_iterator_close(
        &mut self,
        info: IterCloseInfo,
        suppress_errors: bool,
        span: Span,
    ) -> Result<(), CompileError> {
        if !info.is_async {
            self.emit(Instruction::abc(
                OpCode::IteratorClose,
                0,
                info.iter_reg,
                u8::from(suppress_errors),
            ));
            return Ok(());
        }
        let saved = self.next_reg;
        let method_reg = self.alloc_temp(span)?;
        let result_reg = self.alloc_temp(span)?;
        let call_base = self.alloc_temp_block(2, span)?;
        let handler_index = if suppress_errors {
            let catch_reg = self.alloc_temp(span)?;
            let scope_close_reg = if self.next_spill_slot > 256 {
                self.next_spill_slot
            } else {
                u16::from(self.next_reg)
            };
            let try_start = self.code.len() as u32;
            let idx = self.exception_handlers.len();
            self.exception_handlers.push(ExceptionHandler {
                try_start,
                try_end: try_start,
                handler_pc: 0,
                exception_reg: catch_reg,
                scope_close_reg,
                is_finally: false,
                runs_on_return: false,
            });
            Some(idx)
        } else {
            None
        };
        let return_const = self.add_const(Constant::Atom(AtomId::RETURN), span)?;
        let return_ic = self.alloc_ic_slot(span)?;
        self.emit(Instruction::abc(
            OpCode::GetProp,
            method_reg,
            info.iter_reg,
            0,
        ));
        self.emit(Instruction::prop_extra(return_const, return_ic));
        let skip_null = self.emit_jump(OpCode::JumpIfNullish, method_reg);
        self.emit(Instruction::abc(OpCode::Move, call_base, info.iter_reg, 0));
        self.emit(Instruction::abc(OpCode::Move, call_base + 1, method_reg, 0));
        self.emit(Instruction::abc(
            OpCode::CallMethod,
            result_reg,
            call_base + 1,
            0,
        ));
        self.emit(Instruction::abc(OpCode::Await, result_reg, result_reg, 0));
        self.emit(Instruction::abc(OpCode::RequireObject, result_reg, 0, 0));
        let after_skip = self.code.len();
        self.patch_jump(skip_null, after_skip, span)?;
        if let Some(idx) = handler_index {
            let try_end = self.code.len() as u32;
            let jmp_over = self.emit_jump(OpCode::Jump, 0);
            let handler_pc = self.code.len() as u32;
            let after_handler = self.code.len();
            self.patch_jump(jmp_over, after_handler, span)?;
            self.exception_handlers[idx].try_end = try_end;
            self.exception_handlers[idx].handler_pc = handler_pc;
        }
        self.next_reg = saved;
        Ok(())
    }

    fn emit_abrupt_exit(
        &mut self,
        target_loop: Option<usize>,
        close_target_loop: bool,
        span: Span,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
        is_script: bool,
    ) -> Result<(), CompileError> {
        enum Action {
            Finally(usize),
            CloseLoop(usize),
        }
        let full = std::mem::take(&mut self.finally_stack);
        let loop_count = self.loops.len();
        let mut actions = Vec::new();
        for level in (0..loop_count).rev() {
            for i in (0..full.len()).rev() {
                if full[i].loop_level == level + 1 {
                    actions.push(Action::Finally(i));
                }
            }
            let should_close = match target_loop {
                None => true,
                Some(idx) => {
                    if level > idx {
                        true
                    } else if level == idx {
                        close_target_loop
                    } else {
                        false
                    }
                }
            };
            if should_close {
                actions.push(Action::CloseLoop(level));
            }
            if let Some(idx) = target_loop {
                if level == idx {
                    break;
                }
            }
        }
        if target_loop.is_none() {
            for i in (0..full.len()).rev() {
                if full[i].loop_level == 0 {
                    actions.push(Action::Finally(i));
                }
            }
        }
        let mut result = Ok(());
        for action in actions {
            match action {
                Action::Finally(i) => {
                    self.finally_stack = full[..i].to_vec();
                    let saved = self.next_reg;
                    let saved_with =
                        std::mem::replace(&mut self.with_scopes, full[i].with_scopes.clone());
                    result = self.compile_stmt(full[i].stmt, arena, builder, is_script);
                    self.with_scopes = saved_with;
                    self.next_reg = saved;
                    if result.is_err() {
                        break;
                    }
                }
                Action::CloseLoop(level) => {
                    if let Some(info) = self.loops[level].iterator_close {
                        self.emit(Instruction::abx(OpCode::LoadBool, info.closed_reg, 1));
                        result = self.emit_iterator_close(info, false, span);
                        if result.is_err() {
                            break;
                        }
                    }
                }
            }
        }
        self.finally_stack = full;
        result
    }

    fn compile_yield_delegate(
        &mut self,
        arg: Option<ExprId>,
        dst: u8,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
        span: Span,
    ) -> Result<(), CompileError> {
        let saved = self.next_reg;
        let is_async_gen = self.is_async && self.is_generator;
        let obj_reg = self.alloc_temp(span)?;
        let iter_reg = self.alloc_temp(span)?;
        let next_method_reg = self.alloc_temp(span)?;
        let mode_reg = self.alloc_temp(span)?;
        let arg_reg = self.alloc_temp(span)?;
        let res_reg = self.alloc_temp(span)?;
        let done_reg = self.alloc_temp(span)?;
        let val_reg = self.alloc_temp(span)?;
        let cond_reg = self.alloc_temp(span)?;
        let tmp_reg = self.alloc_temp(span)?;
        let method_reg = self.alloc_temp(span)?;
        let call_base = self.alloc_temp_block(3, span)?;

        if let Some(expr_id) = arg {
            self.compile_expr(expr_id, obj_reg, arena, builder)?;
        } else {
            self.emit(Instruction::abx(OpCode::LoadUndefined, obj_reg, 0));
        }
        let get_iter_op = if is_async_gen {
            OpCode::GetAsyncIterator
        } else {
            OpCode::GetIterator
        };
        self.emit(Instruction::abc(get_iter_op, iter_reg, obj_reg, 0));
        let next_const = self.add_const(Constant::Atom(AtomId::NEXT), span)?;
        let next_ic = self.alloc_ic_slot(span)?;
        self.emit(Instruction::abc(
            OpCode::GetProp,
            next_method_reg,
            iter_reg,
            0,
        ));
        self.emit(Instruction::prop_extra(next_const, next_ic));
        self.emit(Instruction::asbx(OpCode::LoadSmi, mode_reg, 0));
        self.emit(Instruction::abx(OpCode::LoadUndefined, arg_reg, 0));
        let done_const = self.add_const(Constant::Atom(AtomId::DONE), span)?;
        let done_ic = self.alloc_ic_slot(span)?;
        let value_const = self.add_const(Constant::Atom(AtomId::VALUE), span)?;
        let value_ic = self.alloc_ic_slot(span)?;

        let loop_start = self.code.len();
        // mode == 0: next branch
        self.emit(Instruction::asbx(OpCode::LoadSmi, tmp_reg, 0));
        self.emit(Instruction::abc(
            OpCode::StrictEq,
            cond_reg,
            mode_reg,
            tmp_reg,
        ));
        let jmp_not_next = self.emit_jump(OpCode::JumpIfFalse, cond_reg);
        self.emit(Instruction::abc(OpCode::Move, call_base, iter_reg, 0));
        self.emit(Instruction::abc(
            OpCode::Move,
            call_base + 1,
            next_method_reg,
            0,
        ));
        self.emit(Instruction::abc(OpCode::Move, call_base + 2, arg_reg, 0));
        self.emit(Instruction::abc(
            OpCode::CallMethod,
            res_reg,
            call_base + 1,
            1,
        ));
        if is_async_gen {
            self.emit(Instruction::abc(OpCode::Await, res_reg, res_reg, 0));
        }
        self.emit(Instruction::abc(OpCode::RequireObject, res_reg, 0, 0));
        self.emit(Instruction::abc(OpCode::GetProp, done_reg, res_reg, 0));
        self.emit(Instruction::prop_extra(done_const, done_ic));
        self.emit(Instruction::abc(OpCode::GetProp, val_reg, res_reg, 0));
        self.emit(Instruction::prop_extra(value_const, value_ic));
        let jmp_next_done = self.emit_jump(OpCode::JumpIfTrue, done_reg);
        self.emit(Instruction::abc(
            OpCode::YieldStar,
            arg_reg,
            val_reg,
            mode_reg,
        ));
        let jmp_back_next = self.emit_jump(OpCode::Jump, 0);
        self.patch_jump(jmp_back_next, loop_start, span)?;

        // mode == 1: throw branch
        let throw_label = self.code.len();
        self.patch_jump(jmp_not_next, throw_label, span)?;
        self.emit(Instruction::asbx(OpCode::LoadSmi, tmp_reg, 1));
        self.emit(Instruction::abc(
            OpCode::StrictEq,
            cond_reg,
            mode_reg,
            tmp_reg,
        ));
        let jmp_not_throw = self.emit_jump(OpCode::JumpIfFalse, cond_reg);
        let throw_const = self.add_const(Constant::Atom(AtomId::THROW), span)?;
        let throw_ic = self.alloc_ic_slot(span)?;
        self.emit(Instruction::abc(OpCode::GetProp, method_reg, iter_reg, 0));
        self.emit(Instruction::prop_extra(throw_const, throw_ic));
        let jmp_missing_throw = self.emit_jump(OpCode::JumpIfNullish, method_reg);
        self.emit(Instruction::abc(OpCode::Move, call_base, iter_reg, 0));
        self.emit(Instruction::abc(OpCode::Move, call_base + 1, method_reg, 0));
        self.emit(Instruction::abc(OpCode::Move, call_base + 2, arg_reg, 0));
        self.emit(Instruction::abc(
            OpCode::CallMethod,
            res_reg,
            call_base + 1,
            1,
        ));
        if is_async_gen {
            self.emit(Instruction::abc(OpCode::Await, res_reg, res_reg, 0));
        }
        self.emit(Instruction::abc(OpCode::RequireObject, res_reg, 0, 0));
        self.emit(Instruction::abc(OpCode::GetProp, done_reg, res_reg, 0));
        self.emit(Instruction::prop_extra(done_const, done_ic));
        self.emit(Instruction::abc(OpCode::GetProp, val_reg, res_reg, 0));
        self.emit(Instruction::prop_extra(value_const, value_ic));
        let jmp_throw_done = self.emit_jump(OpCode::JumpIfTrue, done_reg);
        self.emit(Instruction::abc(
            OpCode::YieldStar,
            arg_reg,
            val_reg,
            mode_reg,
        ));
        let jmp_back_throw = self.emit_jump(OpCode::Jump, 0);
        self.patch_jump(jmp_back_throw, loop_start, span)?;

        let throw_missing_label = self.code.len();
        self.patch_jump(jmp_missing_throw, throw_missing_label, span)?;
        self.emit_iterator_close(
            IterCloseInfo {
                iter_reg,
                closed_reg: 0,
                is_async: is_async_gen,
            },
            false,
            span,
        )?;
        self.emit(Instruction::abx(OpCode::ThrowTypeError, 0, 0));

        // mode == 2: return branch
        let return_label = self.code.len();
        self.patch_jump(jmp_not_throw, return_label, span)?;
        let return_const = self.add_const(Constant::Atom(AtomId::RETURN), span)?;
        let return_ic = self.alloc_ic_slot(span)?;
        self.emit(Instruction::abc(OpCode::GetProp, method_reg, iter_reg, 0));
        self.emit(Instruction::prop_extra(return_const, return_ic));
        let jmp_missing_return = self.emit_jump(OpCode::JumpIfNullish, method_reg);
        self.emit(Instruction::abc(OpCode::Move, call_base, iter_reg, 0));
        self.emit(Instruction::abc(OpCode::Move, call_base + 1, method_reg, 0));
        self.emit(Instruction::abc(OpCode::Move, call_base + 2, arg_reg, 0));
        self.emit(Instruction::abc(
            OpCode::CallMethod,
            res_reg,
            call_base + 1,
            1,
        ));
        if is_async_gen {
            self.emit(Instruction::abc(OpCode::Await, res_reg, res_reg, 0));
        }
        self.emit(Instruction::abc(OpCode::RequireObject, res_reg, 0, 0));
        self.emit(Instruction::abc(OpCode::GetProp, done_reg, res_reg, 0));
        self.emit(Instruction::prop_extra(done_const, done_ic));
        self.emit(Instruction::abc(OpCode::GetProp, val_reg, res_reg, 0));
        self.emit(Instruction::prop_extra(value_const, value_ic));
        let jmp_return_done = self.emit_jump(OpCode::JumpIfTrue, done_reg);
        self.emit(Instruction::abc(
            OpCode::YieldStar,
            arg_reg,
            val_reg,
            mode_reg,
        ));
        let jmp_back_return = self.emit_jump(OpCode::Jump, 0);
        self.patch_jump(jmp_back_return, loop_start, span)?;

        let return_missing_label = self.code.len();
        self.patch_jump(jmp_missing_return, return_missing_label, span)?;
        if is_async_gen {
            self.emit(Instruction::abc(OpCode::Await, arg_reg, arg_reg, 0));
        }
        self.emit_abrupt_exit(None, false, span, arena, builder, false)?;
        self.emit(Instruction::abx(OpCode::Return, arg_reg, 0));

        let return_done_label = self.code.len();
        self.patch_jump(jmp_return_done, return_done_label, span)?;
        self.emit_abrupt_exit(None, false, span, arena, builder, false)?;
        self.emit(Instruction::abx(OpCode::Return, val_reg, 0));

        let result_done_label = self.code.len();
        self.patch_jump(jmp_next_done, result_done_label, span)?;
        self.patch_jump(jmp_throw_done, result_done_label, span)?;
        if dst != val_reg {
            self.emit(Instruction::abc(OpCode::Move, dst, val_reg, 0));
        }
        self.next_reg = saved;
        Ok(())
    }

    fn compile_call_args_array(
        &mut self,
        args: &[CallArg],
        dst_arr: u8,
        span: Span,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        self.emit(Instruction::abc(OpCode::NewArray, dst_arr, 0, 0));
        let saved = self.next_reg;
        let tmp = self.alloc_temp(span)?;
        for arg in args {
            match arg {
                CallArg::Expr(e) => {
                    self.compile_expr(*e, tmp, arena, builder)?;
                    self.emit(Instruction::abc(OpCode::SpreadPush, dst_arr, tmp, 1));
                }
                CallArg::Spread(e) => {
                    self.compile_expr(*e, tmp, arena, builder)?;
                    self.emit(Instruction::abc(OpCode::SpreadPush, dst_arr, tmp, 0));
                }
            }
        }
        self.next_reg = saved;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn push_spilled_call_node(
        &mut self,
        callee: ExprId,
        args: &[CallArg],
        optional: bool,
        target: SpillTarget,
        span: Span,
        arena: &AstArena,
        states: &mut Vec<PendingNode>,
        tasks: &mut Vec<SpillTask>,
    ) -> Result<(), CompileError> {
        let saved_next = self.next_reg;
        let saved_spill = self.next_spill_slot;
        let has_spread = args.iter().any(|a| matches!(a, CallArg::Spread(_)));
        let use_array = has_spread || args.len() > 240;
        let shape = match &arena.expr(callee).kind {
            ExprKind::MemberProp {
                object,
                property,
                optional: mem_opt,
            } => CallShape::MemberProp {
                object: *object,
                property: *property,
                mem_opt: *mem_opt,
            },
            ExprKind::MemberElem {
                object,
                index,
                optional: mem_opt,
            } => CallShape::MemberElem {
                object: *object,
                index: *index,
                mem_opt: *mem_opt,
            },
            ExprKind::Ident(atom) => {
                let var = self.resolve_var(*atom, span)?;
                let with_callable = self.with_scopes.len() > var.with_level();
                CallShape::Ident {
                    atom: *atom,
                    var,
                    with_callable,
                }
            }
            _ => CallShape::PlainExpr(callee),
        };
        let is_method = match &shape {
            CallShape::PlainExpr(_) => false,
            CallShape::Ident { with_callable, .. } => *with_callable,
            CallShape::MemberProp { .. } | CallShape::MemberElem { .. } => true,
        };
        let has_member_elem = matches!(shape, CallShape::MemberElem { .. });
        let base_slots = (if is_method { 2 } else { 1 })
            + usize::from(has_member_elem)
            + if use_array { 2 } else { args.len() };
        let spill_base = self.reserve_spill_slots(base_slots, span)?;
        let receiver_slot = spill_base;
        let callee_slot = if is_method {
            spill_base + 1
        } else {
            spill_base
        };
        let key_slot = if has_member_elem {
            Some(spill_base + 2)
        } else {
            None
        };
        let args_base_slot = if is_method {
            spill_base + 2 + u16::from(has_member_elem)
        } else {
            spill_base + 1
        };
        let args_arr_slot = args_base_slot;
        let args_scratch_slot = args_base_slot + 1;
        let (property, mem_opt) = match &shape {
            CallShape::MemberProp {
                property, mem_opt, ..
            } => (Some(*property), *mem_opt),
            CallShape::MemberElem { mem_opt, .. } => (None, *mem_opt),
            _ => (None, false),
        };
        let eval_site = if !optional
            && matches!(
                shape,
                CallShape::Ident {
                    atom: AtomId::EVAL,
                    ..
                }
            ) {
            Some(self.build_eval_site(span)?)
        } else {
            None
        };
        let mut state = PendingCall {
            dst: target,
            saved_next,
            saved_spill,
            span,
            is_method,
            use_array,
            optional,
            args_len: args.len(),
            receiver_slot,
            callee_slot,
            key_slot,
            args_base_slot,
            args_arr_slot,
            args_scratch_slot,
            property,
            mem_opt,
            opt_jmp: None,
            call_opt: None,
            eval_site,
        };
        if let CallShape::Ident {
            atom,
            var,
            with_callable,
        } = shape
        {
            if with_callable {
                let this_reg = self.alloc_temp(span)?;
                let callee_reg = self.alloc_temp(span)?;
                self.emit_resolve_ident_callable(atom, &var, this_reg, callee_reg, span)?;
                self.emit_store_local(receiver_slot, this_reg);
                self.emit_store_local(callee_slot, callee_reg);
                self.next_reg = saved_next;
            } else {
                let tmp = self.alloc_temp(span)?;
                self.emit_load_resolved(tmp, atom, &var, span)?;
                self.emit_store_local(callee_slot, tmp);
                self.next_reg = saved_next;
            }
            if optional {
                state.call_opt = Some(self.emit_spill_nullish_jump(callee_slot, span)?);
            }
        }
        let state_idx = states.len();
        states.push(PendingNode::Call(state));
        tasks.push(SpillTask::FinishCall { state: state_idx });
        if use_array {
            for arg in args.iter().rev() {
                let (expr, spread) = match arg {
                    CallArg::Expr(e) => (*e, true),
                    CallArg::Spread(e) => (*e, false),
                };
                tasks.push(SpillTask::SpreadPush {
                    state: state_idx,
                    spread,
                });
                tasks.push(SpillTask::Eval {
                    expr,
                    target: SpillTarget::Spill(args_scratch_slot),
                });
            }
            tasks.push(SpillTask::NewArgsArray { state: state_idx });
        } else {
            for (i, arg) in args.iter().enumerate().rev() {
                if let CallArg::Expr(expr) = arg {
                    tasks.push(SpillTask::Eval {
                        expr: *expr,
                        target: SpillTarget::Spill(args_base_slot + i as u16),
                    });
                }
            }
        }
        match shape {
            CallShape::PlainExpr(expr) => {
                if optional {
                    tasks.push(SpillTask::CalleeCheck { state: state_idx });
                }
                tasks.push(SpillTask::Eval {
                    expr,
                    target: SpillTarget::Spill(callee_slot),
                });
            }
            CallShape::Ident { .. } => {}
            CallShape::MemberProp { object, .. } => {
                if optional {
                    tasks.push(SpillTask::CalleeCheck { state: state_idx });
                }
                tasks.push(SpillTask::MemberPropGet { state: state_idx });
                if mem_opt {
                    tasks.push(SpillTask::ReceiverCheck { state: state_idx });
                }
                tasks.push(SpillTask::Eval {
                    expr: object,
                    target: SpillTarget::Spill(receiver_slot),
                });
            }
            CallShape::MemberElem { object, index, .. } => {
                if optional {
                    tasks.push(SpillTask::CalleeCheck { state: state_idx });
                }
                tasks.push(SpillTask::MemberElemGet { state: state_idx });
                tasks.push(SpillTask::Eval {
                    expr: index,
                    target: SpillTarget::Spill(key_slot.expect("member key slot")),
                });
                if mem_opt {
                    tasks.push(SpillTask::ReceiverCheck { state: state_idx });
                }
                tasks.push(SpillTask::Eval {
                    expr: object,
                    target: SpillTarget::Spill(receiver_slot),
                });
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn push_spilled_new_node(
        &mut self,
        callee: ExprId,
        args: &[CallArg],
        target: SpillTarget,
        span: Span,
        states: &mut Vec<PendingNode>,
        tasks: &mut Vec<SpillTask>,
    ) -> Result<(), CompileError> {
        let saved_next = self.next_reg;
        let saved_spill = self.next_spill_slot;
        let has_spread = args.iter().any(|a| matches!(a, CallArg::Spread(_)));
        let use_array = has_spread || args.len() > 240;
        let total_slots = if use_array { 3 } else { 1 + args.len() };
        let spill_base = self.reserve_spill_slots(total_slots, span)?;
        let callee_slot = spill_base;
        let args_base_slot = spill_base + 1;
        let args_arr_slot = args_base_slot;
        let args_scratch_slot = args_base_slot + 1;
        let state = PendingNew {
            dst: target,
            saved_next,
            saved_spill,
            span,
            use_array,
            args_len: args.len(),
            callee_slot,
            args_base_slot,
            args_arr_slot,
            args_scratch_slot,
        };
        let state_idx = states.len();
        states.push(PendingNode::New(state));
        tasks.push(SpillTask::FinishNew { state: state_idx });
        if use_array {
            for arg in args.iter().rev() {
                let (expr, spread) = match arg {
                    CallArg::Expr(e) => (*e, true),
                    CallArg::Spread(e) => (*e, false),
                };
                tasks.push(SpillTask::SpreadPush {
                    state: state_idx,
                    spread,
                });
                tasks.push(SpillTask::Eval {
                    expr,
                    target: SpillTarget::Spill(args_scratch_slot),
                });
            }
            tasks.push(SpillTask::NewArgsArray { state: state_idx });
        } else {
            for (i, arg) in args.iter().enumerate().rev() {
                if let CallArg::Expr(expr) = arg {
                    tasks.push(SpillTask::Eval {
                        expr: *expr,
                        target: SpillTarget::Spill(args_base_slot + i as u16),
                    });
                }
            }
        }
        tasks.push(SpillTask::Eval {
            expr: callee,
            target: SpillTarget::Spill(callee_slot),
        });
        Ok(())
    }

    fn run_spilled_tasks(
        &mut self,
        states: &mut Vec<PendingNode>,
        tasks: &mut Vec<SpillTask>,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        while let Some(task) = tasks.pop() {
            match task {
                SpillTask::Eval { expr, target } => {
                    let expr_data = &arena.expr(expr).kind;
                    if let ExprKind::Call {
                        callee,
                        args,
                        optional,
                    } = expr_data
                    {
                        let is_super = matches!(arena.expr(*callee).kind, ExprKind::Super);
                        let is_super_method = matches!(
                            &arena.expr(*callee).kind,
                            ExprKind::MemberProp { object, .. }
                                if matches!(arena.expr(*object).kind, ExprKind::Super)
                        );
                        if !is_super && !is_super_method {
                            self.push_spilled_call_node(
                                *callee,
                                args,
                                *optional,
                                target,
                                arena.expr(expr).span,
                                arena,
                                states,
                                tasks,
                            )?;
                            continue;
                        }
                    } else if let ExprKind::New { callee, args } = expr_data {
                        self.push_spilled_new_node(
                            *callee,
                            args,
                            target,
                            arena.expr(expr).span,
                            states,
                            tasks,
                        )?;
                        continue;
                    }
                    match target {
                        SpillTarget::Spill(slot) => {
                            self.compile_expr_to_spill(expr, slot, arena, builder)?;
                        }
                        SpillTarget::Reg(reg) => {
                            self.compile_expr(expr, reg, arena, builder)?;
                        }
                    }
                }
                SpillTask::NewArgsArray { state } => {
                    let (slot, span) = match &states[state] {
                        PendingNode::Call(call) => (call.args_arr_slot, call.span),
                        PendingNode::New(new_state) => (new_state.args_arr_slot, new_state.span),
                    };
                    let saved = self.next_reg;
                    let arr_reg = self.alloc_temp(span)?;
                    self.emit(Instruction::abc(OpCode::NewArray, arr_reg, 0, 0));
                    self.emit_store_local(slot, arr_reg);
                    self.next_reg = saved;
                }
                SpillTask::SpreadPush { state, spread } => {
                    let (arr_slot, scratch_slot, span) = match &states[state] {
                        PendingNode::Call(call) => {
                            (call.args_arr_slot, call.args_scratch_slot, call.span)
                        }
                        PendingNode::New(new_state) => (
                            new_state.args_arr_slot,
                            new_state.args_scratch_slot,
                            new_state.span,
                        ),
                    };
                    let saved = self.next_reg;
                    let arr_reg = self.alloc_temp(span)?;
                    let val_reg = self.alloc_temp(span)?;
                    self.emit_load_local(arr_reg, arr_slot);
                    self.emit_load_local(val_reg, scratch_slot);
                    self.emit(Instruction::abc(
                        OpCode::SpreadPush,
                        arr_reg,
                        val_reg,
                        u8::from(spread),
                    ));
                    self.next_reg = saved;
                }
                SpillTask::ReceiverCheck { state } => {
                    let (enabled, slot, span) = match &states[state] {
                        PendingNode::Call(call) => (call.mem_opt, call.receiver_slot, call.span),
                        PendingNode::New(_) => (false, 0, Span::DUMMY),
                    };
                    if enabled {
                        let jump = self.emit_spill_nullish_jump(slot, span)?;
                        if let PendingNode::Call(call) = &mut states[state] {
                            call.opt_jmp = Some(jump);
                        }
                    }
                }
                SpillTask::MemberPropGet { state } => {
                    let (property, receiver_slot, callee_slot, span) = match &states[state] {
                        PendingNode::Call(call) => (
                            call.property.expect("member property atom"),
                            call.receiver_slot,
                            call.callee_slot,
                            call.span,
                        ),
                        PendingNode::New(_) => unreachable!("member get for new"),
                    };
                    let saved = self.next_reg;
                    let obj_reg = self.alloc_temp(span)?;
                    let callee_reg = self.alloc_temp(span)?;
                    self.emit_load_local(obj_reg, receiver_slot);
                    let atom_idx = self.add_const(Constant::Atom(property), span)?;
                    let ic_slot = self.alloc_ic_slot(span)?;
                    self.emit(Instruction::abc(OpCode::GetProp, callee_reg, obj_reg, 0));
                    self.emit(Instruction::prop_extra(atom_idx, ic_slot));
                    self.emit_store_local(callee_slot, callee_reg);
                    self.next_reg = saved;
                }
                SpillTask::MemberElemGet { state } => {
                    let (receiver_slot, key_slot, callee_slot, span) = match &states[state] {
                        PendingNode::Call(call) => (
                            call.receiver_slot,
                            call.key_slot.expect("member key slot"),
                            call.callee_slot,
                            call.span,
                        ),
                        PendingNode::New(_) => unreachable!("member get for new"),
                    };
                    let saved = self.next_reg;
                    let obj_reg = self.alloc_temp(span)?;
                    let key_reg = self.alloc_temp(span)?;
                    let callee_reg = self.alloc_temp(span)?;
                    self.emit_load_local(obj_reg, receiver_slot);
                    self.emit_load_local(key_reg, key_slot);
                    self.emit(Instruction::abc(
                        OpCode::GetElem,
                        callee_reg,
                        obj_reg,
                        key_reg,
                    ));
                    self.emit_store_local(callee_slot, callee_reg);
                    self.next_reg = saved;
                }
                SpillTask::CalleeCheck { state } => {
                    let (optional, slot, span) = match &states[state] {
                        PendingNode::Call(call) => (call.optional, call.callee_slot, call.span),
                        PendingNode::New(_) => (false, 0, Span::DUMMY),
                    };
                    if optional {
                        let jump = self.emit_spill_nullish_jump(slot, span)?;
                        if let PendingNode::Call(call) = &mut states[state] {
                            call.call_opt = Some(jump);
                        }
                    }
                }
                SpillTask::FinishCall { state } => {
                    debug_assert_eq!(state + 1, states.len());
                    let Some(PendingNode::Call(call)) = states.pop() else {
                        unreachable!("spill call state stack mismatch");
                    };
                    self.finish_spilled_call(call)?;
                }
                SpillTask::FinishNew { state } => {
                    debug_assert_eq!(state + 1, states.len());
                    let Some(PendingNode::New(new_state)) = states.pop() else {
                        unreachable!("spill new state stack mismatch");
                    };
                    self.finish_spilled_new(new_state)?;
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_spilled_call_iter(
        &mut self,
        callee: ExprId,
        args: &[CallArg],
        optional: bool,
        target: SpillTarget,
        span: Span,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let mut states = Vec::new();
        let mut tasks = Vec::new();
        self.push_spilled_call_node(
            callee,
            args,
            optional,
            target,
            span,
            arena,
            &mut states,
            &mut tasks,
        )?;
        self.run_spilled_tasks(&mut states, &mut tasks, arena, builder)
    }

    fn compile_spilled_new_iter(
        &mut self,
        callee: ExprId,
        args: &[CallArg],
        target: SpillTarget,
        span: Span,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let mut states = Vec::new();
        let mut tasks = Vec::new();
        self.push_spilled_new_node(callee, args, target, span, &mut states, &mut tasks)?;
        self.run_spilled_tasks(&mut states, &mut tasks, arena, builder)
    }

    fn finish_spilled_call(&mut self, call: PendingCall) -> Result<(), CompileError> {
        let PendingCall {
            dst,
            saved_next,
            saved_spill,
            span,
            is_method,
            use_array,
            args_len,
            receiver_slot,
            callee_slot,
            args_base_slot,
            args_arr_slot,
            opt_jmp,
            call_opt,
            eval_site,
            ..
        } = call;
        self.next_reg = saved_next;
        let (dst_reg, spill_store) = match dst {
            SpillTarget::Reg(reg) => {
                if reg >= self.next_reg {
                    let next = (u16::from(reg) + 1).min(u16::from(u8::MAX)) as u8;
                    if next > self.next_reg {
                        self.next_reg = next;
                        if self.next_reg > self.max_regs {
                            self.max_regs = self.next_reg;
                        }
                    }
                }
                (reg, None)
            }
            SpillTarget::Spill(slot) => (self.alloc_temp(span)?, Some(slot)),
        };
        let block_needed = if is_method {
            args_len + 2
        } else {
            args_len + 1
        };
        if !use_array && self.next_reg as usize + block_needed <= 255 {
            let base = self.alloc_temp_block(block_needed as u8, span)?;
            if is_method {
                self.emit_load_local(base, receiver_slot);
                self.emit_load_local(base + 1, callee_slot);
                for i in 0..args_len {
                    self.emit_load_local(base + 2 + i as u8, args_base_slot + i as u16);
                }
                self.emit_call_instruction(
                    OpCode::CallMethod,
                    OpCode::CallEvalMethod,
                    dst_reg,
                    base + 1,
                    args_len as u8,
                    eval_site,
                );
            } else {
                self.emit_load_local(base, callee_slot);
                for i in 0..args_len {
                    self.emit_load_local(base + 1 + i as u8, args_base_slot + i as u16);
                }
                self.emit_call_instruction(
                    OpCode::Call,
                    OpCode::CallEval,
                    dst_reg,
                    base,
                    args_len as u8,
                    eval_site,
                );
            }
        } else {
            let low_needed = if is_method { 3 } else { 2 };
            if self.next_reg as usize + low_needed > 255 {
                return Err(CompileError {
                    message: "expression exceeded 255 register limit".into(),
                    span,
                });
            }
            let base = self.alloc_temp_block(low_needed as u8, span)?;
            if is_method {
                let arr_reg = base + 2;
                if use_array {
                    self.emit_load_local(arr_reg, args_arr_slot);
                } else {
                    self.emit(Instruction::abc(OpCode::NewArray, arr_reg, 0, 0));
                    for i in 0..args_len {
                        self.emit_load_local(base + 1, args_base_slot + i as u16);
                        self.emit(Instruction::abc(OpCode::SpreadPush, arr_reg, base + 1, 1));
                    }
                }
                self.emit_load_local(base, receiver_slot);
                self.emit_load_local(base + 1, callee_slot);
                self.emit_call_instruction(
                    OpCode::CallMethodSpread,
                    OpCode::CallEvalMethodSpread,
                    dst_reg,
                    base + 1,
                    arr_reg,
                    eval_site,
                );
            } else {
                let arr_reg = base + 1;
                if use_array {
                    self.emit_load_local(arr_reg, args_arr_slot);
                } else {
                    self.emit(Instruction::abc(OpCode::NewArray, arr_reg, 0, 0));
                    for i in 0..args_len {
                        self.emit_load_local(base, args_base_slot + i as u16);
                        self.emit(Instruction::abc(OpCode::SpreadPush, arr_reg, base, 1));
                    }
                }
                self.emit_load_local(base, callee_slot);
                self.emit_call_instruction(
                    OpCode::CallSpread,
                    OpCode::CallEvalSpread,
                    dst_reg,
                    base,
                    arr_reg,
                    eval_site,
                );
            }
        }
        if opt_jmp.is_some() || call_opt.is_some() {
            let skip_end = self.emit_jump(OpCode::Jump, 0);
            let null_pc = self.code.len();
            if let Some(jump) = opt_jmp {
                self.patch_jump(jump, null_pc, span)?;
            }
            if let Some(jump) = call_opt {
                self.patch_jump(jump, null_pc, span)?;
            }
            self.emit(Instruction::abx(OpCode::LoadUndefined, dst_reg, 0));
            let end = self.code.len();
            self.patch_jump(skip_end, end, span)?;
        }
        if let Some(slot) = spill_store {
            self.emit_store_local(slot, dst_reg);
        }
        self.next_spill_slot = saved_spill;
        self.next_reg = saved_next;
        Ok(())
    }

    fn finish_spilled_new(&mut self, new_state: PendingNew) -> Result<(), CompileError> {
        let PendingNew {
            dst,
            saved_next,
            saved_spill,
            span,
            use_array,
            args_len,
            callee_slot,
            args_base_slot,
            args_arr_slot,
            ..
        } = new_state;
        self.next_reg = saved_next;
        let (dst_reg, spill_store) = match dst {
            SpillTarget::Reg(reg) => {
                if reg >= self.next_reg {
                    let next = (u16::from(reg) + 1).min(u16::from(u8::MAX)) as u8;
                    if next > self.next_reg {
                        self.next_reg = next;
                        if self.next_reg > self.max_regs {
                            self.max_regs = self.next_reg;
                        }
                    }
                }
                (reg, None)
            }
            SpillTarget::Spill(slot) => (self.alloc_temp(span)?, Some(slot)),
        };
        let block_needed = args_len + 1;
        if !use_array && self.next_reg as usize + block_needed <= 255 {
            let base = self.alloc_temp_block(block_needed as u8, span)?;
            self.emit_load_local(base, callee_slot);
            for i in 0..args_len {
                self.emit_load_local(base + 1 + i as u8, args_base_slot + i as u16);
            }
            self.emit(Instruction::abc(
                OpCode::Construct,
                dst_reg,
                base,
                args_len as u8,
            ));
        } else {
            if self.next_reg as usize + 2 > 255 {
                return Err(CompileError {
                    message: "expression exceeded 255 register limit".into(),
                    span,
                });
            }
            let base = self.alloc_temp_block(2, span)?;
            let arr_reg = base + 1;
            if use_array {
                self.emit_load_local(arr_reg, args_arr_slot);
            } else {
                self.emit(Instruction::abc(OpCode::NewArray, arr_reg, 0, 0));
                for i in 0..args_len {
                    self.emit_load_local(base, args_base_slot + i as u16);
                    self.emit(Instruction::abc(OpCode::SpreadPush, arr_reg, base, 1));
                }
            }
            self.emit_load_local(base, callee_slot);
            self.emit(Instruction::abc(
                OpCode::ConstructSpread,
                dst_reg,
                base,
                arr_reg,
            ));
        }
        if let Some(slot) = spill_store {
            self.emit_store_local(slot, dst_reg);
        }
        self.next_spill_slot = saved_spill;
        self.next_reg = saved_next;
        Ok(())
    }

    fn compile_stmt(
        &mut self,
        stmt_id: StmtId,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
        is_script: bool,
    ) -> Result<(), CompileError> {
        let span = arena.stmt(stmt_id).span;
        self.enter_compile_depth(span)?;
        let result = self.compile_stmt_inner(stmt_id, arena, builder, is_script);
        self.depth -= 1;
        result
    }

    fn compile_stmt_inner(
        &mut self,
        stmt_id: StmtId,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
        is_script: bool,
    ) -> Result<(), CompileError> {
        let stmt = arena.stmt(stmt_id);
        match &stmt.kind {
            StmtKind::Empty
            | StmtKind::FunctionDecl(_)
            | StmtKind::Import { .. }
            | StmtKind::ExportNamed { .. }
            | StmtKind::ExportAll { .. }
            | StmtKind::ExportDefault(_)
            | StmtKind::ExportDefaultDecl(_) => Ok(()),
            StmtKind::ClassDecl(data) => {
                let name = data.name.expect("class decl must have name");
                if is_script && !self.is_eval && self.scope_depth == 0 {
                    let tmp = self.alloc_temp(data.span)?;
                    self.compile_class(data, tmp, arena, builder)?;
                    let c = self.add_const(Constant::Atom(name), data.span)?;
                    self.emit(Instruction::abx(OpCode::InitGlobalLexical, tmp, c));
                    self.next_reg = tmp;
                } else {
                    let (slot, is_cell) = {
                        let info = self
                            .lookup_local_in_self(name)
                            .expect("class decl must be hoisted");
                        (info.1, info.3)
                    };
                    if is_cell {
                        let saved = self.next_reg;
                        let tmp = self.alloc_temp(data.span)?;
                        self.compile_class(data, tmp, arena, builder)?;
                        self.emit_set_cell_slot(slot, tmp, false, data.span)?;
                        self.next_reg = saved;
                    } else if let Ok(reg) = u8::try_from(slot) {
                        self.compile_class(data, reg, arena, builder)?;
                    } else {
                        let saved = self.next_reg;
                        let tmp = self.alloc_temp(data.span)?;
                        self.compile_class(data, tmp, arena, builder)?;
                        self.emit_store_local(slot, tmp);
                        self.next_reg = saved;
                    }
                }
                Ok(())
            }
            StmtKind::Block(stmts) => {
                self.begin_scope();
                self.hoist_lexical_only(stmts, arena, builder)?;
                for &s in stmts {
                    self.compile_stmt(s, arena, builder, false)?;
                }
                self.end_scope();
                Ok(())
            }
            StmtKind::VarDecl { kind, decls } => {
                let saved = self.next_reg;
                let tmp = self.alloc_temp(stmt.span)?;
                for d in decls {
                    if d.init.is_none() && *kind == VarKind::Var {
                        continue;
                    }
                    if let Some(init) = d.init {
                        self.compile_expr(init, tmp, arena, builder)?;
                        if let BindingPattern::Ident(name) = &d.pattern {
                            if is_anonymous_function_definition(arena, init) {
                                self.emit_set_function_name(tmp, *name, d.span)?;
                            }
                        }
                    } else {
                        self.emit(Instruction::abx(OpCode::LoadUndefined, tmp, 0));
                    }
                    self.bind_pattern(
                        &d.pattern,
                        tmp,
                        Some(*kind),
                        is_script && !self.is_eval,
                        d.span,
                        arena,
                        builder,
                    )?;
                }
                self.next_reg = saved;
                Ok(())
            }
            StmtKind::ExprStmt(expr_id) => {
                let saved = self.next_reg;
                let dst = if self.is_script {
                    match self.last_script_value_reg {
                        Some(r) => r,
                        None => self.alloc_temp(stmt.span)?,
                    }
                } else {
                    self.alloc_temp(stmt.span)?
                };
                self.compile_expr(*expr_id, dst, arena, builder)?;
                self.next_reg = saved;
                Ok(())
            }
            StmtKind::If {
                test,
                consequent,
                alternate,
            } => {
                let saved = self.next_reg;
                let cond_reg = self.alloc_temp(stmt.span)?;
                self.compile_expr(*test, cond_reg, arena, builder)?;
                let jmp_else = self.emit_jump(OpCode::JumpIfFalse, cond_reg);
                self.next_reg = saved;

                self.compile_stmt(*consequent, arena, builder, is_script)?;
                if let Some(alt) = alternate {
                    let jmp_end = self.emit_jump(OpCode::Jump, 0);
                    let else_pc = self.code.len();
                    self.patch_jump(jmp_else, else_pc, stmt.span)?;
                    self.compile_stmt(*alt, arena, builder, is_script)?;
                    let end_pc = self.code.len();
                    self.patch_jump(jmp_end, end_pc, stmt.span)?;
                } else {
                    let end_pc = self.code.len();
                    self.patch_jump(jmp_else, end_pc, stmt.span)?;
                }
                Ok(())
            }
            StmtKind::While { test, body } => {
                let labels = std::mem::take(&mut self.pending_labels);
                let loop_start = self.code.len();
                self.loops.push(LoopCtx {
                    labels,
                    scope_depth: self.scope_depth,
                    is_loop: true,
                    allow_unlabeled_break: true,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                    iterator_close: None,
                });

                let saved = self.next_reg;
                let cond_reg = self.alloc_temp(stmt.span)?;
                self.compile_expr(*test, cond_reg, arena, builder)?;
                let exit_jmp = self.emit_jump(OpCode::JumpIfFalse, cond_reg);
                self.next_reg = saved;

                self.compile_stmt(*body, arena, builder, is_script)?;
                let back_jmp = self.emit_jump(OpCode::Jump, 0);
                self.patch_jump(back_jmp, loop_start, stmt.span)?;

                let loop_end = self.code.len();
                self.patch_jump(exit_jmp, loop_end, stmt.span)?;
                let loop_ctx = self.loops.pop().unwrap();
                for j in loop_ctx.break_jumps {
                    self.patch_jump(j, loop_end, stmt.span)?;
                }
                for j in loop_ctx.continue_jumps {
                    self.patch_jump(j, loop_start, stmt.span)?;
                }
                Ok(())
            }
            StmtKind::DoWhile { body, test } => {
                let labels = std::mem::take(&mut self.pending_labels);
                let loop_start = self.code.len();
                self.loops.push(LoopCtx {
                    labels,
                    scope_depth: self.scope_depth,
                    is_loop: true,
                    allow_unlabeled_break: true,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                    iterator_close: None,
                });

                self.compile_stmt(*body, arena, builder, is_script)?;
                let cond_pc = self.code.len();
                let saved = self.next_reg;
                let cond_reg = self.alloc_temp(stmt.span)?;
                self.compile_expr(*test, cond_reg, arena, builder)?;
                let back_jmp = self.emit_jump(OpCode::JumpIfTrue, cond_reg);
                self.patch_jump(back_jmp, loop_start, stmt.span)?;
                self.next_reg = saved;

                let loop_end = self.code.len();
                let loop_ctx = self.loops.pop().unwrap();
                for j in loop_ctx.break_jumps {
                    self.patch_jump(j, loop_end, stmt.span)?;
                }
                for j in loop_ctx.continue_jumps {
                    self.patch_jump(j, cond_pc, stmt.span)?;
                }
                Ok(())
            }
            StmtKind::With { object, body } => {
                let saved = self.next_reg;
                let obj_reg = self.alloc_temp(stmt.span)?;
                self.compile_expr(*object, obj_reg, arena, builder)?;
                self.emit(Instruction::abx(OpCode::ToObject, obj_reg, 0));
                if self.is_script {
                    if let Some(reg) = self.last_script_value_reg {
                        self.emit(Instruction::abx(OpCode::LoadUndefined, reg, 0));
                    }
                }
                self.begin_scope();
                let slot = self.alloc_local_slot(stmt.span)?;
                self.push_local(Local {
                    name: AtomId::EMPTY,
                    slot,
                    scope_depth: self.scope_depth,
                    is_const: false,
                    is_function_name: false,
                    is_lexical: false,
                    is_param: false,
                    with_level: self.with_scopes.len(),
                    is_captured: false,
                    is_cell: false,
                });
                self.emit_store_local(slot, obj_reg);
                self.with_scopes.push(WithScope {
                    source: WithSource::Local(slot),
                    callable: true,
                });
                let result = self.compile_stmt(*body, arena, builder, is_script);
                self.with_scopes.pop();
                self.end_scope();
                self.next_reg = saved;
                result
            }
            StmtKind::For {
                init,
                test,
                update,
                body,
            } => {
                self.begin_scope();
                let mut let_loop_vars: Vec<(AtomId, u16, bool)> = Vec::new();
                if let Some(init_stmt_id) = init {
                    let init_stmt = arena.stmt(*init_stmt_id);
                    if let StmtKind::VarDecl {
                        kind: VarKind::Let | VarKind::Const,
                        decls,
                    } = &init_stmt.kind
                    {
                        let is_const = *kind_of_var(*init_stmt_id, arena) == VarKind::Const;
                        let mut all_names = Vec::new();
                        for d in decls {
                            collect_pattern_idents(&d.pattern, &mut all_names);
                        }
                        for name in all_names {
                            let slot = self.declare_lexical_in_current_scope(
                                name,
                                is_const,
                                init_stmt.span,
                            )?;
                            let_loop_vars.push((name, slot, is_const));
                        }
                        for d in decls {
                            let saved = self.next_reg;
                            let tmp = self.alloc_temp(d.span)?;
                            if let Some(init_expr) = d.init {
                                self.compile_expr(init_expr, tmp, arena, builder)?;
                                if let BindingPattern::Ident(name) = &d.pattern {
                                    if is_anonymous_function_definition(arena, init_expr) {
                                        self.emit_set_function_name(tmp, *name, d.span)?;
                                    }
                                }
                            } else {
                                self.emit(Instruction::abx(OpCode::LoadUndefined, tmp, 0));
                            }
                            match &d.pattern {
                                BindingPattern::Ident(name) => {
                                    let slot = self
                                        .lookup_local_in_self(*name)
                                        .expect("loop binding must be declared")
                                        .1;
                                    self.emit_init_binding_slot(slot, tmp, d.span)?;
                                }
                                _ => {
                                    self.bind_pattern(
                                        &d.pattern,
                                        tmp,
                                        Some(if is_const {
                                            VarKind::Const
                                        } else {
                                            VarKind::Let
                                        }),
                                        false,
                                        d.span,
                                        arena,
                                        builder,
                                    )?;
                                }
                            }
                            self.next_reg = saved;
                        }
                    } else {
                        self.compile_stmt(*init_stmt_id, arena, builder, false)?;
                    }
                }

                // Per-iteration lexical environment: copy the initial loop
                // bindings into fresh slots used by test/body/update. Before
                // each update, open upvalues are closed so closures created in
                // the test/body freeze at the current iteration's values while
                // the update mutates the next iteration's bindings.
                let has_per_iter = !let_loop_vars.is_empty();
                let loop_depth = self.scope_depth;
                let mut first_inner_slot: Option<u16> = None;
                if has_per_iter {
                    self.begin_scope();
                    for &(name, outer_slot, is_const) in &let_loop_vars {
                        let inner_slot =
                            self.declare_lexical_in_current_scope(name, is_const, stmt.span)?;
                        if first_inner_slot.is_none() {
                            first_inner_slot = Some(inner_slot);
                        }
                        let saved = self.next_reg;
                        let tmp = self.alloc_temp(stmt.span)?;
                        self.emit_load_local(tmp, outer_slot);
                        self.emit_init_binding_slot(inner_slot, tmp, stmt.span)?;
                        self.next_reg = saved;
                    }
                }

                let labels = std::mem::take(&mut self.pending_labels);
                let cond_pc = self.code.len();
                self.loops.push(LoopCtx {
                    labels,
                    scope_depth: loop_depth,
                    is_loop: true,
                    allow_unlabeled_break: true,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                    iterator_close: None,
                });

                let exit_jmp = if let Some(test_expr) = test {
                    let saved = self.next_reg;
                    let cond_reg = self.alloc_temp(stmt.span)?;
                    self.compile_expr(*test_expr, cond_reg, arena, builder)?;
                    let jmp = self.emit_jump(OpCode::JumpIfFalse, cond_reg);
                    self.next_reg = saved;
                    Some(jmp)
                } else {
                    None
                };

                self.compile_stmt(*body, arena, builder, false)?;

                let continue_pc = self.code.len();
                if let Some(slot) = first_inner_slot {
                    self.emit(Instruction::abx(OpCode::CloseUpvalues, 0, slot));
                }

                if let Some(update_expr) = update {
                    let saved = self.next_reg;
                    let tmp = self.alloc_temp(stmt.span)?;
                    self.compile_expr(*update_expr, tmp, arena, builder)?;
                    self.next_reg = saved;
                }

                let back_jmp = self.emit_jump(OpCode::Jump, 0);
                self.patch_jump(back_jmp, cond_pc, stmt.span)?;

                let loop_end = self.code.len();
                if let Some(jmp) = exit_jmp {
                    self.patch_jump(jmp, loop_end, stmt.span)?;
                }
                let loop_ctx = self.loops.pop().unwrap();
                for j in loop_ctx.break_jumps {
                    self.patch_jump(j, loop_end, stmt.span)?;
                }
                for j in loop_ctx.continue_jumps {
                    self.patch_jump(j, continue_pc, stmt.span)?;
                }
                if has_per_iter {
                    self.end_scope();
                }
                self.end_scope();
                Ok(())
            }
            StmtKind::ForIn {
                var_kind,
                target,
                object,
                body,
            } => {
                self.begin_scope();
                let saved = self.next_reg;
                let keys_reg = self.alloc_temp(stmt.span)?;
                let idx_reg = self.alloc_temp(stmt.span)?;
                let len_reg = self.alloc_temp(stmt.span)?;
                let cond_reg = self.alloc_temp(stmt.span)?;
                let obj_reg = self.alloc_temp(stmt.span)?;
                self.compile_expr(*object, obj_reg, arena, builder)?;
                self.emit(Instruction::abc(OpCode::ForInKeys, keys_reg, obj_reg, 0));
                self.emit(Instruction::asbx(OpCode::LoadSmi, idx_reg, 0));
                let len_atom = self.add_const(Constant::Atom(AtomId::LENGTH), stmt.span)?;
                let len_ic = self.alloc_ic_slot(stmt.span)?;
                self.emit(Instruction::abc(OpCode::GetProp, len_reg, keys_reg, 0));
                self.emit(Instruction::prop_extra(len_atom, len_ic));
                self.next_reg = obj_reg;

                let labels = std::mem::take(&mut self.pending_labels);
                let loop_start = self.code.len();
                self.loops.push(LoopCtx {
                    labels,
                    scope_depth: self.scope_depth,
                    is_loop: true,
                    allow_unlabeled_break: true,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                    iterator_close: None,
                });

                self.emit(Instruction::abc(OpCode::Lt, cond_reg, idx_reg, len_reg));
                let exit_jmp = self.emit_jump(OpCode::JumpIfFalse, cond_reg);

                let key_val_reg = self.alloc_temp(stmt.span)?;
                self.emit(Instruction::abc(
                    OpCode::GetElem,
                    key_val_reg,
                    keys_reg,
                    idx_reg,
                ));
                self.begin_scope();
                if matches!(var_kind, Some(VarKind::Let | VarKind::Const)) {
                    let mut names = Vec::new();
                    collect_pattern_idents(target, &mut names);
                    let is_const = *var_kind == Some(VarKind::Const);
                    for name in names {
                        self.declare_lexical_in_current_scope(name, is_const, stmt.span)?;
                    }
                }
                self.bind_pattern(
                    target,
                    key_val_reg,
                    *var_kind,
                    false,
                    stmt.span,
                    arena,
                    builder,
                )?;

                self.compile_stmt(*body, arena, builder, false)?;
                self.end_scope();

                let continue_pc = self.code.len();
                let one_reg = self.alloc_temp(stmt.span)?;
                self.emit(Instruction::asbx(OpCode::LoadSmi, one_reg, 1));
                self.emit(Instruction::abc(OpCode::Add, idx_reg, idx_reg, one_reg));
                self.next_reg = one_reg;
                let back_jmp = self.emit_jump(OpCode::Jump, 0);
                self.patch_jump(back_jmp, loop_start, stmt.span)?;

                let loop_end = self.code.len();
                self.patch_jump(exit_jmp, loop_end, stmt.span)?;
                let loop_ctx = self.loops.pop().unwrap();
                for j in loop_ctx.break_jumps {
                    self.patch_jump(j, loop_end, stmt.span)?;
                }
                for j in loop_ctx.continue_jumps {
                    self.patch_jump(j, continue_pc, stmt.span)?;
                }
                self.end_scope();
                self.next_reg = saved;
                Ok(())
            }
            StmtKind::ForOf {
                var_kind,
                target,
                iterable,
                body,
                is_await,
            } => {
                self.begin_scope();
                let saved = self.next_reg;
                let iter_reg = self.alloc_temp(stmt.span)?;
                let val_reg = self.alloc_temp(stmt.span)?;
                let done_reg = self.alloc_temp(stmt.span)?;
                let awaited_reg = if *is_await {
                    Some(self.alloc_temp(stmt.span)?)
                } else {
                    None
                };
                let tmp_reg = if *is_await {
                    Some(self.alloc_temp(stmt.span)?)
                } else {
                    None
                };
                let obj_reg = self.alloc_temp(stmt.span)?;
                let closed_reg = self.alloc_temp(stmt.span)?;
                let exc_reg = self.alloc_temp(stmt.span)?;
                self.compile_expr(*iterable, obj_reg, arena, builder)?;
                let get_iter_op = if *is_await {
                    OpCode::GetAsyncIterator
                } else {
                    OpCode::GetIterator
                };
                self.emit(Instruction::abc(get_iter_op, iter_reg, obj_reg, 0));
                self.emit(Instruction::abx(OpCode::LoadBool, closed_reg, 0));
                let close_info = IterCloseInfo {
                    iter_reg,
                    closed_reg,
                    is_async: *is_await,
                };

                let labels = std::mem::take(&mut self.pending_labels);
                let loop_start = self.code.len();
                self.loops.push(LoopCtx {
                    labels,
                    scope_depth: self.scope_depth,
                    is_loop: true,
                    allow_unlabeled_break: true,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                    iterator_close: Some(close_info),
                });

                let exit_jmp;
                if *is_await {
                    let awaited_reg = awaited_reg.unwrap();
                    let tmp_reg = tmp_reg.unwrap();
                    let done_const = self.add_const(Constant::Atom(AtomId::DONE), stmt.span)?;
                    let done_ic = self.alloc_ic_slot(stmt.span)?;
                    let value_const = self.add_const(Constant::Atom(AtomId::VALUE), stmt.span)?;
                    let value_ic = self.alloc_ic_slot(stmt.span)?;
                    self.emit(Instruction::abc(
                        OpCode::CallIteratorNext,
                        tmp_reg,
                        iter_reg,
                        0,
                    ));
                    self.emit(Instruction::abc(OpCode::Await, awaited_reg, tmp_reg, 0));
                    self.emit(Instruction::abc(OpCode::RequireObject, awaited_reg, 0, 0));
                    self.emit(Instruction::abc(OpCode::GetProp, done_reg, awaited_reg, 0));
                    self.emit(Instruction::prop_extra(done_const, done_ic));
                    exit_jmp = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                    self.emit(Instruction::abc(OpCode::GetProp, val_reg, awaited_reg, 0));
                    self.emit(Instruction::prop_extra(value_const, value_ic));
                } else {
                    self.emit(Instruction::abc(
                        OpCode::IteratorNext,
                        val_reg,
                        done_reg,
                        iter_reg,
                    ));
                    exit_jmp = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                }

                let scope_close_reg = if self.next_spill_slot > 256 {
                    self.next_spill_slot
                } else {
                    u16::from(self.next_reg)
                };
                let try_start = self.code.len() as u32;
                let handler_index = self.exception_handlers.len();
                self.exception_handlers.push(ExceptionHandler {
                    try_start,
                    try_end: try_start,
                    handler_pc: 0,
                    exception_reg: exc_reg,
                    scope_close_reg,
                    is_finally: true,
                    runs_on_return: false,
                });
                self.begin_scope();
                if matches!(var_kind, Some(VarKind::Let | VarKind::Const)) {
                    let mut names = Vec::new();
                    collect_pattern_idents(target, &mut names);
                    let is_const = *var_kind == Some(VarKind::Const);
                    for name in names {
                        self.declare_lexical_in_current_scope(name, is_const, stmt.span)?;
                    }
                }
                self.bind_pattern(target, val_reg, *var_kind, false, stmt.span, arena, builder)?;
                self.compile_stmt(*body, arena, builder, false)?;
                self.end_scope();
                let try_end = self.code.len() as u32;

                let back_jmp = self.emit_jump(OpCode::Jump, 0);
                self.patch_jump(back_jmp, loop_start, stmt.span)?;

                let loop_end = self.code.len();
                self.patch_jump(exit_jmp, loop_end, stmt.span)?;
                let loop_ctx = self.loops.pop().unwrap();
                for j in loop_ctx.break_jumps {
                    self.patch_jump(j, loop_end, stmt.span)?;
                }
                for j in loop_ctx.continue_jumps {
                    self.patch_jump(j, loop_start, stmt.span)?;
                }
                let jmp_after_handler = self.emit_jump(OpCode::Jump, 0);
                let handler_pc = self.code.len() as u32;
                let skip_close = self.emit_jump(OpCode::JumpIfTrue, closed_reg);
                self.emit(Instruction::abx(OpCode::LoadBool, closed_reg, 1));
                self.emit_iterator_close(close_info, true, stmt.span)?;
                let rethrow_pc = self.code.len();
                self.patch_jump(skip_close, rethrow_pc, stmt.span)?;
                self.emit(Instruction::abx(OpCode::Throw, exc_reg, 0));
                let after_handler = self.code.len();
                self.patch_jump(jmp_after_handler, after_handler, stmt.span)?;
                self.exception_handlers[handler_index].try_end = try_end;
                self.exception_handlers[handler_index].handler_pc = handler_pc;
                self.end_scope();
                self.next_reg = saved;
                Ok(())
            }
            StmtKind::Switch {
                discriminant,
                cases,
            } => {
                let saved = self.next_reg;
                let disc_reg = self.alloc_temp(stmt.span)?;
                self.compile_expr(*discriminant, disc_reg, arena, builder)?;
                self.begin_scope();
                // The case block is a single lexical scope: instantiate all
                // `let`/`const`/`class`/function declarations in every case
                // body before compiling any case test or statement.
                let mut case_stmts = Vec::new();
                for case in cases {
                    case_stmts.extend(case.body.iter().copied());
                }
                self.hoist_lexical_only(&case_stmts, arena, builder)?;
                let cmp_reg = self.alloc_temp(stmt.span)?;
                let test_reg = self.alloc_temp(stmt.span)?;

                let mut case_jumps: Vec<(usize, usize)> = Vec::new();
                let mut default_idx: Option<usize> = None;
                for (i, case) in cases.iter().enumerate() {
                    if let Some(test_expr) = case.test {
                        self.compile_expr(test_expr, test_reg, arena, builder)?;
                        self.emit(Instruction::abc(
                            OpCode::StrictEq,
                            cmp_reg,
                            disc_reg,
                            test_reg,
                        ));
                        let j = self.emit_jump(OpCode::JumpIfTrue, cmp_reg);
                        case_jumps.push((i, j));
                    } else {
                        default_idx = Some(i);
                    }
                }
                let default_jump = self.emit_jump(OpCode::Jump, 0);

                let labels = std::mem::take(&mut self.pending_labels);
                self.loops.push(LoopCtx {
                    labels,
                    scope_depth: self.scope_depth,
                    is_loop: false,
                    allow_unlabeled_break: true,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                    iterator_close: None,
                });

                let mut case_pcs = Vec::with_capacity(cases.len());
                for case in cases {
                    case_pcs.push(self.code.len());
                    for &s in &case.body {
                        self.compile_stmt(s, arena, builder, false)?;
                    }
                }
                let end_pc = self.code.len();
                for (idx, jmp) in case_jumps {
                    self.patch_jump(jmp, case_pcs[idx], stmt.span)?;
                }
                if let Some(di) = default_idx {
                    self.patch_jump(default_jump, case_pcs[di], stmt.span)?;
                } else {
                    self.patch_jump(default_jump, end_pc, stmt.span)?;
                }
                let sw_ctx = self.loops.pop().unwrap();
                for j in sw_ctx.break_jumps {
                    self.patch_jump(j, end_pc, stmt.span)?;
                }
                self.end_scope();
                self.next_reg = saved;
                Ok(())
            }
            StmtKind::Throw(expr_id) => {
                let saved = self.next_reg;
                let reg = self.alloc_temp(stmt.span)?;
                self.compile_expr(*expr_id, reg, arena, builder)?;
                self.emit(Instruction::abx(OpCode::Throw, reg, 0));
                self.next_reg = saved;
                Ok(())
            }
            StmtKind::Try {
                block,
                catch_param,
                catch_body,
                finally_body,
            } => {
                let scope_close_reg = if self.next_spill_slot > 256 {
                    self.next_spill_slot
                } else {
                    u16::from(self.next_reg)
                };
                let loop_len = self.loops.len();
                if let Some(fb) = finally_body {
                    self.finally_stack.push(FinallyCtx {
                        stmt: *fb,
                        loop_level: loop_len,
                        with_scopes: self.with_scopes.clone(),
                    });
                }

                let try_start = self.code.len() as u32;
                self.compile_stmt(*block, arena, builder, false)?;
                let try_end = self.code.len() as u32;

                if finally_body.is_some() {
                    self.finally_stack.pop();
                }

                let jmp_after_try = self.emit_jump(OpCode::Jump, 0);

                let mut catch_end_jump = None;
                let mut catch_eh_range = None;
                if let Some(cb) = catch_body {
                    let catch_pc = self.code.len();
                    let catch_saved_reg = self.next_reg;
                    let exc_reg = self.alloc_temp(stmt.span)?;
                    self.exception_handlers.push(ExceptionHandler {
                        try_start,
                        try_end,
                        handler_pc: catch_pc as u32,
                        exception_reg: exc_reg,
                        scope_close_reg,
                        is_finally: false,
                        runs_on_return: false,
                    });

                    let catch_try_start = self.code.len() as u32;
                    if let Some(fb) = finally_body {
                        self.finally_stack.push(FinallyCtx {
                            stmt: *fb,
                            loop_level: loop_len,
                            with_scopes: self.with_scopes.clone(),
                        });
                    }
                    self.begin_scope();
                    if let Some(param) = catch_param {
                        let p_slot =
                            self.declare_lexical_in_current_scope(*param, false, stmt.span)?;
                        self.emit_store_local(p_slot, exc_reg);
                    }
                    self.compile_stmt(*cb, arena, builder, false)?;
                    self.end_scope();
                    if finally_body.is_some() {
                        self.finally_stack.pop();
                    }
                    let catch_try_end = self.code.len() as u32;
                    catch_eh_range = Some((catch_try_start, catch_try_end));
                    catch_end_jump = Some(self.emit_jump(OpCode::Jump, 0));
                    self.next_reg = catch_saved_reg;
                }

                if let Some(fb) = finally_body {
                    let rethrow_pc = self.code.len();
                    let rethrow_saved_reg = self.next_reg;
                    let rethrow_reg = self.alloc_temp(stmt.span)?;
                    if let Some((cs, ce)) = catch_eh_range {
                        self.exception_handlers.push(ExceptionHandler {
                            try_start: cs,
                            try_end: ce,
                            handler_pc: rethrow_pc as u32,
                            exception_reg: rethrow_reg,
                            scope_close_reg,
                            is_finally: true,
                            runs_on_return: false,
                        });
                        self.exception_handlers.push(ExceptionHandler {
                            try_start,
                            try_end,
                            handler_pc: rethrow_pc as u32,
                            exception_reg: rethrow_reg,
                            scope_close_reg,
                            is_finally: true,
                            runs_on_return: false,
                        });
                    } else {
                        self.exception_handlers.push(ExceptionHandler {
                            try_start,
                            try_end,
                            handler_pc: rethrow_pc as u32,
                            exception_reg: rethrow_reg,
                            scope_close_reg,
                            is_finally: true,
                            runs_on_return: false,
                        });
                    }
                    self.compile_stmt(*fb, arena, builder, false)?;
                    self.emit(Instruction::abx(OpCode::Throw, rethrow_reg, 0));
                    self.next_reg = rethrow_saved_reg;
                }

                let normal_finally_pc = self.code.len();
                self.patch_jump(jmp_after_try, normal_finally_pc, stmt.span)?;
                if let Some(j) = catch_end_jump {
                    self.patch_jump(j, normal_finally_pc, stmt.span)?;
                }
                if let Some(fb) = finally_body {
                    self.compile_stmt(*fb, arena, builder, false)?;
                }
                Ok(())
            }
            StmtKind::Return(expr_opt) => {
                let saved = self.next_reg;
                let dst = self.alloc_temp(stmt.span)?;
                if let Some(expr_id) = expr_opt {
                    self.compile_expr(*expr_id, dst, arena, builder)?;
                } else {
                    self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
                }
                self.emit_abrupt_exit(None, false, stmt.span, arena, builder, is_script)?;
                self.emit(Instruction::abx(OpCode::Return, dst, 0));
                self.next_reg = saved;
                Ok(())
            }
            StmtKind::Labeled { label, body } => {
                let inner_kind = &arena.stmt(*body).kind;
                let attaches_to_inner = matches!(
                    inner_kind,
                    StmtKind::While { .. }
                        | StmtKind::DoWhile { .. }
                        | StmtKind::For { .. }
                        | StmtKind::ForIn { .. }
                        | StmtKind::ForOf { .. }
                        | StmtKind::Switch { .. }
                        | StmtKind::Labeled { .. }
                );
                if attaches_to_inner {
                    self.pending_labels.push(*label);
                    self.compile_stmt(*body, arena, builder, is_script)?;
                } else {
                    let mut labels = std::mem::take(&mut self.pending_labels);
                    labels.push(*label);
                    self.loops.push(LoopCtx {
                        labels,
                        scope_depth: self.scope_depth,
                        is_loop: false,
                        allow_unlabeled_break: false,
                        break_jumps: Vec::new(),
                        continue_jumps: Vec::new(),
                        iterator_close: None,
                    });
                    self.compile_stmt(*body, arena, builder, is_script)?;
                    let end_pc = self.code.len();
                    let ctx = self.loops.pop().unwrap();
                    for j in ctx.break_jumps {
                        self.patch_jump(j, end_pc, stmt.span)?;
                    }
                }
                Ok(())
            }
            StmtKind::Break(label_opt) => {
                let idx_opt = if let Some(lbl) = label_opt {
                    self.loops.iter().rposition(|l| l.labels.contains(lbl))
                } else {
                    self.loops.iter().rposition(|l| l.allow_unlabeled_break)
                };
                let Some(idx) = idx_opt else {
                    return Err(CompileError {
                        message: "'break' target not found".into(),
                        span: stmt.span,
                    });
                };
                let depth = self.loops[idx].scope_depth;
                self.emit_abrupt_exit(Some(idx), true, stmt.span, arena, builder, is_script)?;
                self.emit_close_to_depth(depth);
                let jmp = self.emit_jump(OpCode::Jump, 0);
                self.loops[idx].break_jumps.push(jmp);
                Ok(())
            }
            StmtKind::Continue(label_opt) => {
                let idx_opt = if let Some(lbl) = label_opt {
                    self.loops
                        .iter()
                        .rposition(|l| l.is_loop && l.labels.contains(lbl))
                } else {
                    self.loops.iter().rposition(|l| l.is_loop)
                };
                let Some(idx) = idx_opt else {
                    return Err(CompileError {
                        message: "'continue' target not found".into(),
                        span: stmt.span,
                    });
                };
                let depth = self.loops[idx].scope_depth;
                self.emit_abrupt_exit(Some(idx), false, stmt.span, arena, builder, is_script)?;
                self.emit_close_to_depth(depth);
                let jmp = self.emit_jump(OpCode::Jump, 0);
                self.loops[idx].continue_jumps.push(jmp);
                Ok(())
            }
        }
    }

    fn compile_expr(
        &mut self,
        expr_id: ExprId,
        dst: u8,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let span = arena.expr(expr_id).span;
        self.enter_compile_depth(span)?;
        let result = self.compile_expr_inner(expr_id, dst, arena, builder);
        self.depth -= 1;
        result
    }

    fn compile_expr_inner(
        &mut self,
        expr_id: ExprId,
        dst: u8,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let expr = arena.expr(expr_id);
        let span = expr.span;
        match &expr.kind {
            ExprKind::Undefined => {
                self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
            }
            ExprKind::Null => {
                self.emit(Instruction::abx(OpCode::LoadNull, dst, 0));
            }
            ExprKind::Bool(b) => {
                self.emit(Instruction::abx(OpCode::LoadBool, dst, u16::from(*b)));
            }
            ExprKind::Int(i) => {
                if let Ok(smi) = i16::try_from(*i) {
                    self.emit(Instruction::asbx(OpCode::LoadSmi, dst, smi));
                } else {
                    let c = self.add_const(Constant::Int(*i), span)?;
                    self.emit(Instruction::abx(OpCode::LoadConst, dst, c));
                }
            }
            ExprKind::Number(n) => {
                let c = self.add_const(Constant::Float(*n), span)?;
                self.emit(Instruction::abx(OpCode::LoadConst, dst, c));
            }
            ExprKind::BigInt(atom) => {
                let c = self.add_const(Constant::BigInt(*atom), span)?;
                self.emit(Instruction::abx(OpCode::LoadConst, dst, c));
            }
            ExprKind::String(atom) => {
                let c = self.add_const(Constant::Atom(*atom), span)?;
                self.emit(Instruction::abx(OpCode::LoadConst, dst, c));
            }
            ExprKind::RegExp { pattern, flags } => {
                let pc = self.add_const(Constant::Atom(*pattern), span)?;
                let fc = self.add_const(Constant::Atom(*flags), span)?;
                self.emit(Instruction::abx(OpCode::NewRegExp, dst, pc));
                self.emit(Instruction(fc as u32));
            }
            ExprKind::TemplateLiteral { quasis, exprs } => {
                let saved = self.next_reg;
                let tmp = self.alloc_temp(span)?;
                let c0 = self.add_const(Constant::Atom(quasis[0]), span)?;
                self.emit(Instruction::abx(OpCode::LoadConst, dst, c0));
                for (i, &e) in exprs.iter().enumerate() {
                    self.compile_expr(e, tmp, arena, builder)?;
                    self.emit(Instruction::abc(OpCode::ToString, tmp, tmp, 0));
                    self.emit(Instruction::abc(OpCode::Add, dst, dst, tmp));
                    let ci = self.add_const(Constant::Atom(quasis[i + 1]), span)?;
                    self.emit(Instruction::abx(OpCode::LoadConst, tmp, ci));
                    self.emit(Instruction::abc(OpCode::Add, dst, dst, tmp));
                }
                self.next_reg = saved;
            }
            ExprKind::TaggedTemplate {
                tag,
                quasis,
                raw_quasis,
                exprs,
            } => {
                let saved = self.next_reg;
                let tpl_arr = self.alloc_temp(span)?;
                let raw_arr = self.alloc_temp(span)?;
                let tmp = self.alloc_temp(span)?;
                self.emit(Instruction::abc(OpCode::NewArray, tpl_arr, 0, 0));
                for &q in quasis {
                    let c = self.add_const(Constant::Atom(q), span)?;
                    self.emit(Instruction::abx(OpCode::LoadConst, tmp, c));
                    self.emit(Instruction::abc(OpCode::SpreadPush, tpl_arr, tmp, 1));
                }
                self.emit(Instruction::abc(OpCode::NewArray, raw_arr, 0, 0));
                for &rq in raw_quasis {
                    let c = self.add_const(Constant::Atom(rq), span)?;
                    self.emit(Instruction::abx(OpCode::LoadConst, tmp, c));
                    self.emit(Instruction::abc(OpCode::SpreadPush, raw_arr, tmp, 1));
                }
                self.emit(Instruction::abc(
                    OpCode::InitTemplateObject,
                    tpl_arr,
                    raw_arr,
                    0,
                ));
                let args_arr = self.alloc_temp(span)?;
                self.emit(Instruction::abc(OpCode::NewArray, args_arr, 0, 0));
                self.emit(Instruction::abc(OpCode::SpreadPush, args_arr, tpl_arr, 1));
                for &e in exprs {
                    self.compile_expr(e, tmp, arena, builder)?;
                    self.emit(Instruction::abc(OpCode::SpreadPush, args_arr, tmp, 1));
                }
                if let ExprKind::MemberProp {
                    object,
                    property,
                    optional: false,
                } = arena.expr(*tag).kind
                {
                    let base = self.alloc_temp_block(2, span)?;
                    self.compile_expr(object, base, arena, builder)?;
                    let c = self.add_const(Constant::Atom(property), span)?;
                    let ic = self.alloc_ic_slot(span)?;
                    self.emit(Instruction::abc(OpCode::GetProp, base + 1, base, 0));
                    self.emit(Instruction::prop_extra(c, ic));
                    self.emit(Instruction::abc(
                        OpCode::CallMethodSpread,
                        dst,
                        base + 1,
                        args_arr,
                    ));
                } else if let ExprKind::Ident(atom) = arena.expr(*tag).kind {
                    let var = self.resolve_var(atom, span)?;
                    if self.with_scopes.len() > var.with_level() {
                        let base = self.alloc_temp_block(2, span)?;
                        self.emit_resolve_ident_callable(atom, &var, base, base + 1, span)?;
                        self.emit(Instruction::abc(
                            OpCode::CallMethodSpread,
                            dst,
                            base + 1,
                            args_arr,
                        ));
                    } else {
                        let callee_reg = self.alloc_temp(span)?;
                        self.compile_expr(*tag, callee_reg, arena, builder)?;
                        self.emit(Instruction::abc(
                            OpCode::CallSpread,
                            dst,
                            callee_reg,
                            args_arr,
                        ));
                    }
                } else {
                    let callee_reg = self.alloc_temp(span)?;
                    self.compile_expr(*tag, callee_reg, arena, builder)?;
                    self.emit(Instruction::abc(
                        OpCode::CallSpread,
                        dst,
                        callee_reg,
                        args_arr,
                    ));
                }
                self.next_reg = saved;
            }
            ExprKind::This | ExprKind::Super => {
                self.emit(Instruction::abx(OpCode::LoadThis, dst, 0));
            }
            ExprKind::Await(inner) => {
                let saved = self.next_reg;
                let val_reg = self.alloc_temp(span)?;
                self.compile_expr(*inner, val_reg, arena, builder)?;
                self.emit(Instruction::abc(OpCode::Await, dst, val_reg, 0));
                self.next_reg = saved;
            }
            ExprKind::Yield { arg, delegate } => {
                let saved = self.next_reg;
                if *delegate {
                    self.compile_yield_delegate(*arg, dst, arena, builder, span)?;
                } else {
                    let val_reg = self.alloc_temp(span)?;
                    if let Some(expr_id) = arg {
                        self.compile_expr(*expr_id, val_reg, arena, builder)?;
                    } else {
                        self.emit(Instruction::abx(OpCode::LoadUndefined, val_reg, 0));
                    }
                    self.emit(Instruction::abc(OpCode::Yield, dst, val_reg, 0));
                }
                self.next_reg = saved;
            }
            ExprKind::ImportCall(spec) => {
                let saved = self.next_reg;
                let spec_reg = self.alloc_temp(span)?;
                self.compile_expr(*spec, spec_reg, arena, builder)?;
                self.emit(Instruction::abc(OpCode::ImportAsync, dst, spec_reg, 0));
                self.next_reg = saved;
            }
            ExprKind::NewTarget => {
                if self.new_target_is_undefined {
                    self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
                } else {
                    self.emit(Instruction::abx(OpCode::LoadNewTarget, dst, 0));
                }
            }
            ExprKind::ImportMeta => {
                self.emit(Instruction::abx(OpCode::LoadImportMeta, dst, 0));
            }
            ExprKind::Ident(atom) => {
                let var = self.resolve_var(*atom, span)?;
                self.emit_load_var_with(dst, *atom, &var, span)?;
            }
            ExprKind::Sequence(exprs) => {
                for &e in exprs {
                    self.compile_expr(e, dst, arena, builder)?;
                }
            }
            ExprKind::Unary { op, expr: inner } => match op {
                UnaryOp::Void => {
                    self.compile_expr(*inner, dst, arena, builder)?;
                    self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
                }
                UnaryOp::Delete => match arena.expr(*inner).kind.clone() {
                    ExprKind::MemberProp {
                        object, property, ..
                    } => {
                        let saved = self.next_reg;
                        let obj_reg = self.alloc_temp(span)?;
                        self.compile_expr(object, obj_reg, arena, builder)?;
                        let c = self.add_const(Constant::Atom(property), span)?;
                        self.emit(Instruction::abx(OpCode::DeleteProp, obj_reg, c));
                        if dst != obj_reg {
                            self.emit(Instruction::abc(OpCode::Move, dst, obj_reg, 0));
                        }
                        self.next_reg = saved;
                    }
                    ExprKind::MemberElem { object, index, .. } => {
                        let saved = self.next_reg;
                        let obj_reg = self.alloc_temp(span)?;
                        let key_reg = self.alloc_temp(span)?;
                        self.compile_expr(object, obj_reg, arena, builder)?;
                        self.compile_expr(index, key_reg, arena, builder)?;
                        self.emit(Instruction::abc(OpCode::DeleteElem, dst, obj_reg, key_reg));
                        self.next_reg = saved;
                    }
                    ExprKind::Ident(atom) => {
                        self.emit_delete_ident_with(dst, atom, span)?;
                    }
                    _ => {
                        self.compile_expr(*inner, dst, arena, builder)?;
                        self.emit(Instruction::abx(OpCode::LoadBool, dst, 1));
                    }
                },
                UnaryOp::TypeOf => {
                    if let ExprKind::Ident(atom) = arena.expr(*inner).kind {
                        self.emit_typeof_ident_with(dst, atom, span)?;
                    } else {
                        self.compile_expr(*inner, dst, arena, builder)?;
                        self.emit(Instruction::abc(OpCode::TypeOf, dst, dst, 0));
                    }
                }
                _ => {
                    self.compile_expr(*inner, dst, arena, builder)?;
                    let op_code = match op {
                        UnaryOp::Neg => OpCode::Neg,
                        UnaryOp::Pos => OpCode::ToNumber,
                        UnaryOp::Not => OpCode::Not,
                        UnaryOp::BitNot => OpCode::BitNot,
                        UnaryOp::TypeOf | UnaryOp::Void | UnaryOp::Delete => unreachable!(),
                    };
                    self.emit(Instruction::abc(op_code, dst, dst, 0));
                }
            },
            ExprKind::Binary { op, left, right } => {
                // Flatten the left-associative spine so long minified chains do
                // not recurse once per operator and only use two temp registers.
                let mut chain: Vec<(BinaryOp, ExprId)> = vec![(*op, *right)];
                let mut base = *left;
                while let ExprKind::Binary {
                    op: inner_op,
                    left: inner_left,
                    right: inner_right,
                } = &arena.expr(base).kind
                {
                    chain.push((*inner_op, *inner_right));
                    base = *inner_left;
                }
                let saved = self.next_reg;
                let lhs = self.alloc_temp(span)?;
                let rhs = self.alloc_temp(span)?;
                self.compile_expr(base, lhs, arena, builder)?;
                let mut steps = chain.iter().rev().peekable();
                while let Some(&(step_op, right_id)) = steps.next() {
                    self.compile_expr(right_id, rhs, arena, builder)?;
                    let opcode = match step_op {
                        BinaryOp::Add => OpCode::Add,
                        BinaryOp::Sub => OpCode::Sub,
                        BinaryOp::Mul => OpCode::Mul,
                        BinaryOp::Div => OpCode::Div,
                        BinaryOp::Mod => OpCode::Mod,
                        BinaryOp::Pow => OpCode::Pow,
                        BinaryOp::BitAnd => OpCode::BitAnd,
                        BinaryOp::BitOr => OpCode::BitOr,
                        BinaryOp::BitXor => OpCode::BitXor,
                        BinaryOp::Shl => OpCode::Shl,
                        BinaryOp::Shr => OpCode::Shr,
                        BinaryOp::UShr => OpCode::UShr,
                        BinaryOp::Eq => OpCode::Eq,
                        BinaryOp::NotEq => OpCode::NotEq,
                        BinaryOp::StrictEq => OpCode::StrictEq,
                        BinaryOp::StrictNotEq => OpCode::StrictNotEq,
                        BinaryOp::Lt => OpCode::Lt,
                        BinaryOp::Le => OpCode::Le,
                        BinaryOp::Gt => OpCode::Gt,
                        BinaryOp::Ge => OpCode::Ge,
                        BinaryOp::In => OpCode::In,
                        BinaryOp::InstanceOf => OpCode::InstanceOf,
                    };
                    let target = if steps.peek().is_some() { lhs } else { dst };
                    self.emit(Instruction::abc(opcode, target, lhs, rhs));
                }
                self.next_reg = saved;
            }
            ExprKind::Logical { op, left, right } => {
                // Flatten the left-associative spine; each step short-circuits
                // over only its own right operand, preserving exact semantics
                // for same-op and parenthesized mixed-op chains.
                let mut chain: Vec<(LogicalOp, ExprId)> = vec![(*op, *right)];
                let mut base = *left;
                while let ExprKind::Logical {
                    op: inner_op,
                    left: inner_left,
                    right: inner_right,
                } = &arena.expr(base).kind
                {
                    chain.push((*inner_op, *inner_right));
                    base = *inner_left;
                }
                self.compile_expr(base, dst, arena, builder)?;
                for &(step_op, right_id) in chain.iter().rev() {
                    let jmp_op = match step_op {
                        LogicalOp::And => OpCode::JumpIfFalse,
                        LogicalOp::Or => OpCode::JumpIfTrue,
                        LogicalOp::Nullish => OpCode::JumpIfNotNullish,
                    };
                    let short_jmp = self.emit_jump(jmp_op, dst);
                    self.compile_expr(right_id, dst, arena, builder)?;
                    let end_pc = self.code.len();
                    self.patch_jump(short_jmp, end_pc, span)?;
                }
            }
            ExprKind::Conditional {
                test,
                consequent,
                alternate,
            } => {
                let saved = self.next_reg;
                let cond_reg = self.alloc_temp(span)?;
                self.compile_expr(*test, cond_reg, arena, builder)?;
                let jmp_alt = self.emit_jump(OpCode::JumpIfFalse, cond_reg);
                self.next_reg = saved;

                self.compile_expr(*consequent, dst, arena, builder)?;
                let jmp_end = self.emit_jump(OpCode::Jump, 0);
                let alt_pc = self.code.len();
                self.patch_jump(jmp_alt, alt_pc, span)?;
                self.compile_expr(*alternate, dst, arena, builder)?;
                let end_pc = self.code.len();
                self.patch_jump(jmp_end, end_pc, span)?;
            }
            ExprKind::Assign { op, target, value } => {
                self.compile_assign(*op, *target, *value, dst, arena, builder)?;
            }
            ExprKind::Update { op, prefix, target } => {
                self.compile_update(*op, *prefix, *target, dst, arena, builder)?;
            }
            ExprKind::Call {
                callee,
                args,
                optional,
            } => {
                let call_result = (|| -> Result<(), CompileError> {
                    let has_spread = args.iter().any(|a| matches!(a, CallArg::Spread(_)));
                    let saved = self.next_reg;
                    let nested = self.call_depth > 0;
                    let block_est = if has_spread || args.len() > 240 {
                        3
                    } else {
                        args.len() + 2
                    };
                    let is_super = matches!(arena.expr(*callee).kind, ExprKind::Super);
                    let is_super_method = matches!(
                        &arena.expr(*callee).kind,
                        ExprKind::MemberProp { object, .. }
                            if matches!(arena.expr(*object).kind, ExprKind::Super)
                    );
                    if !is_super
                        && !is_super_method
                        && (nested || self.next_reg as usize + block_est > 200)
                    {
                        self.call_depth += 1;
                        let res = self.compile_spilled_call_iter(
                            *callee,
                            args,
                            *optional,
                            SpillTarget::Reg(dst),
                            span,
                            arena,
                            builder,
                        );
                        self.call_depth -= 1;
                        res?;
                        return Ok(());
                    }
                    self.call_depth += 1;

                    // super(...) constructor call
                    if matches!(arena.expr(*callee).kind, ExprKind::Super) {
                        let args_arr = self.alloc_temp(span)?;
                        self.compile_call_args_array(args, args_arr, span, arena, builder)?;
                        self.emit(Instruction::abc(OpCode::SuperConstruct, dst, args_arr, 0));
                        if !self.pending_super_fields.is_empty() {
                            let pending = std::mem::take(&mut self.pending_super_fields);
                            let this_reg = self.alloc_temp(span)?;
                            self.emit(Instruction::abx(OpCode::LoadThis, this_reg, 0));
                            self.emit_class_fields(&pending, this_reg, arena, builder)?;
                            self.pending_super_fields = pending;
                        }
                        self.next_reg = saved;
                        self.call_depth -= 1;
                        return Ok(());
                    }

                    // super.method(...) call
                    if let ExprKind::MemberProp {
                        object, property, ..
                    } = arena.expr(*callee).kind
                    {
                        if matches!(arena.expr(object).kind, ExprKind::Super) {
                            let base = self.alloc_temp_block(2, span)?;
                            let this_reg = base;
                            let callee_reg = base + 1;
                            let key_reg = self.alloc_temp(span)?;
                            let args_arr = self.alloc_temp(span)?;
                            self.emit(Instruction::abx(OpCode::LoadThis, this_reg, 0));
                            let c = self.add_const(Constant::Atom(property), span)?;
                            self.emit(Instruction::abx(OpCode::LoadConst, key_reg, c));
                            self.emit(Instruction::abc(
                                OpCode::GetSuperProp,
                                callee_reg,
                                key_reg,
                                0,
                            ));
                            self.compile_call_args_array(args, args_arr, span, arena, builder)?;
                            self.emit(Instruction::abc(
                                OpCode::CallMethodSpread,
                                dst,
                                callee_reg,
                                args_arr,
                            ));
                            self.next_reg = saved;
                            self.call_depth -= 1;
                            return Ok(());
                        }
                    }

                    let eval_site = if !*optional
                        && matches!(arena.expr(*callee).kind, ExprKind::Ident(AtomId::EVAL))
                    {
                        Some(self.build_eval_site(span)?)
                    } else {
                        None
                    };

                    if let ExprKind::Ident(atom) = arena.expr(*callee).kind {
                        let var = self.resolve_var(atom, span)?;
                        if self.with_scopes.len() > var.with_level() {
                            self.compile_ident_call_with(
                                atom, &var, args, *optional, dst, eval_site, span, arena, builder,
                            )?;
                            self.next_reg = saved;
                            self.call_depth -= 1;
                            return Ok(());
                        }
                    }

                    if has_spread || args.len() > 240 {
                        let base = self.alloc_temp_block(2, span)?;
                        let obj_reg = base;
                        let callee_reg = base + 1;
                        let args_arr = self.alloc_temp(span)?;
                        match arena.expr(*callee).kind {
                            ExprKind::MemberProp {
                                object,
                                property,
                                optional: mem_opt,
                            } => {
                                self.compile_expr(object, obj_reg, arena, builder)?;
                                let opt_jmp = if mem_opt {
                                    Some(self.emit_jump(OpCode::JumpIfNullish, obj_reg))
                                } else {
                                    None
                                };
                                let atom_idx = self.add_const(Constant::Atom(property), span)?;
                                let ic_slot = self.alloc_ic_slot(span)?;
                                self.emit(Instruction::abc(
                                    OpCode::GetProp,
                                    callee_reg,
                                    obj_reg,
                                    0,
                                ));
                                self.emit(Instruction::prop_extra(atom_idx, ic_slot));
                                let call_opt = if *optional {
                                    Some(self.emit_jump(OpCode::JumpIfNullish, callee_reg))
                                } else {
                                    None
                                };
                                self.compile_call_args_array(args, args_arr, span, arena, builder)?;
                                self.emit(Instruction::abc(
                                    OpCode::CallMethodSpread,
                                    dst,
                                    callee_reg,
                                    args_arr,
                                ));
                                if opt_jmp.is_some() || call_opt.is_some() {
                                    let skip_end = self.emit_jump(OpCode::Jump, 0);
                                    let null_pc = self.code.len();
                                    if let Some(j) = opt_jmp {
                                        self.patch_jump(j, null_pc, span)?;
                                    }
                                    if let Some(j) = call_opt {
                                        self.patch_jump(j, null_pc, span)?;
                                    }
                                    self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
                                    let end = self.code.len();
                                    self.patch_jump(skip_end, end, span)?;
                                }
                            }
                            _ => {
                                self.compile_expr(*callee, callee_reg, arena, builder)?;
                                let call_opt = if *optional {
                                    Some(self.emit_jump(OpCode::JumpIfNullish, callee_reg))
                                } else {
                                    None
                                };
                                self.compile_call_args_array(args, args_arr, span, arena, builder)?;
                                self.emit_call_instruction(
                                    OpCode::CallSpread,
                                    OpCode::CallEvalSpread,
                                    dst,
                                    callee_reg,
                                    args_arr,
                                    eval_site,
                                );
                                if let Some(j) = call_opt {
                                    let skip_end = self.emit_jump(OpCode::Jump, 0);
                                    let null_pc = self.code.len();
                                    self.patch_jump(j, null_pc, span)?;
                                    self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
                                    let end = self.code.len();
                                    self.patch_jump(skip_end, end, span)?;
                                }
                            }
                        }
                        self.next_reg = saved;
                        self.call_depth -= 1;
                        return Ok(());
                    }

                    match arena.expr(*callee).kind {
                        ExprKind::MemberProp {
                            object,
                            property,
                            optional: mem_opt,
                        } => {
                            let base = self.alloc_temp_block((args.len() as u8) + 2, span)?;
                            let obj_reg = base;
                            let callee_reg = base + 1;
                            self.compile_expr(object, obj_reg, arena, builder)?;
                            let opt_jmp = if mem_opt {
                                Some(self.emit_jump(OpCode::JumpIfNullish, obj_reg))
                            } else {
                                None
                            };
                            let atom_idx = self.add_const(Constant::Atom(property), span)?;
                            let ic_slot = self.alloc_ic_slot(span)?;
                            self.emit(Instruction::abc(OpCode::GetProp, callee_reg, obj_reg, 0));
                            self.emit(Instruction::prop_extra(atom_idx, ic_slot));
                            let call_opt = if *optional {
                                Some(self.emit_jump(OpCode::JumpIfNullish, callee_reg))
                            } else {
                                None
                            };
                            for (i, arg) in args.iter().enumerate() {
                                if let CallArg::Expr(e) = arg {
                                    self.compile_expr(
                                        *e,
                                        callee_reg + 1 + i as u8,
                                        arena,
                                        builder,
                                    )?;
                                }
                            }
                            self.emit(Instruction::abc(
                                OpCode::CallMethod,
                                dst,
                                callee_reg,
                                args.len() as u8,
                            ));
                            if opt_jmp.is_some() || call_opt.is_some() {
                                let skip_end = self.emit_jump(OpCode::Jump, 0);
                                let null_pc = self.code.len();
                                if let Some(j) = opt_jmp {
                                    self.patch_jump(j, null_pc, span)?;
                                }
                                if let Some(j) = call_opt {
                                    self.patch_jump(j, null_pc, span)?;
                                }
                                self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
                                let end = self.code.len();
                                self.patch_jump(skip_end, end, span)?;
                            }
                        }
                        ExprKind::MemberElem {
                            object,
                            index,
                            optional: mem_opt,
                        } => {
                            let base = self.alloc_temp_block((args.len() as u8) + 2, span)?;
                            let obj_reg = base;
                            let callee_reg = base + 1;
                            self.compile_expr(object, obj_reg, arena, builder)?;
                            let opt_jmp = if mem_opt {
                                Some(self.emit_jump(OpCode::JumpIfNullish, obj_reg))
                            } else {
                                None
                            };
                            let key_reg = self.alloc_temp(span)?;
                            self.compile_expr(index, key_reg, arena, builder)?;
                            self.emit(Instruction::abc(
                                OpCode::GetElem,
                                callee_reg,
                                obj_reg,
                                key_reg,
                            ));
                            self.next_reg = callee_reg + 1 + args.len() as u8;
                            let call_opt = if *optional {
                                Some(self.emit_jump(OpCode::JumpIfNullish, callee_reg))
                            } else {
                                None
                            };
                            for (i, arg) in args.iter().enumerate() {
                                if let CallArg::Expr(e) = arg {
                                    self.compile_expr(
                                        *e,
                                        callee_reg + 1 + i as u8,
                                        arena,
                                        builder,
                                    )?;
                                }
                            }
                            self.emit(Instruction::abc(
                                OpCode::CallMethod,
                                dst,
                                callee_reg,
                                args.len() as u8,
                            ));
                            if opt_jmp.is_some() || call_opt.is_some() {
                                let skip_end = self.emit_jump(OpCode::Jump, 0);
                                let null_pc = self.code.len();
                                if let Some(j) = opt_jmp {
                                    self.patch_jump(j, null_pc, span)?;
                                }
                                if let Some(j) = call_opt {
                                    self.patch_jump(j, null_pc, span)?;
                                }
                                self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
                                let end = self.code.len();
                                self.patch_jump(skip_end, end, span)?;
                            }
                        }
                        _ => {
                            let callee_reg = self.alloc_temp_block((args.len() as u8) + 1, span)?;
                            self.compile_expr(*callee, callee_reg, arena, builder)?;
                            let call_opt = if *optional {
                                Some(self.emit_jump(OpCode::JumpIfNullish, callee_reg))
                            } else {
                                None
                            };
                            for (i, arg) in args.iter().enumerate() {
                                if let CallArg::Expr(e) = arg {
                                    self.compile_expr(
                                        *e,
                                        callee_reg + 1 + i as u8,
                                        arena,
                                        builder,
                                    )?;
                                }
                            }
                            self.emit_call_instruction(
                                OpCode::Call,
                                OpCode::CallEval,
                                dst,
                                callee_reg,
                                args.len() as u8,
                                eval_site,
                            );
                            if let Some(j) = call_opt {
                                let skip_end = self.emit_jump(OpCode::Jump, 0);
                                let null_pc = self.code.len();
                                self.patch_jump(j, null_pc, span)?;
                                self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
                                let end = self.code.len();
                                self.patch_jump(skip_end, end, span)?;
                            }
                        }
                    }
                    self.next_reg = saved;
                    self.call_depth -= 1;
                    Ok(())
                })();
                call_result?;
            }
            ExprKind::New { callee, args } => {
                let new_result = (|| -> Result<(), CompileError> {
                    let has_spread = args.iter().any(|a| matches!(a, CallArg::Spread(_)));
                    let saved = self.next_reg;
                    let nested = self.call_depth > 0;
                    let block_est = if has_spread || args.len() > 240 {
                        2
                    } else {
                        args.len() + 1
                    };
                    if nested || self.next_reg as usize + block_est > 200 {
                        self.call_depth += 1;
                        let res = self.compile_spilled_new_iter(
                            *callee,
                            args,
                            SpillTarget::Reg(dst),
                            span,
                            arena,
                            builder,
                        );
                        self.call_depth -= 1;
                        res?;
                        return Ok(());
                    }
                    self.call_depth += 1;
                    if has_spread || args.len() > 240 {
                        let callee_reg = self.alloc_temp(span)?;
                        let args_arr = self.alloc_temp(span)?;
                        self.compile_expr(*callee, callee_reg, arena, builder)?;
                        self.compile_call_args_array(args, args_arr, span, arena, builder)?;
                        self.emit(Instruction::abc(
                            OpCode::ConstructSpread,
                            dst,
                            callee_reg,
                            args_arr,
                        ));
                    } else {
                        let callee_reg = self.alloc_temp_block((args.len() as u8) + 1, span)?;
                        self.compile_expr(*callee, callee_reg, arena, builder)?;
                        for (i, arg) in args.iter().enumerate() {
                            if let CallArg::Expr(e) = arg {
                                self.compile_expr(*e, callee_reg + 1 + i as u8, arena, builder)?;
                            }
                        }
                        self.emit(Instruction::abc(
                            OpCode::Construct,
                            dst,
                            callee_reg,
                            args.len() as u8,
                        ));
                    }
                    self.next_reg = saved;
                    self.call_depth -= 1;
                    Ok(())
                })();
                new_result?;
            }
            ExprKind::MemberProp {
                object,
                property,
                optional,
            } => {
                let saved = self.next_reg;
                if matches!(arena.expr(*object).kind, ExprKind::Super) {
                    let key_reg = self.alloc_temp(span)?;
                    let c = self.add_const(Constant::Atom(*property), span)?;
                    self.emit(Instruction::abx(OpCode::LoadConst, key_reg, c));
                    self.emit(Instruction::abc(OpCode::GetSuperProp, dst, key_reg, 0));
                    self.next_reg = saved;
                    return Ok(());
                }
                let obj_reg = self.alloc_temp(span)?;
                self.compile_expr(*object, obj_reg, arena, builder)?;
                if *optional {
                    let null_jmp = self.emit_jump(OpCode::JumpIfNullish, obj_reg);
                    let atom_idx = self.add_const(Constant::Atom(*property), span)?;
                    let ic_slot = self.alloc_ic_slot(span)?;
                    self.emit(Instruction::abc(OpCode::GetProp, dst, obj_reg, 0));
                    self.emit(Instruction::prop_extra(atom_idx, ic_slot));
                    let end_jmp = self.emit_jump(OpCode::Jump, 0);
                    let null_pc = self.code.len();
                    self.patch_jump(null_jmp, null_pc, span)?;
                    self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
                    let end = self.code.len();
                    self.patch_jump(end_jmp, end, span)?;
                } else {
                    let atom_idx = self.add_const(Constant::Atom(*property), span)?;
                    let ic_slot = self.alloc_ic_slot(span)?;
                    self.emit(Instruction::abc(OpCode::GetProp, dst, obj_reg, 0));
                    self.emit(Instruction::prop_extra(atom_idx, ic_slot));
                }
                self.next_reg = saved;
            }
            ExprKind::MemberElem {
                object,
                index,
                optional,
            } => {
                let saved = self.next_reg;
                if matches!(arena.expr(*object).kind, ExprKind::Super) {
                    let key_reg = self.alloc_temp(span)?;
                    self.compile_expr(*index, key_reg, arena, builder)?;
                    self.emit(Instruction::abc(OpCode::GetSuperProp, dst, key_reg, 0));
                    self.next_reg = saved;
                    return Ok(());
                }
                let obj_reg = self.alloc_temp(span)?;
                let key_reg = self.alloc_temp(span)?;
                self.compile_expr(*object, obj_reg, arena, builder)?;
                if *optional {
                    let null_jmp = self.emit_jump(OpCode::JumpIfNullish, obj_reg);
                    self.compile_expr(*index, key_reg, arena, builder)?;
                    self.emit(Instruction::abc(OpCode::GetElem, dst, obj_reg, key_reg));
                    let end_jmp = self.emit_jump(OpCode::Jump, 0);
                    let null_pc = self.code.len();
                    self.patch_jump(null_jmp, null_pc, span)?;
                    self.emit(Instruction::abx(OpCode::LoadUndefined, dst, 0));
                    let end = self.code.len();
                    self.patch_jump(end_jmp, end, span)?;
                } else {
                    self.compile_expr(*index, key_reg, arena, builder)?;
                    self.emit(Instruction::abc(OpCode::GetElem, dst, obj_reg, key_reg));
                }
                self.next_reg = saved;
            }
            ExprKind::ObjectLiteral(props) => {
                let saved = self.next_reg;
                let obj_reg = if dst < saved {
                    self.alloc_temp(span)?
                } else {
                    if dst >= self.next_reg {
                        self.next_reg = dst + 1;
                        if self.next_reg > self.max_regs {
                            self.max_regs = self.next_reg;
                        }
                    }
                    dst
                };
                self.emit(Instruction::abx(OpCode::NewObject, obj_reg, 0));
                let val_reg = self.alloc_temp(span)?;
                let key_reg = self.alloc_temp(span)?;
                for prop in props {
                    self.compile_expr(prop.value, val_reg, arena, builder)?;
                    if matches!(prop.kind, PropKind::Init | PropKind::Method) {
                        if let PropKeyKind::Atom(atom) = &prop.key {
                            if is_anonymous_function_definition(arena, prop.value) {
                                self.emit_set_function_name(val_reg, *atom, prop.span)?;
                            }
                        }
                    }
                    match prop.kind {
                        PropKind::Spread => {
                            self.emit(Instruction::abc(OpCode::CopyProps, obj_reg, val_reg, 0));
                        }
                        PropKind::Init => match &prop.key {
                            PropKeyKind::Atom(atom) => {
                                let atom_idx = self.add_const(Constant::Atom(*atom), prop.span)?;
                                let ic_slot = self.alloc_ic_slot(prop.span)?;
                                self.emit(Instruction::abc(OpCode::SetProp, obj_reg, val_reg, 0));
                                self.emit(Instruction::prop_extra(atom_idx, ic_slot));
                            }
                            PropKeyKind::Computed(k_expr) => {
                                self.compile_expr(*k_expr, key_reg, arena, builder)?;
                                self.emit(Instruction::abc(
                                    OpCode::SetElem,
                                    obj_reg,
                                    key_reg,
                                    val_reg,
                                ));
                            }
                        },
                        PropKind::Method => {
                            match &prop.key {
                                PropKeyKind::Atom(atom) => {
                                    let c = self.add_const(Constant::Atom(*atom), prop.span)?;
                                    self.emit(Instruction::abx(OpCode::LoadConst, key_reg, c));
                                }
                                PropKeyKind::Computed(k_expr) => {
                                    self.compile_expr(*k_expr, key_reg, arena, builder)?;
                                }
                            }
                            self.emit(Instruction::abc(
                                OpCode::DefineMethod,
                                obj_reg,
                                key_reg,
                                val_reg,
                            ));
                        }
                        PropKind::Get | PropKind::Set => {
                            match &prop.key {
                                PropKeyKind::Atom(atom) => {
                                    let c = self.add_const(Constant::Atom(*atom), prop.span)?;
                                    self.emit(Instruction::abx(OpCode::LoadConst, key_reg, c));
                                }
                                PropKeyKind::Computed(k_expr) => {
                                    self.compile_expr(*k_expr, key_reg, arena, builder)?;
                                }
                            }
                            let kind_word = if prop.kind == PropKind::Get { 0 } else { 1 };
                            self.emit(Instruction::abc(
                                OpCode::DefineAccessor,
                                obj_reg,
                                key_reg,
                                val_reg,
                            ));
                            self.emit(Instruction(kind_word));
                        }
                    }
                }
                if obj_reg != dst {
                    self.emit(Instruction::abc(OpCode::Move, dst, obj_reg, 0));
                }
                self.next_reg = saved;
            }
            ExprKind::ArrayLiteral(elems) => {
                let has_spread = elems.iter().any(|e| matches!(e, ArrayElem::Spread(_)));
                let saved = self.next_reg;
                let mut used_fast_path = false;
                if !has_spread && elems.len() <= 240 {
                    let snapshot = self.array_compile_snapshot(builder);
                    match self.compile_array_literal_fast(elems, dst, arena, builder, span) {
                        Ok(()) => used_fast_path = true,
                        Err(err) if err.message.contains("register limit") => {
                            self.restore_array_compile_snapshot(builder, snapshot);
                        }
                        Err(err) => return Err(err),
                    }
                }
                if !used_fast_path {
                    self.compile_array_literal_slow(elems, dst, saved, arena, builder, span)?;
                }
                self.next_reg = saved;
            }
            ExprKind::Function(data) => {
                let proto_id = self.compile_function_proto_expr(data, arena, builder)?;
                let nested_idx = self.add_nested_proto(proto_id, data.span)?;
                self.emit(Instruction::abx(OpCode::Closure, dst, nested_idx));
            }
            ExprKind::Class(data) => {
                self.compile_class(data, dst, arena, builder)?;
            }
        }
        Ok(())
    }

    fn compile_assign(
        &mut self,
        op: AssignOp,
        target: ExprId,
        value: ExprId,
        dst: u8,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let span = arena.expr(target).span.merge(arena.expr(value).span);
        let logical_skip = match op {
            AssignOp::AndAssign => Some(OpCode::JumpIfFalse),
            AssignOp::OrAssign => Some(OpCode::JumpIfTrue),
            AssignOp::NullishAssign => Some(OpCode::JumpIfNotNullish),
            _ => None,
        };
        if let Some(skip_op) = logical_skip {
            let target_kind = arena.expr(target).kind.clone();
            match target_kind {
                ExprKind::Ident(atom) => {
                    let var = self.resolve_var(atom, span)?;
                    if self.with_scopes.len() > var.with_level() {
                        return self.compile_ident_assign_with(
                            op, atom, value, dst, &var, span, arena, builder,
                        );
                    }
                    if matches!(
                        var,
                        ResolvedVar::Local { is_const: true, .. }
                            | ResolvedVar::Upvalue { is_const: true, .. }
                    ) {
                        return Err(CompileError {
                            message: "assignment to constant variable".into(),
                            span,
                        });
                    }
                    if matches!(var, ResolvedVar::Global) {
                        let atom_idx = self.add_const(Constant::Atom(atom), span)?;
                        self.emit(Instruction::abx(OpCode::GetGlobal, dst, atom_idx));
                        let skip_jmp = self.emit_jump(skip_op, dst);
                        self.compile_expr(value, dst, arena, builder)?;
                        if is_anonymous_function_definition(arena, value) {
                            self.emit_set_function_name(dst, atom, span)?;
                        }
                        self.emit(Instruction::abx(OpCode::SetGlobal, dst, atom_idx));
                        let end_pc = self.code.len();
                        self.patch_jump(skip_jmp, end_pc, span)?;
                    } else {
                        let saved = self.next_reg;
                        let cur = self.alloc_temp(span)?;
                        self.emit_load_resolved(cur, atom, &var, span)?;
                        let skip_jmp = self.emit_jump(skip_op, cur);
                        self.compile_expr(value, cur, arena, builder)?;
                        if is_anonymous_function_definition(arena, value) {
                            self.emit_set_function_name(cur, atom, span)?;
                        }
                        self.emit_assignment_store(cur, atom, &var, span)?;
                        let end_pc = self.code.len();
                        self.patch_jump(skip_jmp, end_pc, span)?;
                        if dst != cur {
                            self.emit(Instruction::abc(OpCode::Move, dst, cur, 0));
                        }
                        self.next_reg = saved;
                    }
                }
                ExprKind::MemberProp {
                    object, property, ..
                } => {
                    let saved = self.next_reg;
                    let obj_reg = self.alloc_temp(span)?;
                    let val_reg = self.alloc_temp(span)?;
                    self.compile_expr(object, obj_reg, arena, builder)?;
                    let atom_idx = self.add_const(Constant::Atom(property), span)?;
                    let ic_get = self.alloc_ic_slot(span)?;
                    self.emit(Instruction::abc(OpCode::GetProp, val_reg, obj_reg, 0));
                    self.emit(Instruction::prop_extra(atom_idx, ic_get));
                    let skip_jmp = self.emit_jump(skip_op, val_reg);
                    self.compile_expr(value, val_reg, arena, builder)?;
                    let ic_set = self.alloc_ic_slot(span)?;
                    self.emit(Instruction::abc(OpCode::SetProp, obj_reg, val_reg, 0));
                    self.emit(Instruction::prop_extra(atom_idx, ic_set));
                    let end_pc = self.code.len();
                    self.patch_jump(skip_jmp, end_pc, span)?;
                    if dst != val_reg {
                        self.emit(Instruction::abc(OpCode::Move, dst, val_reg, 0));
                    }
                    self.next_reg = saved;
                }
                ExprKind::MemberElem { object, index, .. } => {
                    let saved = self.next_reg;
                    let obj_reg = self.alloc_temp(span)?;
                    let key_reg = self.alloc_temp(span)?;
                    let val_reg = self.alloc_temp(span)?;
                    self.compile_expr(object, obj_reg, arena, builder)?;
                    self.compile_expr(index, key_reg, arena, builder)?;
                    self.emit(Instruction::abc(OpCode::GetElem, val_reg, obj_reg, key_reg));
                    let skip_jmp = self.emit_jump(skip_op, val_reg);
                    self.compile_expr(value, val_reg, arena, builder)?;
                    self.emit(Instruction::abc(OpCode::SetElem, obj_reg, key_reg, val_reg));
                    let end_pc = self.code.len();
                    self.patch_jump(skip_jmp, end_pc, span)?;
                    if dst != val_reg {
                        self.emit(Instruction::abc(OpCode::Move, dst, val_reg, 0));
                    }
                    self.next_reg = saved;
                }
                _ => {
                    return Err(CompileError {
                        message: "invalid assignment target".into(),
                        span,
                    });
                }
            }
            return Ok(());
        }

        let compound_op = match op {
            AssignOp::Assign => None,
            AssignOp::AddAssign => Some(OpCode::Add),
            AssignOp::SubAssign => Some(OpCode::Sub),
            AssignOp::MulAssign => Some(OpCode::Mul),
            AssignOp::DivAssign => Some(OpCode::Div),
            AssignOp::ModAssign => Some(OpCode::Mod),
            AssignOp::PowAssign => Some(OpCode::Pow),
            AssignOp::BitAndAssign => Some(OpCode::BitAnd),
            AssignOp::BitOrAssign => Some(OpCode::BitOr),
            AssignOp::BitXorAssign => Some(OpCode::BitXor),
            AssignOp::ShlAssign => Some(OpCode::Shl),
            AssignOp::ShrAssign => Some(OpCode::Shr),
            AssignOp::UShrAssign => Some(OpCode::UShr),
            AssignOp::AndAssign | AssignOp::OrAssign | AssignOp::NullishAssign => unreachable!(),
        };

        let target_kind = arena.expr(target).kind.clone();
        if op == AssignOp::Assign
            && matches!(
                target_kind,
                ExprKind::ArrayLiteral(_) | ExprKind::ObjectLiteral(_)
            )
        {
            let saved = self.next_reg;
            let rhs_reg = self.alloc_temp(span)?;
            self.compile_expr(value, rhs_reg, arena, builder)?;
            self.compile_destructure_assign_target(target, rhs_reg, arena, builder)?;
            if dst != rhs_reg {
                self.emit(Instruction::abc(OpCode::Move, dst, rhs_reg, 0));
            }
            self.next_reg = saved;
            return Ok(());
        }
        match target_kind {
            ExprKind::Ident(atom) => {
                let var = self.resolve_var(atom, span)?;
                if self.with_scopes.len() > var.with_level() {
                    return self.compile_ident_assign_with(
                        op, atom, value, dst, &var, span, arena, builder,
                    );
                }
                if matches!(
                    var,
                    ResolvedVar::Local { is_const: true, .. }
                        | ResolvedVar::Upvalue { is_const: true, .. }
                ) {
                    return Err(CompileError {
                        message: "assignment to constant variable".into(),
                        span,
                    });
                }
                if matches!(var, ResolvedVar::Global) {
                    let atom_idx = self.add_const(Constant::Atom(atom), span)?;
                    if let Some(bin_op) = compound_op {
                        let saved = self.next_reg;
                        let lhs = self.alloc_temp(span)?;
                        let rhs = self.alloc_temp(span)?;
                        self.emit(Instruction::abx(OpCode::GetGlobal, lhs, atom_idx));
                        self.compile_expr(value, rhs, arena, builder)?;
                        self.emit(Instruction::abc(bin_op, dst, lhs, rhs));
                        self.next_reg = saved;
                    } else {
                        self.compile_expr(value, dst, arena, builder)?;
                        if is_anonymous_function_definition(arena, value) {
                            self.emit_set_function_name(dst, atom, span)?;
                        }
                    }
                    self.emit(Instruction::abx(OpCode::SetGlobal, dst, atom_idx));
                } else if let Some(bin_op) = compound_op {
                    let saved = self.next_reg;
                    let lhs = self.alloc_temp(span)?;
                    let rhs = self.alloc_temp(span)?;
                    self.emit_load_resolved(lhs, atom, &var, span)?;
                    self.compile_expr(value, rhs, arena, builder)?;
                    self.emit(Instruction::abc(bin_op, dst, lhs, rhs));
                    self.emit_assignment_store(dst, atom, &var, span)?;
                    self.next_reg = saved;
                } else {
                    self.compile_expr(value, dst, arena, builder)?;
                    if is_anonymous_function_definition(arena, value) {
                        self.emit_set_function_name(dst, atom, span)?;
                    }
                    self.emit_assignment_store(dst, atom, &var, span)?;
                }
            }
            ExprKind::MemberProp {
                object, property, ..
            } => {
                let saved = self.next_reg;
                let obj_reg = self.alloc_temp(span)?;
                let val_reg = self.alloc_temp(span)?;
                self.compile_expr(object, obj_reg, arena, builder)?;
                let atom_idx = self.add_const(Constant::Atom(property), span)?;
                if let Some(bin_op) = compound_op {
                    let ic_get = self.alloc_ic_slot(span)?;
                    let rhs = self.alloc_temp(span)?;
                    self.emit(Instruction::abc(OpCode::GetProp, val_reg, obj_reg, 0));
                    self.emit(Instruction::prop_extra(atom_idx, ic_get));
                    self.compile_expr(value, rhs, arena, builder)?;
                    self.emit(Instruction::abc(bin_op, val_reg, val_reg, rhs));
                } else {
                    self.compile_expr(value, val_reg, arena, builder)?;
                }
                let ic_set = self.alloc_ic_slot(span)?;
                self.emit(Instruction::abc(OpCode::SetProp, obj_reg, val_reg, 0));
                self.emit(Instruction::prop_extra(atom_idx, ic_set));
                if dst != val_reg {
                    self.emit(Instruction::abc(OpCode::Move, dst, val_reg, 0));
                }
                self.next_reg = saved;
            }
            ExprKind::MemberElem { object, index, .. } => {
                let saved = self.next_reg;
                let obj_reg = self.alloc_temp(span)?;
                let key_reg = self.alloc_temp(span)?;
                let val_reg = self.alloc_temp(span)?;
                self.compile_expr(object, obj_reg, arena, builder)?;
                self.compile_expr(index, key_reg, arena, builder)?;
                if let Some(bin_op) = compound_op {
                    let rhs = self.alloc_temp(span)?;
                    self.emit(Instruction::abc(OpCode::GetElem, val_reg, obj_reg, key_reg));
                    self.compile_expr(value, rhs, arena, builder)?;
                    self.emit(Instruction::abc(bin_op, val_reg, val_reg, rhs));
                } else {
                    self.compile_expr(value, val_reg, arena, builder)?;
                }
                self.emit(Instruction::abc(OpCode::SetElem, obj_reg, key_reg, val_reg));
                if dst != val_reg {
                    self.emit(Instruction::abc(OpCode::Move, dst, val_reg, 0));
                }
                self.next_reg = saved;
            }
            _ => {
                return Err(CompileError {
                    message: "invalid assignment target".into(),
                    span,
                });
            }
        }
        Ok(())
    }

    fn compile_update(
        &mut self,
        op: UpdateOp,
        prefix: bool,
        target: ExprId,
        dst: u8,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let span = arena.expr(target).span;
        let bin_op = match op {
            UpdateOp::Inc => OpCode::Add,
            UpdateOp::Dec => OpCode::Sub,
        };
        let target_kind = arena.expr(target).kind.clone();
        match target_kind {
            ExprKind::Ident(atom) => {
                let var = self.resolve_var(atom, span)?;
                if self.with_scopes.len() > var.with_level() {
                    let res = self
                        .emit_with_resolution(atom, var.with_level(), span)?
                        .expect("with resolution must be available");
                    let old_reg = self.alloc_temp(span)?;
                    let new_reg = self.alloc_temp(span)?;
                    let one_reg = self.alloc_temp(span)?;
                    let jmp_fallback_load = self.emit_jump(OpCode::JumpIfFalse, res.flag_reg);
                    self.emit_get_prop_atom(old_reg, res.obj_reg, atom, span)?;
                    let jmp_loaded = self.emit_jump(OpCode::Jump, 0);
                    let fallback_load_pc = self.code.len();
                    self.patch_jump(jmp_fallback_load, fallback_load_pc, span)?;
                    self.emit_load_resolved(old_reg, atom, &var, span)?;
                    let loaded_pc = self.code.len();
                    self.patch_jump(jmp_loaded, loaded_pc, span)?;
                    self.emit(Instruction::abc(OpCode::ToNumber, old_reg, old_reg, 0));
                    self.emit(Instruction::asbx(OpCode::LoadSmi, one_reg, 1));
                    self.emit(Instruction::abc(bin_op, new_reg, old_reg, one_reg));
                    let jmp_fallback_store = self.emit_jump(OpCode::JumpIfFalse, res.flag_reg);
                    self.emit_set_prop_atom(res.obj_reg, new_reg, atom, span)?;
                    let jmp_end_store = self.emit_jump(OpCode::Jump, 0);
                    let fallback_store_pc = self.code.len();
                    self.patch_jump(jmp_fallback_store, fallback_store_pc, span)?;
                    self.emit_dynamic_store_fallback(new_reg, atom, &var, span)?;
                    let end_store_pc = self.code.len();
                    self.patch_jump(jmp_end_store, end_store_pc, span)?;
                    self.emit(Instruction::abc(
                        OpCode::Move,
                        dst,
                        if prefix { new_reg } else { old_reg },
                        0,
                    ));
                    self.next_reg = res.saved_next_reg;
                } else {
                    if matches!(
                        var,
                        ResolvedVar::Local { is_const: true, .. }
                            | ResolvedVar::Upvalue { is_const: true, .. }
                    ) {
                        return Err(CompileError {
                            message: "update of constant variable".into(),
                            span,
                        });
                    }
                    let saved = self.next_reg;
                    let old_reg = self.alloc_temp(span)?;
                    let new_reg = self.alloc_temp(span)?;
                    let one_reg = self.alloc_temp(span)?;
                    self.emit_load_resolved(old_reg, atom, &var, span)?;
                    self.emit(Instruction::abc(OpCode::ToNumber, old_reg, old_reg, 0));
                    self.emit(Instruction::asbx(OpCode::LoadSmi, one_reg, 1));
                    self.emit(Instruction::abc(bin_op, new_reg, old_reg, one_reg));
                    self.emit_assignment_store(new_reg, atom, &var, span)?;
                    self.emit(Instruction::abc(
                        OpCode::Move,
                        dst,
                        if prefix { new_reg } else { old_reg },
                        0,
                    ));
                    self.next_reg = saved;
                }
            }
            ExprKind::MemberProp {
                object, property, ..
            } => {
                let saved = self.next_reg;
                let obj_reg = self.alloc_temp(span)?;
                let old_reg = self.alloc_temp(span)?;
                let new_reg = self.alloc_temp(span)?;
                let one_reg = self.alloc_temp(span)?;
                self.compile_expr(object, obj_reg, arena, builder)?;
                let atom_idx = self.add_const(Constant::Atom(property), span)?;
                let ic_get = self.alloc_ic_slot(span)?;
                self.emit(Instruction::abc(OpCode::GetProp, old_reg, obj_reg, 0));
                self.emit(Instruction::prop_extra(atom_idx, ic_get));
                self.emit(Instruction::abc(OpCode::ToNumber, old_reg, old_reg, 0));
                self.emit(Instruction::asbx(OpCode::LoadSmi, one_reg, 1));
                self.emit(Instruction::abc(bin_op, new_reg, old_reg, one_reg));
                let ic_set = self.alloc_ic_slot(span)?;
                self.emit(Instruction::abc(OpCode::SetProp, obj_reg, new_reg, 0));
                self.emit(Instruction::prop_extra(atom_idx, ic_set));
                self.emit(Instruction::abc(
                    OpCode::Move,
                    dst,
                    if prefix { new_reg } else { old_reg },
                    0,
                ));
                self.next_reg = saved;
            }
            ExprKind::MemberElem { object, index, .. } => {
                let saved = self.next_reg;
                let obj_reg = self.alloc_temp(span)?;
                let key_reg = self.alloc_temp(span)?;
                let old_reg = self.alloc_temp(span)?;
                let new_reg = self.alloc_temp(span)?;
                let one_reg = self.alloc_temp(span)?;
                self.compile_expr(object, obj_reg, arena, builder)?;
                self.compile_expr(index, key_reg, arena, builder)?;
                self.emit(Instruction::abc(OpCode::GetElem, old_reg, obj_reg, key_reg));
                self.emit(Instruction::abc(OpCode::ToNumber, old_reg, old_reg, 0));
                self.emit(Instruction::asbx(OpCode::LoadSmi, one_reg, 1));
                self.emit(Instruction::abc(bin_op, new_reg, old_reg, one_reg));
                self.emit(Instruction::abc(OpCode::SetElem, obj_reg, key_reg, new_reg));
                self.emit(Instruction::abc(
                    OpCode::Move,
                    dst,
                    if prefix { new_reg } else { old_reg },
                    0,
                ));
                self.next_reg = saved;
            }
            _ => {
                return Err(CompileError {
                    message: "invalid update target".into(),
                    span,
                });
            }
        }
        Ok(())
    }

    fn compile_assign_from_reg(
        &mut self,
        target: ExprId,
        src_reg: u8,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let span = arena.expr(target).span;
        let kind = arena.expr(target).kind.clone();
        match kind {
            ExprKind::Ident(atom) => {
                let var = self.resolve_var(atom, span)?;
                self.emit_store_ident_from_reg(atom, src_reg, &var, span)?;
            }
            ExprKind::MemberProp {
                object, property, ..
            } => {
                let saved = self.next_reg;
                let obj_reg = self.alloc_temp(span)?;
                self.compile_expr(object, obj_reg, arena, builder)?;
                let atom_idx = self.add_const(Constant::Atom(property), span)?;
                let ic = self.alloc_ic_slot(span)?;
                self.emit(Instruction::abc(OpCode::SetProp, obj_reg, src_reg, 0));
                self.emit(Instruction::prop_extra(atom_idx, ic));
                self.next_reg = saved;
            }
            ExprKind::MemberElem { object, index, .. } => {
                let saved = self.next_reg;
                let obj_reg = self.alloc_temp(span)?;
                let key_reg = self.alloc_temp(span)?;
                self.compile_expr(object, obj_reg, arena, builder)?;
                self.compile_expr(index, key_reg, arena, builder)?;
                self.emit(Instruction::abc(OpCode::SetElem, obj_reg, key_reg, src_reg));
                self.next_reg = saved;
            }
            _ => {
                return Err(CompileError {
                    message: "invalid destructuring assignment target".into(),
                    span,
                });
            }
        }
        Ok(())
    }

    fn compile_destructure_assign_target(
        &mut self,
        target: ExprId,
        src_reg: u8,
        arena: &AstArena,
        builder: &mut ChunkBuilder,
    ) -> Result<(), CompileError> {
        let span = arena.expr(target).span;
        let kind = arena.expr(target).kind.clone();
        match kind {
            ExprKind::Ident(_) | ExprKind::MemberProp { .. } | ExprKind::MemberElem { .. } => {
                self.compile_assign_from_reg(target, src_reg, arena, builder)?;
            }
            ExprKind::Assign {
                op: AssignOp::Assign,
                target: inner_target,
                value: default_expr,
            } => {
                let saved = self.next_reg;
                let tmp = self.alloc_temp(span)?;
                self.emit(Instruction::abc(OpCode::Move, tmp, src_reg, 0));
                let skip = self.emit_jump(OpCode::JumpIfNotUndef, tmp);
                self.compile_expr(default_expr, tmp, arena, builder)?;
                if let ExprKind::Ident(atom) = arena.expr(inner_target).kind {
                    if is_anonymous_function_definition(arena, default_expr) {
                        self.emit_set_function_name(tmp, atom, span)?;
                    }
                }
                let end = self.code.len();
                self.patch_jump(skip, end, span)?;
                self.compile_destructure_assign_target(inner_target, tmp, arena, builder)?;
                self.next_reg = saved;
            }
            ExprKind::ArrayLiteral(elems) => {
                let scope_close_reg = if self.next_spill_slot > 256 {
                    self.next_spill_slot
                } else {
                    u16::from(self.next_reg)
                };
                let saved = self.next_reg;
                let iter_reg = self.alloc_temp(span)?;
                let val_reg = self.alloc_temp(span)?;
                let done_reg = self.alloc_temp(span)?;
                let exc_reg = self.alloc_temp(span)?;
                self.emit(Instruction::abc(OpCode::GetIterator, iter_reg, src_reg, 0));
                self.emit(Instruction::abx(OpCode::LoadBool, done_reg, 0));
                let try_start = self.code.len() as u32;
                let handler_index = self.exception_handlers.len();
                self.exception_handlers.push(ExceptionHandler {
                    try_start,
                    try_end: try_start,
                    handler_pc: 0,
                    exception_reg: exc_reg,
                    scope_close_reg,
                    is_finally: false,
                    runs_on_return: true,
                });
                for el in &elems {
                    match el {
                        ArrayElem::Hole => {
                            let skip_next = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                            self.emit(Instruction::abc(
                                OpCode::IteratorNext,
                                val_reg,
                                done_reg,
                                iter_reg,
                            ));
                            let after_next = self.code.len();
                            self.patch_jump(skip_next, after_next, span)?;
                        }
                        ArrayElem::Expr(elem_expr) => {
                            self.emit(Instruction::abx(OpCode::LoadUndefined, val_reg, 0));
                            let skip_next = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                            self.emit(Instruction::abc(
                                OpCode::IteratorNext,
                                val_reg,
                                done_reg,
                                iter_reg,
                            ));
                            let after_next = self.code.len();
                            self.patch_jump(skip_next, after_next, span)?;
                            self.compile_destructure_assign_target(
                                *elem_expr, val_reg, arena, builder,
                            )?;
                        }
                        ArrayElem::Spread(rest_expr) => {
                            let rest_arr = self.alloc_temp(span)?;
                            self.emit(Instruction::abc(OpCode::NewArray, rest_arr, 0, 0));
                            let loop_start = self.code.len();
                            let exit = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                            self.emit(Instruction::abc(
                                OpCode::IteratorNext,
                                val_reg,
                                done_reg,
                                iter_reg,
                            ));
                            let exit_done = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                            self.emit(Instruction::abc(OpCode::SpreadPush, rest_arr, val_reg, 1));
                            let back = self.emit_jump(OpCode::Jump, 0);
                            self.patch_jump(back, loop_start, span)?;
                            let loop_end = self.code.len();
                            self.patch_jump(exit, loop_end, span)?;
                            self.patch_jump(exit_done, loop_end, span)?;
                            self.compile_destructure_assign_target(
                                *rest_expr, rest_arr, arena, builder,
                            )?;
                        }
                    }
                }
                let try_end = self.code.len() as u32;
                let skip_close = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                self.emit(Instruction::abc(OpCode::IteratorClose, 0, iter_reg, 0));
                let after_close = self.code.len();
                self.patch_jump(skip_close, after_close, span)?;
                let jmp_over_handler = self.emit_jump(OpCode::Jump, 0);
                let handler_pc = self.code.len() as u32;
                let skip_handler_close = self.emit_jump(OpCode::JumpIfTrue, done_reg);
                self.emit(Instruction::abc(
                    OpCode::IteratorClose,
                    exc_reg,
                    iter_reg,
                    2,
                ));
                let after_handler_close = self.code.len();
                self.patch_jump(skip_handler_close, after_handler_close, span)?;
                self.emit(Instruction::abx(OpCode::Throw, exc_reg, 0));
                let after_handler = self.code.len();
                self.patch_jump(jmp_over_handler, after_handler, span)?;
                self.exception_handlers[handler_index].try_end = try_end;
                self.exception_handlers[handler_index].handler_pc = handler_pc;
                self.next_reg = saved;
            }
            ExprKind::ObjectLiteral(props) => {
                let saved = self.next_reg;
                self.emit(Instruction::abc(
                    OpCode::RequireObjectCoercible,
                    src_reg,
                    0,
                    0,
                ));
                let val_reg = self.alloc_temp(span)?;
                let key_reg = self.alloc_temp(span)?;
                let excluded_reg = if props.iter().any(|p| p.kind == PropKind::Spread) {
                    let reg = self.alloc_temp(span)?;
                    self.emit(Instruction::abc(OpCode::NewArray, reg, 0, 0));
                    Some(reg)
                } else {
                    None
                };
                for prop in &props {
                    if prop.kind == PropKind::Spread {
                        let rest_obj = self.alloc_temp(span)?;
                        self.emit(Instruction::abx(OpCode::NewObject, rest_obj, 0));
                        let excluded_sel =
                            excluded_reg.expect("rest excluded key array missing") + 1;
                        self.emit(Instruction::abc(
                            OpCode::CopyProps,
                            rest_obj,
                            src_reg,
                            excluded_sel,
                        ));
                        self.compile_destructure_assign_target(
                            prop.value, rest_obj, arena, builder,
                        )?;
                        continue;
                    }
                    match &prop.key {
                        PropKeyKind::Atom(atom) => {
                            if let Some(excluded_reg) = excluded_reg {
                                let c = self.add_const(Constant::Atom(*atom), prop.span)?;
                                self.emit(Instruction::abx(OpCode::LoadConst, key_reg, c));
                                self.emit(Instruction::abc(
                                    OpCode::SpreadPush,
                                    excluded_reg,
                                    key_reg,
                                    1,
                                ));
                            }
                            let c = self.add_const(Constant::Atom(*atom), prop.span)?;
                            let ic = self.alloc_ic_slot(prop.span)?;
                            self.emit(Instruction::abc(OpCode::GetProp, val_reg, src_reg, 0));
                            self.emit(Instruction::prop_extra(c, ic));
                        }
                        PropKeyKind::Computed(k_expr) => {
                            self.compile_expr(*k_expr, key_reg, arena, builder)?;
                            if let Some(excluded_reg) = excluded_reg {
                                self.emit(Instruction::abc(
                                    OpCode::ToPropertyKey,
                                    key_reg,
                                    key_reg,
                                    0,
                                ));
                                self.emit(Instruction::abc(
                                    OpCode::SpreadPush,
                                    excluded_reg,
                                    key_reg,
                                    1,
                                ));
                            }
                            self.emit(Instruction::abc(OpCode::GetElem, val_reg, src_reg, key_reg));
                        }
                    }
                    self.compile_destructure_assign_target(prop.value, val_reg, arena, builder)?;
                }
                self.next_reg = saved;
            }
            _ => {
                return Err(CompileError {
                    message: "invalid destructuring assignment target".into(),
                    span,
                });
            }
        }
        Ok(())
    }
}

fn kind_of_var(stmt_id: StmtId, arena: &AstArena) -> &VarKind {
    match &arena.stmt(stmt_id).kind {
        StmtKind::VarDecl { kind, .. } => kind,
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disasm::disassemble_chunk;
    use js_common::AtomTable;
    use js_syntax::{parse_module, parse_program};

    fn parse(src: &str) -> (Program, AstArena, AtomTable) {
        let mut atoms = AtomTable::new();
        let mut arena = AstArena::new();
        let program = parse_program(src, &mut atoms, &mut arena)
            .unwrap_or_else(|e| panic!("parse failed for {src:?}: {} at {:?}", e.message, e.span));
        (program, arena, atoms)
    }

    fn compile_script(src: &str) -> (BytecodeChunk, AtomTable) {
        let (program, arena, atoms) = parse(src);
        let chunk = compile_program(&program, &arena)
            .unwrap_or_else(|e| panic!("compile failed for {src:?}: {}", e.message));
        (chunk, atoms)
    }

    fn compile_module_chunk(src: &str) -> (BytecodeChunk, AtomTable) {
        let mut atoms = AtomTable::new();
        let mut arena = AstArena::new();
        let program = parse_module(src, &mut atoms, &mut arena)
            .unwrap_or_else(|e| panic!("parse failed for {src:?}: {} at {:?}", e.message, e.span));
        let chunk = compile_module(&program, &arena)
            .unwrap_or_else(|e| panic!("compile failed for {src:?}: {}", e.message));
        (chunk, atoms)
    }

    fn entry_proto(chunk: &BytecodeChunk) -> &FunctionProto {
        &chunk.protos[chunk.entry_proto as usize]
    }

    fn opcodes(proto: &FunctionProto) -> Vec<OpCode> {
        let mut out = Vec::new();
        let mut pc = 0usize;
        while pc < proto.code.len() {
            let op = proto.code[pc].op();
            out.push(op);
            pc += match op {
                OpCode::GetProp
                | OpCode::SetProp
                | OpCode::NewRegExp
                | OpCode::DefineAccessor
                | OpCode::ImportBinding
                | OpCode::RegisterReExport => 2,
                _ => 1,
            };
        }
        out
    }

    fn const_atom<'a>(proto: &FunctionProto, atoms: &'a AtomTable, index: u16) -> &'a str {
        match proto.constants.get(index as usize) {
            Some(Constant::Atom(atom)) => atoms.get(*atom),
            other => panic!("expected atom constant at index {index}, got {other:?}"),
        }
    }

    #[test]
    fn compiles_script_top_level_opcodes_and_constants() {
        let (chunk, atoms) = compile_script("let x = 1; x;");
        assert_eq!(chunk.protos.len(), 1);
        assert_eq!(chunk.entry_proto, 0);
        let proto = entry_proto(&chunk);
        assert_eq!(
            opcodes(proto),
            vec![
                OpCode::LoadUndefined,
                OpCode::DeclareGlobalLexical,
                OpCode::LoadSmi,
                OpCode::InitGlobalLexical,
                OpCode::GetGlobal,
                OpCode::Return,
            ]
        );
        assert_eq!(proto.code[0].a(), 0);
        assert_eq!(proto.code[1].a(), 0);
        assert_eq!(proto.code[1].bx(), 0);
        assert_eq!(proto.code[2].a(), 1);
        assert_eq!(proto.code[2].sbx(), 1);
        assert_eq!(proto.code[3].a(), 1);
        assert_eq!(proto.code[3].bx(), 0);
        assert_eq!(proto.code[4].a(), 0);
        assert_eq!(proto.code[4].bx(), 0);
        assert_eq!(proto.code[5].a(), 0);
        assert_eq!(proto.constants.len(), 1);
        assert_eq!(const_atom(proto, &atoms, 0), "x");
        assert_eq!(proto.param_count, 0);
        assert_eq!(proto.max_regs, 2);
        assert_eq!(proto.ic_count, 0);
        assert!(proto.nested_protos.is_empty());
    }

    #[test]
    fn rejects_script_lexical_redeclarations() {
        for src in [
            "let x; let x;",
            "let x; var x;",
            "var x; let x;",
            "const x = 1; function x() {}",
            "function x() {} const x = 1;",
            "let x; class x {}",
            "let { a, a } = {};",
        ] {
            let mut atoms = AtomTable::new();
            let mut arena = AstArena::new();
            match parse_program(src, &mut atoms, &mut arena) {
                Err(err) => assert!(!err.message.is_empty()),
                Ok(program) => {
                    let err = compile_program(&program, &arena)
                        .expect_err(&format!("expected conflict error for {src:?}"));
                    assert!(!err.message.is_empty());
                }
            }
        }
        let (program, arena, _) = parse("var x; var x; let y; function f() {}");
        assert!(compile_program(&program, &arena).is_ok());
    }

    #[test]
    fn module_top_level_var_is_local() {
        let (chunk, _) = compile_module_chunk("var local = 1; export const out = local;");
        let ops = opcodes(entry_proto(&chunk));
        assert!(!ops.contains(&OpCode::SetGlobal));
        assert!(!ops.contains(&OpCode::DeclareGlobalVar));
    }

    #[test]
    fn compiles_nested_closures_and_upvalues() {
        let (chunk, atoms) = compile_script("function outer(a) { return () => a; }");
        assert_eq!(chunk.protos.len(), 3);
        assert_eq!(chunk.entry_proto as usize, chunk.protos.len() - 1);
        let entry = entry_proto(&chunk);
        assert!(opcodes(entry).contains(&OpCode::Closure));
        assert!(opcodes(entry).contains(&OpCode::SetGlobal));
        assert_eq!(entry.nested_protos, vec![1]);

        let outer = &chunk.protos[entry.nested_protos[0] as usize];
        assert_eq!(outer.name.map(|a| atoms.get(a)), Some("outer"));
        assert_eq!(outer.param_count, 1);
        assert_eq!(outer.nested_protos, vec![0]);
        assert!(opcodes(outer).contains(&OpCode::Closure));

        let arrow = &chunk.protos[outer.nested_protos[0] as usize];
        assert_eq!(arrow.name, None);
        assert!(arrow.is_arrow);
        assert_eq!(arrow.param_count, 0);
        assert_eq!(
            arrow.upvalues,
            vec![UpvalueDesc {
                is_local: true,
                index: 1,
            }]
        );
        let arrow_ops = opcodes(arrow);
        assert!(arrow_ops.contains(&OpCode::GetUpval));
        assert_eq!(arrow_ops.last(), Some(&OpCode::Return));
    }

    #[test]
    fn compiles_module_imports_and_exports_without_set_global() {
        let (chunk, atoms) =
            compile_module_chunk(r#"import {x as y} from "m"; export const z = y;"#);
        assert_eq!(chunk.protos.len(), 1);
        assert_eq!(chunk.entry_proto, 0);
        let proto = entry_proto(&chunk);
        let ops = opcodes(proto);
        assert!(ops.contains(&OpCode::ImportModule));
        assert!(ops.contains(&OpCode::ImportBinding));
        assert!(ops.contains(&OpCode::ExportBinding));
        assert!(ops.contains(&OpCode::FinalizeModule));
        assert!(ops.contains(&OpCode::NewCell));
        assert!(!ops.contains(&OpCode::SetGlobal));

        let import_pc = proto
            .code
            .iter()
            .position(|inst| inst.op() == OpCode::ImportModule)
            .expect("missing ImportModule");
        assert_eq!(const_atom(proto, &atoms, proto.code[import_pc].bx()), "m");

        let binding_pc = proto
            .code
            .iter()
            .position(|inst| inst.op() == OpCode::ImportBinding)
            .expect("missing ImportBinding");
        let extra = proto.code[binding_pc + 1];
        assert_eq!(const_atom(proto, &atoms, extra.prop_const_idx()), "x");
        assert_eq!(proto.ic_count, 0);

        let export_pc = proto
            .code
            .iter()
            .position(|inst| inst.op() == OpCode::ExportBinding)
            .expect("missing ExportBinding");
        assert_eq!(const_atom(proto, &atoms, proto.code[export_pc].bx()), "z");
    }

    #[test]
    fn reports_compile_errors_for_unresolved_break_and_excess_params() {
        let (program, arena, _) = parse("break;");
        let err = compile_program(&program, &arena).expect_err("expected break error");
        assert_eq!(err.message, "'break' target not found");
        assert_eq!(err.span.start, 0);

        let params: Vec<String> = (0..251).map(|i| format!("p{i}")).collect();
        let src = format!("function f({}) {{}}", params.join(", "));
        let (program, arena, _) = parse(&src);
        let err = compile_program(&program, &arena).expect_err("expected parameter limit error");
        assert_eq!(err.message, "function exceeded parameter limit");
        assert_eq!(err.span.start, 0);
    }

    #[test]
    fn disassembles_script_and_two_word_instructions() {
        let (chunk, atoms) = compile_script("let x = 1; x;");
        let text = disassemble_chunk(&chunk, &atoms);
        assert!(text.contains("== proto #0 <script>"));
        assert!(text.contains("LOAD_SMI"));
        assert!(text.contains("DECLARE_GLOBAL_LEXICAL"));
        assert!(text.contains("GET_GLOBAL"));
        assert!(text.contains("\"x\""));
        assert!(text.contains("RETURN"));

        let (chunk, atoms) = compile_script("const r = /ab/g; r.source;");
        let text = disassemble_chunk(&chunk, &atoms);
        assert!(text.contains("NEW_REGEXP"));
        assert!(text.contains("/\"ab\"/\"g\""));
        assert!(text.contains("GET_PROP"));
        assert!(text.contains("; ic#0"));
        assert!(text.contains("ic_slots=1"));

        let (chunk, atoms) = compile_module_chunk(r#"import {x} from "m"; export const y = x;"#);
        let text = disassemble_chunk(&chunk, &atoms);
        assert!(text.contains("IMPORT_MODULE"));
        assert!(text.contains("IMPORT_BINDING"));
        assert!(text.contains("EXPORT_BINDING"));
        assert!(text.contains("FINALIZE_MODULE"));
        assert!(text.contains("NEW_CELL"));
        assert!(text.contains("GET_CELL"));
        assert!(!text.contains("SET_GLOBAL"));
    }
}
