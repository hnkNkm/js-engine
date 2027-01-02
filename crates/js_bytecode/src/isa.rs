#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpCode {
    LoadUndefined = 0,
    LoadNull = 1,
    LoadBool = 2,
    LoadTdz = 3,
    LoadSmi = 4,
    LoadConst = 5,
    Move = 6,
    LoadThis = 7,

    CheckTdz = 8,
    GetUpval = 9,
    SetUpval = 10,
    CloseUpvalues = 11,
    GetGlobal = 12,
    SetGlobal = 13,
    Closure = 14,

    Add = 15,
    Sub = 16,
    Mul = 17,
    Div = 18,
    Mod = 19,
    Pow = 20,
    Neg = 21,
    ToNumber = 22,
    ToString = 23,
    Not = 24,
    BitNot = 25,
    TypeOf = 26,

    BitAnd = 27,
    BitOr = 28,
    BitXor = 29,
    Shl = 30,
    Shr = 31,
    UShr = 32,

    Eq = 33,
    NotEq = 34,
    StrictEq = 35,
    StrictNotEq = 36,
    Lt = 37,
    Le = 38,
    Gt = 39,
    Ge = 40,
    In = 41,
    InstanceOf = 42,

    NewObject = 43,
    NewArray = 44,
    GetProp = 45,
    SetProp = 46,
    GetElem = 47,
    SetElem = 48,
    DeleteProp = 49,
    DeleteElem = 50,
    DefineAccessor = 51,
    DefineMethod = 52,
    CopyProps = 53,
    ForInKeys = 54,

    // ES6+ Spread, Rest, Iterators, Classes, Async
    RestArgs = 55,
    SpreadPush = 56,
    GetIterator = 57,
    IteratorNext = 58,
    SetClassProto = 59,
    GetSuperProp = 60,
    SuperConstruct = 61,
    Await = 62,

    Jump = 63,
    JumpIfFalse = 64,
    JumpIfTrue = 65,
    JumpIfNullish = 66,
    JumpIfNotNullish = 67,
    JumpIfNotUndef = 68,
    Throw = 69,
    Call = 70,
    CallMethod = 71,
    Construct = 72,
    CallSpread = 73,
    CallMethodSpread = 74,
    ConstructSpread = 75,
    Return = 76,
    NewRegExp = 77,
    ImportModule = 78,
    ExportBinding = 79,
    LoadArguments = 80,
    Yield = 81,
    ImportAsync = 82,
    InitTemplateObject = 83,
    GetGlobalOrUndef = 84,
    DeclareGlobalVar = 85,
    GetLocalWide = 86,
    SetLocalWide = 87,
    LoadTdzWide = 88,
    CheckTdzWide = 89,
    LoadNewTarget = 90,
    LoadImportMeta = 91,
    DeclareGlobalLexical = 92,
    InitGlobalLexical = 93,
    DeleteGlobal = 94,
    NewCell = 95,
    GetCell = 96,
    SetCell = 97,
    InitCell = 98,
    ImportBinding = 99,
    RegisterReExport = 100,
    RegisterStarExport = 101,
    FinalizeModule = 102,
    GetAsyncIterator = 103,
    CallIteratorNext = 104,
    RequireObject = 105,
    IteratorClose = 106,
    RequireObjectCoercible = 107,
    SetFunctionName = 108,
    YieldStar = 109,
    SuspendGeneratorStart = 110,
    ThrowTypeError = 111,
    LoadCallee = 112,
    WithHasBinding = 113,
    ToObject = 114,
    WithGetBindingValue = 115,
    WithSetBindingValue = 116,
    SetHomeObject = 117,
    ToPropertyKey = 118,
    CallEval = 119,
    CallEvalSpread = 120,
    CallEvalMethod = 121,
    CallEvalMethodSpread = 122,
}

