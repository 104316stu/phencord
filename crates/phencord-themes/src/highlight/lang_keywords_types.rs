//! Zero-allocation constant, built-in type, and SQL keyword lookup tables.

use super::super::{
   TokenKind,
   langs::LangId,
};

pub(in crate::highlight) fn is_constant(lang: LangId, w: &str) -> bool {
   match lang {
      LangId::Rust => {
         matches!(
            w,
            "true" | "false" | "self" | "Self" | "Some" | "None" | "Ok" | "Err"
         )
      },
      LangId::JavaScript | LangId::TypeScript => {
         matches!(
            w,
            "true" | "false" | "null" | "undefined" | "NaN" | "Infinity" | "this"
         )
      },
      LangId::Python => matches!(w, "True" | "False" | "None" | "self" | "cls"),
      LangId::Go => matches!(w, "true" | "false" | "nil" | "iota"),
      LangId::C | LangId::Cpp => matches!(w, "true" | "false" | "NULL" | "nullptr" | "this"),
      LangId::Java | LangId::CSharp => matches!(w, "true" | "false" | "null" | "this" | "base"),
      LangId::Json | LangId::Yaml | LangId::Toml => matches!(w, "true" | "false" | "null" | "nil"),
      LangId::Shell => matches!(w, "true" | "false"),
      LangId::Lua => matches!(w, "true" | "false" | "nil"),
      LangId::Ruby => matches!(w, "true" | "false" | "nil" | "self"),
      LangId::Php => matches!(w, "true" | "false" | "null" | "TRUE" | "FALSE" | "NULL"),
      _ => false,
   }
}

pub(in crate::highlight) fn is_type_name(lang: LangId, w: &str) -> bool {
   match lang {
      LangId::Rust => {
         matches!(
            w,
            "bool"
               | "char"
               | "str"
               | "String"
               | "Vec"
               | "Option"
               | "Result"
               | "Box"
               | "Arc"
               | "Rc"
               | "i8"
               | "i16"
               | "i32"
               | "i64"
               | "i128"
               | "isize"
               | "u8"
               | "u16"
               | "u32"
               | "u64"
               | "u128"
               | "usize"
               | "f32"
               | "f64"
         )
      },
      LangId::TypeScript => {
         matches!(
            w,
            "any"
               | "bigint"
               | "boolean"
               | "never"
               | "number"
               | "object"
               | "string"
               | "symbol"
               | "unknown"
         )
      },
      LangId::Go => {
         matches!(
            w,
            "any"
               | "bool"
               | "byte"
               | "complex64"
               | "complex128"
               | "error"
               | "float32"
               | "float64"
               | "int"
               | "int8"
               | "int16"
               | "int32"
               | "int64"
               | "rune"
               | "string"
               | "uint"
               | "uint8"
               | "uint16"
               | "uint32"
               | "uint64"
               | "uintptr"
         )
      },
      LangId::C | LangId::Cpp => {
         matches!(
            w,
            "bool"
               | "char"
               | "double"
               | "float"
               | "int"
               | "long"
               | "short"
               | "signed"
               | "size_t"
               | "ssize_t"
               | "int8_t"
               | "int16_t"
               | "int32_t"
               | "int64_t"
               | "uint8_t"
               | "uint16_t"
               | "uint32_t"
               | "uint64_t"
               | "unsigned"
               | "void"
               | "wchar_t"
         )
      },
      LangId::Java | LangId::CSharp => {
         matches!(
            w,
            "bool"
               | "boolean"
               | "byte"
               | "char"
               | "decimal"
               | "double"
               | "dynamic"
               | "float"
               | "int"
               | "long"
               | "object"
               | "sbyte"
               | "short"
               | "string"
               | "uint"
               | "ulong"
               | "ushort"
               | "void"
         )
      },
      LangId::Python => {
         matches!(
            w,
            "int" | "float" | "str" | "bytes" | "bool" | "list" | "dict" | "set" | "tuple"
         )
      },
      LangId::Php => {
         matches!(
            w,
            "int" | "float" | "string" | "bool" | "mixed" | "void" | "iterable"
         )
      },
      _ => false,
   }
}

pub(in crate::highlight) fn classify_sql(lower: &str, followed_by_paren: bool) -> TokenKind {
   if matches!(
      lower,
      "select"
         | "from"
         | "where"
         | "join"
         | "inner"
         | "left"
         | "right"
         | "full"
         | "outer"
         | "cross"
         | "on"
         | "group"
         | "by"
         | "order"
         | "having"
         | "limit"
         | "offset"
         | "union"
         | "all"
         | "distinct"
         | "insert"
         | "into"
         | "values"
         | "update"
         | "set"
         | "delete"
         | "create"
         | "alter"
         | "drop"
         | "table"
         | "index"
         | "view"
         | "primary"
         | "key"
         | "foreign"
         | "references"
         | "default"
         | "as"
         | "and"
         | "or"
         | "not"
         | "is"
         | "in"
         | "like"
         | "between"
         | "exists"
         | "case"
         | "when"
         | "then"
         | "else"
         | "end"
         | "returning"
         | "begin"
         | "commit"
         | "rollback"
         | "with"
         | "asc"
         | "desc"
         | "constraint"
         | "unique"
   ) {
      TokenKind::Keyword
   } else if matches!(lower, "true" | "false" | "null") {
      TokenKind::Constant
   } else if matches!(
      lower,
      "int"
         | "integer"
         | "bigint"
         | "smallint"
         | "text"
         | "varchar"
         | "char"
         | "boolean"
         | "bool"
         | "uuid"
         | "json"
         | "jsonb"
         | "timestamp"
         | "timestamptz"
         | "date"
         | "numeric"
         | "float"
         | "double"
         | "bytea"
   ) {
      TokenKind::TypeName
   } else if followed_by_paren {
      TokenKind::Function
   } else {
      TokenKind::Plain
   }
}
