#![forbid(unsafe_code)]

pub mod chunk;
pub mod compiler;
pub mod disasm;
pub mod isa;

pub use chunk::{BytecodeChunk, Constant, ExceptionHandler, FunctionProto, UpvalueDesc};
pub use compiler::{compile_module, compile_program, CompileError};
pub use disasm::disassemble_chunk;
pub use isa::{Instruction, OpCode};
