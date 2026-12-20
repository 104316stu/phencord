//! Zero-allocation per-language keyword, control-flow, type, and constant
//! lookup tables.

use super::langs::LangId;

#[path = "lang_keywords_types.rs"] mod types_sql;

pub(super) use types_sql::{
   classify_sql,
   is_constant,
   is_type_name,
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
