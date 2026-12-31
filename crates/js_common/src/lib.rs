#![forbid(unsafe_code)]

pub mod atom;
pub mod span;
pub mod string_util;

pub use atom::{AtomId, AtomTable, WellKnownAtoms};
pub use span::{LineCol, SourceFile, Span};
pub use string_util::{encode_js_string, EncodedJsString};
