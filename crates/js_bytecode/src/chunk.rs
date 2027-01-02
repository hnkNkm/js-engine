use js_common::AtomId;

use crate::isa::Instruction;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Constant {
    Int(i32),
    Float(f64),
    Atom(AtomId),
    BigInt(AtomId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpvalueDesc {
    pub is_local: bool,
    pub index: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExceptionHandler {
    pub try_start: u32,
    pub try_end: u32,
    pub handler_pc: u32,
    pub exception_reg: u8,
    pub scope_close_reg: u16,
    /// True for handlers that run a `finally` block and propagate both
    /// throws and internal return completions.
    pub is_finally: bool,
    /// True for implicit cleanup handlers that must also run when a
    /// generator return completion unwinds the frame.
    pub runs_on_return: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvalSource {
    Local(u16),
    Upvalue(u16),
}

#[derive(Clone, Debug)]
pub struct EvalBinding {
    pub name: AtomId,
    pub source: EvalSource,
    pub is_const: bool,
    pub is_cell: bool,
    pub is_function_name: bool,
    pub is_lexical: bool,
    pub is_param: bool,
    pub with_level: u16,
}

#[derive(Clone, Debug)]
pub struct EvalWithSource {
    pub source: EvalSource,
    pub callable: bool,
}

#[derive(Clone, Debug, Default)]
pub struct EvalSite {
    pub bindings: Vec<EvalBinding>,
    pub with_sources: Vec<EvalWithSource>,
    pub in_params: bool,
}

#[derive(Clone, Debug)]
pub struct FunctionProto {
    pub name: Option<AtomId>,
    pub param_count: u8,
    /// Function `length` (formal parameters before the first default/rest).
    pub function_length: u8,
    pub max_regs: u16,
    pub ic_count: u16,
    pub is_async: bool,
    pub is_generator: bool,
    pub is_arrow: bool,
    pub is_strict: bool,
    pub is_method: bool,
    pub is_class_constructor: bool,
    pub is_derived_constructor: bool,
    pub code: Vec<Instruction>,
    pub constants: Vec<Constant>,
    pub upvalues: Vec<UpvalueDesc>,
    pub nested_protos: Vec<u32>,
    pub exception_handlers: Vec<ExceptionHandler>,
    pub eval_sites: Vec<EvalSite>,
    /// Hidden local slots initialized from the direct-eval outer scope objects
    /// when this proto is an eval entry proto.
    pub eval_scope_slots: Vec<u16>,
}

impl FunctionProto {
    /// ECMAScript constructability: arrows, methods, async functions, and
    /// generators (including async generators) are not constructors.
    pub fn is_constructor(&self) -> bool {
        !self.is_method && !self.is_arrow && !self.is_async && !self.is_generator
    }

    /// Whether the function gets an own `prototype` property. Ordinary
    /// functions, class constructors, and (async) generator functions do;
    /// arrows, methods, and non-generator async functions do not.
    pub fn has_own_prototype(&self) -> bool {
        !self.is_method && !self.is_arrow && !(self.is_async && !self.is_generator)
    }

    /// Ordinary function prototypes are writable; class constructor
    /// prototypes are non-writable.
    pub fn prototype_writable(&self) -> bool {
        !self.is_class_constructor
    }
}

#[derive(Clone, Debug)]
pub struct BytecodeChunk {
    pub protos: Vec<FunctionProto>,
    pub entry_proto: u32,
}
