//! Zero-allocation per-language keyword, control-flow, type, and constant
//! lookup tables.

use super::{
   TokenKind,
   langs::LangId,
};

pub(super) fn is_control_flow(lang: LangId, w: &str) -> bool {
   match lang {
      LangId::Rust => {
         matches!(
            w,
            "if"
               | "else"
               | "match"
               | "for"
               | "in"
               | "while"
               | "loop"
               | "break"
               | "continue"
               | "return"
               | "await"
               | "try"
         )
      },
      LangId::JavaScript | LangId::TypeScript => {
         matches!(
            w,
            "if"
               | "else"
               | "switch"
               | "case"
               | "default"
               | "for"
               | "in"
               | "of"
               | "while"
               | "do"
               | "break"
               | "continue"
               | "return"
               | "throw"
               | "try"
               | "catch"
               | "finally"
               | "await"
               | "yield"
         )
      },
      LangId::Python => {
         matches!(
            w,
            "if"
               | "elif"
               | "else"
               | "for"
               | "in"
               | "while"
               | "break"
               | "continue"
               | "return"
               | "yield"
               | "try"
               | "except"
               | "finally"
               | "raise"
               | "with"
               | "as"
               | "match"
               | "case"
               | "pass"
               | "await"
         )
      },
      LangId::Go => {
         matches!(
            w,
            "if"
               | "else"
               | "switch"
               | "case"
               | "default"
               | "select"
               | "for"
               | "range"
               | "break"
               | "continue"
               | "return"
               | "goto"
               | "fallthrough"
               | "defer"
               | "go"
         )
      },
      LangId::C | LangId::Cpp => {
         matches!(
            w,
            "if"
               | "else"
               | "switch"
               | "case"
               | "default"
               | "for"
               | "while"
               | "do"
               | "break"
               | "continue"
               | "return"
               | "goto"
               | "try"
               | "catch"
               | "throw"
               | "co_await"
               | "co_return"
               | "co_yield"
         )
      },
      LangId::Java | LangId::CSharp => {
         matches!(
            w,
            "if"
               | "else"
               | "switch"
               | "case"
               | "default"
               | "for"
               | "foreach"
               | "in"
               | "while"
               | "do"
               | "break"
               | "continue"
               | "return"
               | "throw"
               | "try"
               | "catch"
               | "finally"
               | "yield"
               | "await"
               | "when"
         )
      },
      LangId::Shell => {
         matches!(
            w,
            "if"
               | "then"
               | "elif"
               | "else"
               | "fi"
               | "for"
               | "in"
               | "do"
               | "done"
               | "while"
               | "until"
               | "case"
               | "esac"
               | "break"
               | "continue"
               | "return"
               | "exit"
         )
      },
      LangId::Lua => {
         matches!(
            w,
            "if"
               | "then"
               | "elseif"
               | "else"
               | "end"
               | "for"
               | "in"
               | "while"
               | "do"
               | "repeat"
               | "until"
               | "break"
               | "return"
               | "goto"
         )
      },
      LangId::Ruby => {
         matches!(
            w,
            "if"
               | "elsif"
               | "else"
               | "unless"
               | "case"
               | "when"
               | "while"
               | "until"
               | "for"
               | "in"
               | "do"
               | "end"
               | "break"
               | "next"
               | "redo"
               | "return"
               | "yield"
               | "begin"
               | "rescue"
               | "ensure"
               | "raise"
               | "retry"
         )
      },
      LangId::Php => {
         matches!(
            w,
            "if"
               | "elseif"
               | "else"
               | "endif"
               | "switch"
               | "case"
               | "default"
               | "match"
               | "for"
               | "foreach"
               | "as"
               | "while"
               | "do"
               | "break"
               | "continue"
               | "return"
               | "throw"
               | "try"
               | "catch"
               | "finally"
               | "yield"
         )
      },
      _ => false,
   }
}