impl OpCode {
    #[inline]
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::LoadUndefined,
            1 => Self::LoadNull,
            2 => Self::LoadBool,
            3 => Self::LoadTdz,
            4 => Self::LoadSmi,
            5 => Self::LoadConst,
            6 => Self::Move,
            7 => Self::LoadThis,
            8 => Self::CheckTdz,
            9 => Self::GetUpval,
            10 => Self::SetUpval,
            11 => Self::CloseUpvalues,
            12 => Self::GetGlobal,
            13 => Self::SetGlobal,
            14 => Self::Closure,
            15 => Self::Add,
            16 => Self::Sub,
            17 => Self::Mul,
            18 => Self::Div,
            19 => Self::Mod,
            20 => Self::Pow,
            21 => Self::Neg,
            22 => Self::ToNumber,
            23 => Self::ToString,
            24 => Self::Not,
            25 => Self::BitNot,
            26 => Self::TypeOf,
            27 => Self::BitAnd,
            28 => Self::BitOr,
            29 => Self::BitXor,
            30 => Self::Shl,
            31 => Self::Shr,
            32 => Self::UShr,
            33 => Self::Eq,
            34 => Self::NotEq,
            35 => Self::StrictEq,
            36 => Self::StrictNotEq,
            37 => Self::Lt,
            38 => Self::Le,
            39 => Self::Gt,
            40 => Self::Ge,
            41 => Self::In,
            42 => Self::InstanceOf,
            43 => Self::NewObject,
            44 => Self::NewArray,
            45 => Self::GetProp,
            46 => Self::SetProp,
            47 => Self::GetElem,
            48 => Self::SetElem,
            49 => Self::DeleteProp,
            50 => Self::DeleteElem,
            51 => Self::DefineAccessor,
            52 => Self::DefineMethod,
            53 => Self::CopyProps,
            54 => Self::ForInKeys,
            55 => Self::RestArgs,
            56 => Self::SpreadPush,
            57 => Self::GetIterator,
            58 => Self::IteratorNext,
            59 => Self::SetClassProto,
            60 => Self::GetSuperProp,
            61 => Self::SuperConstruct,
            62 => Self::Await,
            63 => Self::Jump,
            64 => Self::JumpIfFalse,
            65 => Self::JumpIfTrue,
            66 => Self::JumpIfNullish,
            67 => Self::JumpIfNotNullish,
            68 => Self::JumpIfNotUndef,
            69 => Self::Throw,
            70 => Self::Call,
            71 => Self::CallMethod,
            72 => Self::Construct,
            73 => Self::CallSpread,
            74 => Self::CallMethodSpread,
            75 => Self::ConstructSpread,
            76 => Self::Return,
            77 => Self::NewRegExp,
            78 => Self::ImportModule,
            79 => Self::ExportBinding,
            80 => Self::LoadArguments,
            81 => Self::Yield,
            82 => Self::ImportAsync,
            83 => Self::InitTemplateObject,
            84 => Self::GetGlobalOrUndef,
            85 => Self::DeclareGlobalVar,
            86 => Self::GetLocalWide,
            87 => Self::SetLocalWide,
            88 => Self::LoadTdzWide,
            89 => Self::CheckTdzWide,
            90 => Self::LoadNewTarget,
            91 => Self::LoadImportMeta,
            92 => Self::DeclareGlobalLexical,
            93 => Self::InitGlobalLexical,
            94 => Self::DeleteGlobal,
            95 => Self::NewCell,
            96 => Self::GetCell,
            97 => Self::SetCell,
            98 => Self::InitCell,
            99 => Self::ImportBinding,
            100 => Self::RegisterReExport,
            101 => Self::RegisterStarExport,
            102 => Self::FinalizeModule,
            103 => Self::GetAsyncIterator,
            104 => Self::CallIteratorNext,
            105 => Self::RequireObject,
            106 => Self::IteratorClose,
            107 => Self::RequireObjectCoercible,
            108 => Self::SetFunctionName,
            109 => Self::YieldStar,
            110 => Self::SuspendGeneratorStart,
            111 => Self::ThrowTypeError,
            112 => Self::LoadCallee,
            113 => Self::WithHasBinding,
            114 => Self::ToObject,
            115 => Self::WithGetBindingValue,
            116 => Self::WithSetBindingValue,
            117 => Self::SetHomeObject,
            118 => Self::ToPropertyKey,
            119 => Self::CallEval,
            120 => Self::CallEvalSpread,
            121 => Self::CallEvalMethod,
            122 => Self::CallEvalMethodSpread,
            _ => return None,
        })
    }

    #[inline]
    pub fn name(self) -> &'static str {
        match self {
            Self::LoadUndefined => "LOAD_UNDEF",
            Self::LoadNull => "LOAD_NULL",
            Self::LoadBool => "LOAD_BOOL",
            Self::LoadTdz => "LOAD_TDZ",
            Self::LoadSmi => "LOAD_SMI",
            Self::LoadConst => "LOAD_CONST",
            Self::Move => "MOVE",
            Self::LoadThis => "LOAD_THIS",
            Self::CheckTdz => "CHECK_TDZ",
            Self::GetUpval => "GET_UPVAL",
            Self::SetUpval => "SET_UPVAL",
            Self::CloseUpvalues => "CLOSE_UPVALS",
            Self::GetGlobal => "GET_GLOBAL",
            Self::SetGlobal => "SET_GLOBAL",
            Self::Closure => "CLOSURE",
            Self::Add => "ADD",
            Self::Sub => "SUB",
            Self::Mul => "MUL",
            Self::Div => "DIV",
            Self::Mod => "MOD",
            Self::Pow => "POW",
            Self::Neg => "NEG",
            Self::ToNumber => "TO_NUMBER",
            Self::ToString => "TO_STRING",
            Self::Not => "NOT",
            Self::BitNot => "BIT_NOT",
            Self::TypeOf => "TYPEOF",
            Self::BitAnd => "BIT_AND",
            Self::BitOr => "BIT_OR",
            Self::BitXor => "BIT_XOR",
            Self::Shl => "SHL",
            Self::Shr => "SHR",
            Self::UShr => "USHR",
            Self::Eq => "EQ",
            Self::NotEq => "NOT_EQ",
            Self::StrictEq => "STRICT_EQ",
            Self::StrictNotEq => "STRICT_NOT_EQ",
            Self::Lt => "LT",
            Self::Le => "LE",
            Self::Gt => "GT",
            Self::Ge => "GE",
            Self::In => "IN",
            Self::InstanceOf => "INSTANCEOF",
            Self::NewObject => "NEW_OBJ",
            Self::NewArray => "NEW_ARRAY",
            Self::GetProp => "GET_PROP",
            Self::SetProp => "SET_PROP",
            Self::GetElem => "GET_ELEM",
            Self::SetElem => "SET_ELEM",
            Self::DeleteProp => "DELETE_PROP",
            Self::DeleteElem => "DELETE_ELEM",
            Self::DefineAccessor => "DEFINE_ACCESSOR",
            Self::DefineMethod => "DEFINE_METHOD",
            Self::CopyProps => "COPY_PROPS",
            Self::ForInKeys => "FOR_IN_KEYS",
            Self::RestArgs => "REST_ARGS",
            Self::SpreadPush => "SPREAD_PUSH",
            Self::GetIterator => "GET_ITERATOR",
            Self::IteratorNext => "ITER_NEXT",
            Self::SetClassProto => "SET_CLASS_PROTO",
            Self::GetSuperProp => "GET_SUPER_PROP",
            Self::SuperConstruct => "SUPER_CONSTRUCT",
            Self::Await => "AWAIT",
            Self::Jump => "JUMP",
            Self::JumpIfFalse => "JMP_IF_FALSE",
            Self::JumpIfTrue => "JMP_IF_TRUE",
            Self::JumpIfNullish => "JMP_IF_NULLISH",
            Self::JumpIfNotNullish => "JMP_IF_NOT_NULLISH",
            Self::JumpIfNotUndef => "JMP_IF_NOT_UNDEF",
            Self::Throw => "THROW",
            Self::Call => "CALL",
            Self::CallMethod => "CALL_METHOD",
            Self::Construct => "CONSTRUCT",
            Self::CallSpread => "CALL_SPREAD",
            Self::CallMethodSpread => "CALL_METHOD_SPREAD",
            Self::ConstructSpread => "CONSTRUCT_SPREAD",
            Self::CallEval => "CALL_EVAL",
            Self::CallEvalSpread => "CALL_EVAL_SPREAD",
            Self::CallEvalMethod => "CALL_EVAL_METHOD",
            Self::CallEvalMethodSpread => "CALL_EVAL_METHOD_SPREAD",
            Self::Return => "RETURN",
            Self::NewRegExp => "NEW_REGEXP",
            Self::ImportModule => "IMPORT_MODULE",
            Self::ExportBinding => "EXPORT_BINDING",
            Self::LoadArguments => "LOAD_ARGUMENTS",
            Self::Yield => "YIELD",
            Self::ImportAsync => "IMPORT_ASYNC",
            Self::InitTemplateObject => "INIT_TEMPLATE_OBJ",
            Self::GetGlobalOrUndef => "GET_GLOBAL_OR_UNDEF",
            Self::DeclareGlobalVar => "DECLARE_GLOBAL_VAR",
            Self::GetLocalWide => "GET_LOCAL_WIDE",
            Self::SetLocalWide => "SET_LOCAL_WIDE",
            Self::LoadTdzWide => "LOAD_TDZ_WIDE",
            Self::CheckTdzWide => "CHECK_TDZ_WIDE",
            Self::LoadNewTarget => "LOAD_NEW_TARGET",
            Self::LoadImportMeta => "LOAD_IMPORT_META",
            Self::DeclareGlobalLexical => "DECLARE_GLOBAL_LEXICAL",
            Self::InitGlobalLexical => "INIT_GLOBAL_LEXICAL",
            Self::DeleteGlobal => "DELETE_GLOBAL",
            Self::NewCell => "NEW_CELL",
            Self::GetCell => "GET_CELL",
            Self::SetCell => "SET_CELL",
            Self::InitCell => "INIT_CELL",
            Self::ImportBinding => "IMPORT_BINDING",
            Self::RegisterReExport => "REGISTER_REEXPORT",
            Self::RegisterStarExport => "REGISTER_STAR_EXPORT",
            Self::FinalizeModule => "FINALIZE_MODULE",
            Self::GetAsyncIterator => "GET_ASYNC_ITERATOR",
            Self::CallIteratorNext => "CALL_ITER_NEXT",
            Self::RequireObject => "REQUIRE_OBJECT",
            Self::IteratorClose => "ITER_CLOSE",
            Self::RequireObjectCoercible => "REQUIRE_OBJECT_COERCIBLE",
            Self::SetFunctionName => "SET_FUNCTION_NAME",
            Self::YieldStar => "YIELD_STAR",
            Self::SuspendGeneratorStart => "SUSPEND_GEN_START",
            Self::ThrowTypeError => "THROW_TYPE_ERROR",
            Self::LoadCallee => "LOAD_CALLEE",
            Self::WithHasBinding => "WITH_HAS_BINDING",
            Self::ToObject => "TO_OBJECT",
            Self::WithGetBindingValue => "WITH_GET_BINDING_VALUE",
            Self::WithSetBindingValue => "WITH_SET_BINDING_VALUE",
            Self::SetHomeObject => "SET_HOME_OBJECT",
            Self::ToPropertyKey => "TO_PROPERTY_KEY",
        }
    }
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instruction(pub u32);

