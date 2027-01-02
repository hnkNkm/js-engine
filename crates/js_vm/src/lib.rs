#![forbid(unsafe_code)]

pub mod arena;
pub mod bigint;
pub mod builtins;
pub mod embedder;
pub mod gc;
pub mod heap;
pub mod regexp;
pub mod shape;
pub mod string;
mod unicode_props;
pub mod value;
pub mod vm;

pub use arena::{
    AccessorId, ArrayId, AsyncFrameId, BigIntId, BufferId, ExoticId, FunctionId, HostObjectId,
    NativeFnId, ObjectId, PropStorageId, RealmId, ShapeId, StringId, SymbolId, UpvalueId,
};
pub use embedder::{
    BufferHostHooks, GlobalLexicalBinding, HostFunction, HostHooks, HostObject,
    HostPropertyDescriptor, InterruptHandle, MicrotaskJob, MicrotaskQueue, QueuedMicrotask,
    RealmData, StdoutHostHooks, VmError,
};
pub use gc::{GcNode, TraceSink};
pub use heap::{NativeFn, ObjectRecord};
pub use js_common::{AtomId, AtomTable, Span};
pub use shape::{PropKey, PropertyFlags};
pub use value::JsValue;
pub use vm::Runtime;
