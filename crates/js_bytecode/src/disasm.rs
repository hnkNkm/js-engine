use std::fmt::Write;

use js_common::AtomTable;

use crate::chunk::{BytecodeChunk, Constant, FunctionProto};
use crate::isa::OpCode;

pub fn disassemble_chunk(chunk: &BytecodeChunk, atoms: &AtomTable) -> String {
    let mut out = String::new();
    for (idx, proto) in chunk.protos.iter().enumerate() {
        let label =
            proto
                .name
                .map(|a| atoms.get(a))
                .unwrap_or(if idx as u32 == chunk.entry_proto {
                    "<script>"
                } else {
                    "<anonymous>"
                });
        let async_tag = if proto.is_async { "async " } else { "" };
        let gen_tag = if proto.is_generator { "*" } else { "" };
        let _ = writeln!(
            out,
            "== proto #{idx} {async_tag}{gen_tag}{label} (params={}, regs={}, ic_slots={}, upvals={}, eh={}) ==",
            proto.param_count,
            proto.max_regs,
            proto.ic_count,
            proto.upvalues.len(),
            proto.exception_handlers.len()
        );
        if !proto.upvalues.is_empty() {
            let _ = write!(out, "  upvalues:");
            for (i, uv) in proto.upvalues.iter().enumerate() {
                let kind = if uv.is_local { "local" } else { "upval" };
                let _ = write!(out, " [{i}: {kind}({})]", uv.index);
            }
            let _ = writeln!(out);
        }
        disassemble_proto(proto, atoms, &mut out);
    }
    out
}

