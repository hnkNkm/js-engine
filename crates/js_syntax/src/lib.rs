#![forbid(unsafe_code)]

pub mod ast;
pub mod lexer;
pub mod parser;
pub mod token;
mod unicode_id;

pub use ast::{
    ArrayElem, AssignOp, AstArena, BinaryOp, BindingArrayElem, BindingPattern, BindingProp,
    CallArg, ClassData, ClassField, ClassMember, ClassStaticItem, ExportSpecifier, Expr, ExprId,
    ExprKind, FunctionData, ImportSpecifier, LogicalOp, ObjectProp, ParamSpec, Program,
    PropKeyKind, PropKind, Stmt, StmtId, StmtKind, SwitchCase, UnaryOp, UpdateOp, VarDeclarator,
    VarKind,
};
pub use lexer::{LexError, Lexer};
pub use parser::{parse_module, parse_program, parse_script_with_strict, ParseError, Parser};
pub use token::{Token, TokenKind};
