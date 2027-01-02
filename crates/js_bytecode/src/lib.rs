#![forbid(unsafe_code)]

pub mod chunk;
pub mod compiler;
pub mod disasm;
pub mod isa;

pub use chunk::{
    BytecodeChunk, Constant, EvalBinding, EvalSite, EvalSource, EvalWithSource, ExceptionHandler,
    FunctionProto, UpvalueDesc,
};
pub use compiler::{
    compile_eval_program, compile_module, compile_program, eval_var_declared_names, CompileError,
};
pub use disasm::disassemble_chunk;
pub use isa::{Instruction, OpCode};