pub(super) fn is_keyword(lang: LangId, w: &str) -> bool {
   match lang {
      LangId::Rust => {
         matches!(
            w,
            "as"
               | "async"
               | "const"
               | "crate"
               | "dyn"
               | "enum"
               | "extern"
               | "fn"
               | "impl"
               | "let"
               | "mod"
               | "move"
               | "mut"
               | "pub"
               | "ref"
               | "static"
               | "struct"
               | "super"
               | "trait"
               | "type"
               | "unsafe"
               | "use"
               | "where"
         )
      },
      LangId::JavaScript | LangId::TypeScript => {
         matches!(
            w,
            "async"
               | "class"
               | "const"
               | "debugger"
               | "declare"
               | "delete"
               | "enum"
               | "export"
               | "extends"
               | "from"
               | "function"
               | "get"
               | "implements"
               | "import"
               | "instanceof"
               | "interface"
               | "keyof"
               | "let"
               | "namespace"
               | "new"
               | "private"
               | "protected"
               | "public"
               | "readonly"
               | "satisfies"
               | "set"
               | "static"
               | "super"
               | "type"
               | "typeof"
               | "var"
               | "void"
         )
      },
      LangId::Python => {
         matches!(
            w,
            "and"
               | "assert"
               | "async"
               | "class"
               | "def"
               | "del"
               | "from"
               | "global"
               | "import"
               | "is"
               | "lambda"
               | "nonlocal"
               | "not"
               | "or"
               | "type"
         )
      },
      LangId::Go => {
         matches!(
            w,
            "chan"
               | "const"
               | "func"
               | "import"
               | "interface"
               | "map"
               | "package"
               | "struct"
               | "type"
               | "var"
         )
      },
      LangId::C | LangId::Cpp => {
         matches!(
            w,
            "alignas"
               | "alignof"
               | "auto"
               | "class"
               | "const"
               | "consteval"
               | "constexpr"
               | "decltype"
               | "delete"
               | "enum"
               | "explicit"
               | "extern"
               | "friend"
               | "inline"
               | "mutable"
               | "namespace"
               | "new"
               | "noexcept"
               | "operator"
               | "override"
               | "private"
               | "protected"
               | "public"
               | "register"
               | "restrict"
               | "sizeof"
               | "static"
               | "static_assert"
               | "struct"
               | "template"
               | "typedef"
               | "typename"
               | "union"
               | "using"
               | "virtual"
               | "volatile"
         )
      },
      LangId::Java | LangId::CSharp => {
         matches!(
            w,
            "abstract"
               | "class"
               | "const"
               | "delegate"
               | "enum"
               | "event"
               | "extends"
               | "final"
               | "implements"
               | "import"
               | "instanceof"
               | "interface"
               | "internal"
               | "let"
               | "namespace"
               | "native"
               | "new"
               | "operator"
               | "override"
               | "package"
               | "partial"
               | "private"
               | "protected"
               | "public"
               | "readonly"
               | "record"
               | "sealed"
               | "static"
               | "struct"
               | "super"
               | "synchronized"
               | "using"
               | "var"
               | "virtual"
               | "volatile"
         )
      },
      LangId::Shell => {
         matches!(
            w,
            "alias"
               | "declare"
               | "export"
               | "function"
               | "local"
               | "readonly"
               | "set"
               | "shift"
               | "source"
               | "typeset"
               | "unset"
         )
      },
      LangId::Css => {
         matches!(
            w,
            "and" | "not" | "or" | "only" | "important" | "from" | "to"
         )
      },
      LangId::Lua => matches!(w, "and" | "function" | "local" | "not" | "or"),
      LangId::Ruby => {
         matches!(
            w,
            "alias"
               | "and"
               | "attr_accessor"
               | "attr_reader"
               | "attr_writer"
               | "class"
               | "def"
               | "defined?"
               | "include"
               | "extend"
               | "module"
               | "not"
               | "or"
               | "private"
               | "protected"
               | "public"
               | "require"
               | "require_relative"
               | "super"
         )
      },
      LangId::Php => {
         matches!(
            w,
            "abstract"
               | "array"
               | "class"
               | "clone"
               | "const"
               | "echo"
               | "enum"
               | "extends"
               | "final"
               | "fn"
               | "function"
               | "global"
               | "implements"
               | "include"
               | "instanceof"
               | "interface"
               | "namespace"
               | "new"
               | "private"
               | "protected"
               | "public"
               | "readonly"
               | "require"
               | "require_once"
               | "static"
               | "trait"
               | "use"
               | "var"
         )
      },
      _ => false,
   }
}

pub(super) fn is_constant(lang: LangId, w: &str) -> bool {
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

pub(super) fn is_type_name(lang: LangId, w: &str) -> bool {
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

pub(super) fn classify_sql(lower: &str, followed_by_paren: bool) -> TokenKind {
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