fn disassemble_proto(proto: &FunctionProto, atoms: &AtomTable, out: &mut String) {
    let mut pc = 0usize;
    while pc < proto.code.len() {
        let inst = proto.code[pc];
        let op = inst.op();
        match op {
            OpCode::LoadUndefined
            | OpCode::LoadNull
            | OpCode::LoadTdz
            | OpCode::LoadThis
            | OpCode::CheckTdz
            | OpCode::NewObject
            | OpCode::Throw
            | OpCode::Return
            | OpCode::LoadArguments
            | OpCode::LoadCallee
            | OpCode::ToObject
            | OpCode::LoadNewTarget
            | OpCode::LoadImportMeta
            | OpCode::RequireObject
            | OpCode::RequireObjectCoercible
            | OpCode::SuspendGeneratorStart
            | OpCode::ThrowTypeError => {
                let _ = writeln!(out, "  {pc:04}  {:<18} r{}", op.name(), inst.a());
            }
            OpCode::FinalizeModule => {
                let mode = if inst.bx() != 0 { "partial" } else { "full" };
                let _ = writeln!(out, "  {pc:04}  {:<18} {mode}", op.name());
            }
            OpCode::NewCell => {
                let kind = if inst.bx() != 0 { "tdz" } else { "undefined" };
                let _ = writeln!(out, "  {pc:04}  {:<18} r{}, {kind}", op.name(), inst.a());
            }
            OpCode::RegisterStarExport => {
                let c = format_const(proto.constants.get(inst.bx() as usize), atoms);
                let _ = writeln!(out, "  {pc:04}  {:<18} k[{}] ({})", op.name(), inst.bx(), c);
            }
            OpCode::ImportBinding => {
                let extra = proto.code[pc + 1];
                let c = format_const(proto.constants.get(extra.prop_const_idx() as usize), atoms);
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, ns=r{}, {}",
                    op.name(),
                    inst.a(),
                    inst.b(),
                    c
                );
                pc += 1;
            }
            OpCode::RegisterReExport => {
                let extra = proto.code[pc + 1];
                let exported = format_const(proto.constants.get(inst.bx() as usize), atoms);
                let spec =
                    format_const(proto.constants.get(extra.prop_const_idx() as usize), atoms);
                let imported =
                    format_const(proto.constants.get(extra.prop_ic_slot() as usize), atoms);
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} {}, from {} as {}",
                    op.name(),
                    exported,
                    spec,
                    imported
                );
                pc += 1;
            }
            OpCode::CloseUpvalues | OpCode::LoadTdzWide | OpCode::CheckTdzWide => {
                let _ = writeln!(out, "  {pc:04}  {:<18} slot[{}]", op.name(), inst.bx());
            }
            OpCode::GetLocalWide | OpCode::SetLocalWide => {
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, slot[{}]",
                    op.name(),
                    inst.a(),
                    inst.bx()
                );
            }
            OpCode::LoadBool => {
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, {}",
                    op.name(),
                    inst.a(),
                    inst.bx() != 0
                );
            }
            OpCode::LoadSmi => {
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, {}",
                    op.name(),
                    inst.a(),
                    inst.sbx()
                );
            }
            OpCode::DeclareGlobalLexical => {
                let c = format_const(proto.constants.get(inst.bx() as usize), atoms);
                let kind = if inst.a() != 0 { "const" } else { "let" };
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} {kind}, k[{}] ({})",
                    op.name(),
                    inst.bx(),
                    c
                );
            }
            OpCode::LoadConst
            | OpCode::SetFunctionName
            | OpCode::GetGlobal
            | OpCode::GetGlobalOrUndef
            | OpCode::DeclareGlobalVar
            | OpCode::InitGlobalLexical
            | OpCode::SetGlobal
            | OpCode::DeleteProp
            | OpCode::DeleteGlobal
            | OpCode::ImportModule
            | OpCode::ExportBinding => {
                let c = format_const(proto.constants.get(inst.bx() as usize), atoms);
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, k[{}] ({})",
                    op.name(),
                    inst.a(),
                    inst.bx(),
                    c
                );
            }
            OpCode::Closure => {
                let pid = proto.nested_protos[inst.bx() as usize];
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, proto#{pid}",
                    op.name(),
                    inst.a()
                );
            }
            OpCode::Move
            | OpCode::Neg
            | OpCode::ToNumber
            | OpCode::ToString
            | OpCode::ToPropertyKey
            | OpCode::Not
            | OpCode::BitNot
            | OpCode::TypeOf
            | OpCode::ForInKeys
            | OpCode::SpreadPush
            | OpCode::CopyProps
            | OpCode::GetIterator
            | OpCode::GetAsyncIterator
            | OpCode::CallIteratorNext
            | OpCode::IteratorClose
            | OpCode::SetClassProto
            | OpCode::SetHomeObject
            | OpCode::GetSuperProp
            | OpCode::SuperConstruct
            | OpCode::Await
            | OpCode::Yield
            | OpCode::YieldStar
            | OpCode::ImportAsync
            | OpCode::InitTemplateObject
            | OpCode::GetCell
            | OpCode::SetCell
            | OpCode::InitCell => {
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, r{}",
                    op.name(),
                    inst.a(),
                    inst.b()
                );
            }
            OpCode::RestArgs => {
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, start={}",
                    op.name(),
                    inst.a(),
                    inst.b()
                );
            }
            OpCode::GetUpval | OpCode::SetUpval => {
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, uv[{}]",
                    op.name(),
                    inst.a(),
                    inst.bx()
                );
            }
            OpCode::GetProp
            | OpCode::SetProp
            | OpCode::WithHasBinding
            | OpCode::WithGetBindingValue
            | OpCode::WithSetBindingValue => {
                let extra = proto.code[pc + 1];
                let c = format_const(proto.constants.get(extra.prop_const_idx() as usize), atoms);
                let ic = extra.prop_ic_slot();
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, r{}, {}  ; ic#{ic}",
                    op.name(),
                    inst.a(),
                    inst.b(),
                    c
                );
                pc += 1;
            }
            OpCode::DefineAccessor => {
                let extra = proto.code[pc + 1];
                let kind = if extra.0 == 0 { "get" } else { "set" };
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, key=r{}, fn=r{} ({kind})",
                    op.name(),
                    inst.a(),
                    inst.b(),
                    inst.c()
                );
                pc += 1;
            }
            OpCode::NewRegExp => {
                let extra = proto.code[pc + 1];
                let pat = format_const(proto.constants.get(inst.bx() as usize), atoms);
                let flg = format_const(proto.constants.get(extra.0 as usize), atoms);
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, /{}/{}",
                    op.name(),
                    inst.a(),
                    pat,
                    flg
                );
                pc += 1;
            }
            OpCode::NewArray => {
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, start=r{}, count={}",
                    op.name(),
                    inst.a(),
                    inst.b(),
                    inst.c()
                );
            }
            OpCode::Call | OpCode::CallMethod | OpCode::Construct => {
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, callee=r{}, argc={}",
                    op.name(),
                    inst.a(),
                    inst.b(),
                    inst.c()
                );
            }
            OpCode::CallEval
            | OpCode::CallEvalSpread
            | OpCode::CallEvalMethod
            | OpCode::CallEvalMethodSpread => {
                let extra = proto.code[pc + 1];
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, callee=r{}, arg={}, eval_site={}",
                    op.name(),
                    inst.a(),
                    inst.b(),
                    inst.c(),
                    extra.prop_const_idx()
                );
                pc += 1;
            }
            OpCode::Jump
            | OpCode::JumpIfFalse
            | OpCode::JumpIfTrue
            | OpCode::JumpIfNullish
            | OpCode::JumpIfNotNullish
            | OpCode::JumpIfNotUndef => {
                let target = (pc as isize + 1) + inst.sbx() as isize;
                if op == OpCode::Jump {
                    let _ = writeln!(out, "  {pc:04}  {:<18} -> {target:04}", op.name());
                } else {
                    let _ = writeln!(
                        out,
                        "  {pc:04}  {:<18} r{} -> {target:04}",
                        op.name(),
                        inst.a()
                    );
                }
            }
            _ => {
                let _ = writeln!(
                    out,
                    "  {pc:04}  {:<18} r{}, r{}, r{}",
                    op.name(),
                    inst.a(),
                    inst.b(),
                    inst.c()
                );
            }
        }
        pc += 1;
    }
}

fn format_const(c: Option<&Constant>, atoms: &AtomTable) -> String {
    match c {
        Some(Constant::Int(i)) => format!("{i}"),
        Some(Constant::Float(f)) => format!("{f}"),
        Some(Constant::Atom(a)) => format!("{:?}", atoms.get(*a)),
        Some(Constant::BigInt(a)) => format!("{}n", atoms.get(*a)),
        None => "<invalid>".into(),
    }
}
