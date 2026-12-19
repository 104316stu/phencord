//! Unit tests for `Unindent` (`unindent`).

use phencord_sdk::testing::TestHarness;
use phencord_sdk::{Grant, Plugin, Verdict};
use serde_json::{json, Value};

use super::{unindent_codeblocks, Unindent};

#[test]
fn manifest_matches_native_spec_and_grants() {
    let manifest = <Unindent as Plugin>::manifest();
    assert_eq!(manifest.id, "unindent");
    assert_eq!(manifest.name, "Unindent");
    assert_eq!(
        manifest.description,
        "Trims leading indentation from codeblocks"
    );
    assert_eq!(manifest.authors, vec!["aerosstube"]);
    assert_eq!(manifest.tags, vec!["Chat", "Utility"]);
    assert!(!manifest.default_enabled);
    assert!(!manifest.requires_restart);
    assert!(manifest.dependencies.is_empty());
    assert_eq!(
        manifest.needs,
        vec![Grant::OutgoingMessage, Grant::EditMessage]
    );
    assert!(manifest.settings.is_empty());
}

#[test]
fn unindent_strips_common_leading_indent_on_send_and_edit() {
    let mut harness = TestHarness::<Unindent>::new();
    harness.enable().expect("enable unindent");

    let raw = "Look:\n```rust\n    fn main() {\n        println!(\"hi\");\n    }\n```\nOutside: `   keep   `";
    let expected =
        "Look:\n```rust\nfn main() {\n    println!(\"hi\");\n}\n```\nOutside: `   keep   `";

    let msg = json!({ "content": raw }).to_string();
    let Verdict::Modified(out_json) = harness.dispatch_outgoing(&msg) else {
        panic!("expected Modified verdict");
    };
    let parsed: Value = serde_json::from_str(&out_json).expect("valid json");
    assert_eq!(parsed["content"], expected);

    // Already unindented returns Pass.
    assert_eq!(harness.dispatch_outgoing(&out_json), Verdict::Pass);

    // Edit hook works identically while preserving remaining literal tabs.
    let edit = "```py\n\t\tdef f():\n\t\t\treturn 1\n```";
    assert_eq!(
        harness.dispatch_edit(edit),
        Verdict::Modified("```py\ndef f():\n\treturn 1\n```".to_owned())
    );
}

#[test]
fn unindent_preserves_literal_tabs_and_interior_tabs() {
    // Unindented block containing tabs must remain completely untouched (no
    // tab-to-space corruption).
    let unindented_tabs = "```tsv\ncol1\tcol2\nval1\tval2\n```";
    assert_eq!(unindent_codeblocks(unindented_tabs), None);

    // Pure tab indentation strips common tabs while keeping deeper tabs intact.
    let tabbed = "```go\n\t\tfunc main() {\n\t\t\tfmt.Println(\"a\tb\")\n\t\t}\n```";
    assert_eq!(
        unindent_codeblocks(tabbed).as_deref(),
        Some("```go\nfunc main() {\n\tfmt.Println(\"a\tb\")\n}\n```")
    );

    // Leading spaces with interior tabs preserve interior tabs verbatim.
    let spaces_with_inner_tab = "```txt\n    a\tb\n      c\td\n```";
    assert_eq!(
        unindent_codeblocks(spaces_with_inner_tab).as_deref(),
        Some("```txt\na\tb\n  c\td\n```")
    );

    // Mixed spaces (2) and tab (4 cols) strips 2 cols without rewriting deeper tabs.
    let mixed = "```txt\n  a\n\t\tb\n```";
    assert_eq!(
        unindent_codeblocks(mixed).as_deref(),
        Some("```txt\na\n  \tb\n```")
    );
}

#[test]
fn unindent_handles_codeblocks_inside_blockquotes() {
    // Single-line blockquote (`> `) around a fenced codeblock.
    let quoted = "> ```rust\n>     fn main() {\n>         println!(\"hi\");\n>     }\n> ```";
    assert_eq!(
        unindent_codeblocks(quoted).as_deref(),
        Some("> ```rust\n> fn main() {\n>     println!(\"hi\");\n> }\n> ```")
    );

    // Quoted codeblock with blank quoted line (`>`) and tab indentation preserved.
    let quoted_blank = "> ```py\n> \t\tdef f():\n>\n> \t\t\treturn 1\n> ```";
    assert_eq!(
        unindent_codeblocks(quoted_blank).as_deref(),
        Some("> ```py\n> def f():\n>\n> \treturn 1\n> ```")
    );

    // Nested blockquote (`> > `) around an indented codeblock.
    let nested = "> > ```js\n> >     const x = 1;\n> >       const y = 2;\n> > ```";
    assert_eq!(
        unindent_codeblocks(nested).as_deref(),
        Some("> > ```js\n> > const x = 1;\n> >   const y = 2;\n> > ```")
    );

    // Multi-line blockquote (`>>> `) continues to unindent normal body lines cleanly.
    let multi = ">>> ```rust\n    fn main() {}\n```";
    assert_eq!(
        unindent_codeblocks(multi).as_deref(),
        Some(">>> ```rust\nfn main() {}\n```")
    );
}

#[test]
fn disabled_plugin_and_invalid_json_pass_through() {
    let mut harness = TestHarness::<Unindent>::new();
    let msg = json!({ "content": "```rust\n    let x = 1;\n```" }).to_string();
    assert_eq!(harness.dispatch_outgoing(&msg), Verdict::Pass);
    assert_eq!(
        harness.dispatch_edit("```rust\n    let x = 1;\n```"),
        Verdict::Pass
    );

    harness.enable().expect("enable unindent");
    assert_eq!(harness.dispatch_outgoing("not-json"), Verdict::Pass);
    assert_eq!(
        harness.dispatch_outgoing(&json!({ "no_content": true }).to_string()),
        Verdict::Pass
    );

    harness.disable();
    assert_eq!(harness.dispatch_outgoing(&msg), Verdict::Pass);
    assert_eq!(
        harness.dispatch_edit("```rust\n    let x = 1;\n```"),
        Verdict::Pass
    );
}

#[test]
fn handles_unclosed_fence_utf8_and_non_lang_header() {
    assert_eq!(unindent_codeblocks("```rust\n    unclosed"), None);
    assert_eq!(
        unindent_codeblocks("Привет:\n```\n    код\n      ещё\n```").as_deref(),
        Some("Привет:\n```\nкод\n  ещё\n```")
    );
    assert_eq!(
        unindent_codeblocks("```    let a = 1;\n    let b = 2;\n```").as_deref(),
        Some("```let a = 1;\nlet b = 2;\n```")
    );
    assert_eq!(unindent_codeblocks("```inline```"), None);
}