impl Instruction {
    #[inline]
    pub const fn abc(op: OpCode, a: u8, b: u8, c: u8) -> Self {
        Self(((op as u32) << 24) | ((a as u32) << 16) | ((b as u32) << 8) | (c as u32))
    }

    #[inline]
    pub const fn abx(op: OpCode, a: u8, bx: u16) -> Self {
        Self(((op as u32) << 24) | ((a as u32) << 16) | (bx as u32))
    }

    #[inline]
    pub const fn asbx(op: OpCode, a: u8, sbx: i16) -> Self {
        Self::abx(op, a, sbx as u16)
    }

    #[inline]
    pub const fn prop_extra(const_idx: u16, ic_slot: u16) -> Self {
        Self(((const_idx as u32) << 16) | (ic_slot as u32))
    }

    #[inline]
    pub fn op(self) -> OpCode {
        OpCode::from_u8((self.0 >> 24) as u8).expect("invalid opcode byte")
    }

    #[inline]
    pub const fn a(self) -> u8 {
        ((self.0 >> 16) & 0xFF) as u8
    }

    #[inline]
    pub const fn b(self) -> u8 {
        ((self.0 >> 8) & 0xFF) as u8
    }

    #[inline]
    pub const fn c(self) -> u8 {
        (self.0 & 0xFF) as u8
    }

