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
    pub code: Vec<Instruction>,
    pub constants: Vec<Constant>,
    pub upvalues: Vec<UpvalueDesc>,
    pub nested_protos: Vec<u32>,
    pub exception_handlers: Vec<ExceptionHandler>,
}

#[derive(Clone, Debug)]
pub struct BytecodeChunk {
    pub protos: Vec<FunctionProto>,
    pub entry_proto: u32,
}
