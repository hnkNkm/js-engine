use crate::arena::{
    AccessorId, ArrayId, AsyncFrameId, BigIntId, BufferId, ExoticId, FunctionId, HostObjectId,
    NativeFnId, ObjectId, StringId, SymbolId, UpvalueId,
};
use crate::value::JsValue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GcNode {
    Object(ObjectId),
    Array(ArrayId),
    Function(FunctionId),
    NativeFn(NativeFnId),
    Symbol(SymbolId),
    Upvalue(UpvalueId),
    String(StringId),
    HostObject(HostObjectId),
    Accessor(AccessorId),
    Exotic(ExoticId),
    AsyncFrame(AsyncFrameId),
    Buffer(BufferId),
    BigInt(BigIntId),
}

pub trait TraceSink {
    fn mark_value(&mut self, value: JsValue);
    fn mark_object(&mut self, id: ObjectId);
    fn mark_array(&mut self, id: ArrayId);
    fn mark_function(&mut self, id: FunctionId);
    fn mark_native_fn(&mut self, id: NativeFnId);
    fn mark_symbol(&mut self, id: SymbolId);
    fn mark_upvalue(&mut self, id: UpvalueId);
    fn mark_string(&mut self, id: StringId);
    fn mark_host_object(&mut self, id: HostObjectId);
    fn mark_accessor(&mut self, id: AccessorId);
    fn mark_exotic(&mut self, id: ExoticId);
    fn mark_async_frame(&mut self, id: AsyncFrameId);
    fn mark_buffer(&mut self, id: BufferId);
    fn mark_bigint(&mut self, id: BigIntId);
}

#[derive(Debug, Default)]
pub struct Tracer {
    pub gray_stack: Vec<GcNode>,
}

impl Tracer {
    pub fn new() -> Self {
        Self::default()
    }
}

impl TraceSink for Tracer {
    #[inline]
    fn mark_value(&mut self, value: JsValue) {
        if let Some(id) = value.as_object() {
            self.mark_object(id);
        } else if let Some(id) = value.as_array() {
            self.mark_array(id);
        } else if let Some(id) = value.as_function() {
            self.mark_function(id);
        } else if let Some(id) = value.as_native_fn() {
            self.mark_native_fn(id);
        } else if let Some(id) = value.as_symbol() {
            self.mark_symbol(id);
        } else if let Some(id) = value.as_heap_str() {
            self.mark_string(id);
        } else if let Some(id) = value.as_host_object() {
            self.mark_host_object(id);
        } else if let Some(id) = value.as_accessor() {
            self.mark_accessor(id);
        } else if let Some(id) = value.as_bigint() {
            self.mark_bigint(id);
        }
    }

    #[inline]
    fn mark_object(&mut self, id: ObjectId) {
        self.gray_stack.push(GcNode::Object(id));
    }

    #[inline]
    fn mark_array(&mut self, id: ArrayId) {
        self.gray_stack.push(GcNode::Array(id));
    }

    #[inline]
    fn mark_function(&mut self, id: FunctionId) {
        self.gray_stack.push(GcNode::Function(id));
    }

    #[inline]
    fn mark_native_fn(&mut self, id: NativeFnId) {
        self.gray_stack.push(GcNode::NativeFn(id));
    }

    #[inline]
    fn mark_symbol(&mut self, id: SymbolId) {
        self.gray_stack.push(GcNode::Symbol(id));
    }

    #[inline]
    fn mark_upvalue(&mut self, id: UpvalueId) {
        self.gray_stack.push(GcNode::Upvalue(id));
    }

    #[inline]
    fn mark_string(&mut self, id: StringId) {
        self.gray_stack.push(GcNode::String(id));
    }

    #[inline]
    fn mark_host_object(&mut self, id: HostObjectId) {
        self.gray_stack.push(GcNode::HostObject(id));
    }

    #[inline]
    fn mark_accessor(&mut self, id: AccessorId) {
        self.gray_stack.push(GcNode::Accessor(id));
    }

    #[inline]
    fn mark_exotic(&mut self, id: ExoticId) {
        self.gray_stack.push(GcNode::Exotic(id));
    }

    #[inline]
    fn mark_async_frame(&mut self, id: AsyncFrameId) {
        self.gray_stack.push(GcNode::AsyncFrame(id));
    }

    #[inline]
    fn mark_buffer(&mut self, id: BufferId) {
        self.gray_stack.push(GcNode::Buffer(id));
    }

    #[inline]
    fn mark_bigint(&mut self, id: BigIntId) {
        self.gray_stack.push(GcNode::BigInt(id));
    }
}