    #[inline]
    pub const fn bx(self) -> u16 {
        (self.0 & 0xFFFF) as u16
    }

    #[inline]
    pub const fn sbx(self) -> i16 {
        self.bx() as i16
    }

    #[inline]
    pub const fn prop_const_idx(self) -> u16 {
        (self.0 >> 16) as u16
    }

    #[inline]
    pub const fn prop_ic_slot(self) -> u16 {
        (self.0 & 0xFFFF) as u16
    }
}

#[cfg(test)]
mod tests {
    use super::{Instruction, OpCode};

    #[test]
    fn encodes_and_decodes_abc_abx_asbx_boundaries() {
        let inst = Instruction::abc(OpCode::Call, 0, 0, 0);
        assert_eq!(inst.op(), OpCode::Call);
        assert_eq!((inst.a(), inst.b(), inst.c()), (0, 0, 0));
        assert_eq!(inst.bx(), 0);
        assert_eq!(inst.sbx(), 0);

        let inst = Instruction::abc(OpCode::Call, 255, 128, 7);
        assert_eq!(inst.op(), OpCode::Call);
        assert_eq!((inst.a(), inst.b(), inst.c()), (255, 128, 7));
        assert_eq!(inst.bx(), 0x8007);
        assert_eq!(inst.sbx(), 0x8007u16 as i16);

        let inst = Instruction::abc(OpCode::GetElem, 1, 2, 3);
        assert_eq!(inst.op(), OpCode::GetElem);
        assert_eq!(inst.bx(), 0x0203);
        assert_eq!(inst.sbx(), 0x0203);

        let inst = Instruction::abx(OpCode::LoadConst, 200, 0);
        assert_eq!(inst.op(), OpCode::LoadConst);
        assert_eq!(inst.a(), 200);
        assert_eq!(inst.bx(), 0);
        assert_eq!(inst.sbx(), 0);

        let inst = Instruction::abx(OpCode::LoadConst, 17, u16::MAX);
        assert_eq!(inst.op(), OpCode::LoadConst);
        assert_eq!(inst.a(), 17);
        assert_eq!(inst.bx(), u16::MAX);
        assert_eq!(inst.sbx(), -1);

        let inst = Instruction::asbx(OpCode::Jump, 3, i16::MIN);
        assert_eq!(inst.op(), OpCode::Jump);
        assert_eq!(inst.a(), 3);
        assert_eq!(inst.sbx(), i16::MIN);
        assert_eq!(inst.bx(), 0x8000);

        let inst = Instruction::asbx(OpCode::Jump, 3, i16::MAX);
        assert_eq!(inst.op(), OpCode::Jump);
        assert_eq!(inst.a(), 3);
        assert_eq!(inst.sbx(), i16::MAX);
        assert_eq!(inst.bx(), 0x7FFF);

        let inst = Instruction::asbx(OpCode::Jump, 3, -2);
        assert_eq!(inst.sbx(), -2);
        assert_eq!(inst.bx(), 0xFFFE);
    }

    #[test]
    fn encodes_prop_extra_const_and_ic_slots() {
        let extra = Instruction::prop_extra(0, 0);
        assert_eq!(extra.prop_const_idx(), 0);
        assert_eq!(extra.prop_ic_slot(), 0);

        let extra = Instruction::prop_extra(u16::MAX, u16::MAX);
        assert_eq!(extra.prop_const_idx(), u16::MAX);
        assert_eq!(extra.prop_ic_slot(), u16::MAX);

        let extra = Instruction::prop_extra(0x1234, 0xABCD);
        assert_eq!(extra.prop_const_idx(), 0x1234);
        assert_eq!(extra.prop_ic_slot(), 0xABCD);
        assert_eq!(extra.0, 0x1234_ABCD);
    }

    #[test]
    fn opcode_from_u8_and_name_cover_all_defined_values() {
        assert_eq!(OpCode::from_u8(0), Some(OpCode::LoadUndefined));
        assert_eq!(OpCode::from_u8(83), Some(OpCode::InitTemplateObject));
        assert_eq!(OpCode::from_u8(91), Some(OpCode::LoadImportMeta));
        assert_eq!(OpCode::from_u8(92), Some(OpCode::DeclareGlobalLexical));
        assert_eq!(OpCode::from_u8(93), Some(OpCode::InitGlobalLexical));
        assert_eq!(OpCode::from_u8(94), Some(OpCode::DeleteGlobal));
        assert_eq!(OpCode::from_u8(95), Some(OpCode::NewCell));
        assert_eq!(OpCode::from_u8(102), Some(OpCode::FinalizeModule));
        assert_eq!(OpCode::from_u8(103), Some(OpCode::GetAsyncIterator));
        assert_eq!(OpCode::from_u8(104), Some(OpCode::CallIteratorNext));
        assert_eq!(OpCode::from_u8(105), Some(OpCode::RequireObject));
        assert_eq!(OpCode::from_u8(106), Some(OpCode::IteratorClose));
        assert_eq!(OpCode::from_u8(107), Some(OpCode::RequireObjectCoercible));
        assert_eq!(OpCode::from_u8(108), Some(OpCode::SetFunctionName));
        assert_eq!(OpCode::from_u8(109), Some(OpCode::YieldStar));
        assert_eq!(OpCode::from_u8(110), Some(OpCode::SuspendGeneratorStart));
        assert_eq!(OpCode::from_u8(111), Some(OpCode::ThrowTypeError));
        assert_eq!(OpCode::from_u8(112), Some(OpCode::LoadCallee));
        assert_eq!(OpCode::from_u8(113), Some(OpCode::WithHasBinding));
        assert_eq!(OpCode::from_u8(114), Some(OpCode::ToObject));
        assert_eq!(OpCode::from_u8(115), Some(OpCode::WithGetBindingValue));
        assert_eq!(OpCode::from_u8(116), Some(OpCode::WithSetBindingValue));
        assert_eq!(OpCode::from_u8(117), Some(OpCode::SetHomeObject));
        assert_eq!(OpCode::from_u8(118), Some(OpCode::ToPropertyKey));
        assert_eq!(OpCode::from_u8(119), Some(OpCode::CallEval));
        assert_eq!(OpCode::from_u8(120), Some(OpCode::CallEvalSpread));
        assert_eq!(OpCode::from_u8(121), Some(OpCode::CallEvalMethod));
        assert_eq!(OpCode::from_u8(122), Some(OpCode::CallEvalMethodSpread));
        assert_eq!(OpCode::from_u8(123), None);
        assert_eq!(OpCode::from_u8(255), None);

        for v in 0..=122u8 {
            let op = OpCode::from_u8(v).expect("opcode byte should decode");
            assert_eq!(op as u8, v);
            assert!(!op.name().is_empty());
        }

        assert_eq!(OpCode::LoadUndefined.name(), "LOAD_UNDEF");
        assert_eq!(OpCode::GetProp.name(), "GET_PROP");
        assert_eq!(OpCode::SetGlobal.name(), "SET_GLOBAL");
        assert_eq!(OpCode::JumpIfNotUndef.name(), "JMP_IF_NOT_UNDEF");
        assert_eq!(OpCode::InitTemplateObject.name(), "INIT_TEMPLATE_OBJ");
        assert_eq!(OpCode::InitGlobalLexical.name(), "INIT_GLOBAL_LEXICAL");
        assert_eq!(OpCode::DeleteGlobal.name(), "DELETE_GLOBAL");
        assert_eq!(OpCode::NewCell.name(), "NEW_CELL");
        assert_eq!(OpCode::GetCell.name(), "GET_CELL");
        assert_eq!(OpCode::SetCell.name(), "SET_CELL");
        assert_eq!(OpCode::InitCell.name(), "INIT_CELL");
        assert_eq!(OpCode::ImportBinding.name(), "IMPORT_BINDING");
        assert_eq!(OpCode::RegisterReExport.name(), "REGISTER_REEXPORT");
        assert_eq!(OpCode::RegisterStarExport.name(), "REGISTER_STAR_EXPORT");
        assert_eq!(OpCode::FinalizeModule.name(), "FINALIZE_MODULE");
        assert_eq!(OpCode::GetAsyncIterator.name(), "GET_ASYNC_ITERATOR");
        assert_eq!(OpCode::CallIteratorNext.name(), "CALL_ITER_NEXT");
        assert_eq!(OpCode::RequireObject.name(), "REQUIRE_OBJECT");
        assert_eq!(OpCode::IteratorClose.name(), "ITER_CLOSE");
        assert_eq!(
            OpCode::RequireObjectCoercible.name(),
            "REQUIRE_OBJECT_COERCIBLE"
        );
        assert_eq!(OpCode::SetFunctionName.name(), "SET_FUNCTION_NAME");
    }
}
