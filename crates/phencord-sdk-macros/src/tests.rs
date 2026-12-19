//! Unit tests for `#[phencord_sdk::plugin]` and `#[derive(Settings)]` parsing
//! and validation.

use quote::quote;

use crate::{
   plugin_attr::{
      expand_plugin,
      is_valid_plugin_id,
      is_valid_tag,
      parse_grant_variant,
   },
   settings_derive::expand_settings,
};

#[test]
fn plugin_macro_accepts_valid_spec_and_emits_manifest_and_export() {
   let attr = quote! {
       id = "vcNarrator",
       name = "VcNarrator",
       description = "Announces when users join or leave voice channels.",
       authors = ["Ven"],
       tags = ["Voice", "Accessibility"],
       default_enabled = false,
       deps = ["_api/memberListDecorators"],
       needs = [Gateway, Narrator],
   };
   let item = quote! {
       #[derive(Default)]
       pub struct VcNarrator;
   };
   let tokens = expand_plugin(attr, item).expect("valid plugin macro");
   let rendered = tokens.to_string();
   assert!(rendered.contains("pub fn manifest ()"));
   assert!(rendered.contains("__phencord_wasm_export"));
   assert!(rendered.contains("export_plugin !"));
   assert!(rendered.contains("Grant :: Gateway"));
   assert!(rendered.contains("Grant :: Narrator"));
}

#[test]
fn plugin_macro_rejects_invalid_id_tag_grant_and_unknown_attr() {
   let item = quote! { pub struct Bad; };

   let bad_id = quote! {
       id = "bad id with spaces",
       name = "Bad",
       description = "x",
   };
   assert!(expand_plugin(bad_id, item.clone()).is_err());

   let empty_id = quote! {
       id = "",
       name = "Bad",
       description = "x",
   };
   assert!(expand_plugin(empty_id, item.clone()).is_err());

   let too_long = "a".repeat(65);
   assert!(!is_valid_plugin_id(&too_long));
   assert!(is_valid_plugin_id("a_b-c.d/1"));

   let bad_tag = quote! {
       id = "okPlugin",
       name = "Ok",
       description = "x",
       tags = ["NotARealTag"],
   };
   assert!(expand_plugin(bad_tag, item.clone()).is_err());
   assert!(is_valid_tag("Voice"));
   assert!(!is_valid_tag("Audio"));

   let bad_grant = quote! {
       id = "okPlugin",
       name = "Ok",
       description = "x",
       needs = [ShellExec],
   };
   assert!(expand_plugin(bad_grant, item.clone()).is_err());
   assert_eq!(
      parse_grant_variant("voice-call-idle"),
      Some("VoiceCallIdle")
   );
   assert_eq!(parse_grant_variant("VoiceCallIdle"), Some("VoiceCallIdle"));
   assert_eq!(parse_grant_variant("ShellExec"), None);

   let dup_grant = quote! {
       id = "okPlugin",
       name = "Ok",
       description = "x",
       needs = [Time, "time"],
   };
   assert!(expand_plugin(dup_grant, item.clone()).is_err());

   let unknown_attr = quote! {
       id = "okPlugin",
       name = "Ok",
       description = "x",
       bogus = true,
   };
   assert!(expand_plugin(unknown_attr, item).is_err());
}

#[test]
fn settings_derive_generates_schema_and_clamping_for_all_types() {
   let input = quote! {
       pub struct SampleSettings {
           #[setting(label = "Enabled", default = true)]
           enabled: bool,
           #[setting(key = "customText", label = "Text", default = "hi", placeholder = "say")]
           text: String,
           #[setting(
               label = "Format",
               default = "stopwatch",
               options = [("Stopwatch", "stopwatch"), ("Human", "human")]
           )]
           format: String,
           #[setting(label = "Gain", default = 2.0, min = 1.0, max = 5.0, step = 0.5, unit = "x")]
           gain: f64,
           #[setting(label = "Scale", default = 0.5, min = 0.0, max = 1.0, step = 0.1)]
           scale: f32,
           #[setting(label = "Offset", default = 0, min = -10, max = 10, step = 1)]
           offset: i64,
           #[setting(label = "Pct", default = 100, min = 0, max = 100, step = 5, unit = "%")]
           pct: u32,
       }
   };
   let tokens = expand_settings(input).expect("valid derive");
   let rendered = tokens.to_string();
   assert!(rendered.contains("read_bool"));
   assert!(rendered.contains("read_string"));
   assert!(rendered.contains("read_select"));
   assert!(rendered.contains("read_number"));
   assert!(rendered.contains("customText"));
   assert!(rendered.contains("as f32"));
   assert!(rendered.contains("as i64"));
   assert!(rendered.contains("as u32"));
}

#[test]
fn settings_derive_rejects_invalid_ranges_options_keys_and_types() {
   let inverted = quote! {
       struct Bad {
           #[setting(default = 2.0, min = 5.0, max = 1.0)]
           x: f64,
       }
   };
   assert!(expand_settings(inverted).is_err());

   let out_of_range = quote! {
       struct Bad {
           #[setting(default = 9.0, min = 1.0, max = 5.0)]
           x: f64,
       }
   };
   assert!(expand_settings(out_of_range).is_err());

   let zero_step = quote! {
       struct Bad {
           #[setting(default = 1.0, min = 0.0, max = 5.0, step = 0.0)]
           x: f64,
       }
   };
   assert!(expand_settings(zero_step).is_err());

   let bad_select_default = quote! {
       struct Bad {
           #[setting(default = "other", options = ["a", "b"])]
           mode: String,
       }
   };
   assert!(expand_settings(bad_select_default).is_err());

   let dup_key = quote! {
       struct Bad {
           #[setting(key = "same", default = true)]
           a: bool,
           #[setting(key = "same", default = false)]
           b: bool,
       }
   };
   assert!(expand_settings(dup_key).is_err());

   let bad_type = quote! {
       struct Bad {
           #[setting(default = 1)]
           items: Vec<u8>,
       }
   };
   assert!(expand_settings(bad_type).is_err());
}

#[test]
fn plugin_macro_aligns_id_dep_bounds_generics_and_hygiene() {
   for bad in [
      "..",
      "a/../b",
      "/leading",
      "trailing/",
      ".",
      "a/./b",
      "a//b",
   ] {
      assert!(!is_valid_plugin_id(bad), "should reject plugin id `{bad}`");
   }
   assert!(is_valid_plugin_id("_api/memberListDecorators"));

   let item = quote! { pub struct Bad; };
   let self_dep = quote! {
       id = "alpha",
       name = "Alpha",
       description = "x",
       deps = ["alpha"],
   };
   assert!(expand_plugin(self_dep, item.clone()).is_err());

   let bad_dep = quote! {
       id = "alpha",
       name = "Alpha",
       description = "x",
       deps = ["a/../b"],
   };
   assert!(expand_plugin(bad_dep, item.clone()).is_err());

   let dup_dep = quote! {
       id = "alpha",
       name = "Alpha",
       description = "x",
       deps = ["beta", "beta"],
   };
   assert!(expand_plugin(dup_dep, item.clone()).is_err());

   let generic_item = quote! { pub struct Bad<T>(T); };
   let valid_attr = quote! {
       id = "alpha",
       name = "Alpha",
       description = "x",
   };
   assert!(expand_plugin(valid_attr.clone(), generic_item).is_err());

   let rendered = expand_plugin(valid_attr, item).expect("valid").to_string();
   assert!(rendered.contains(":: std :: vec !"));
}

#[test]
fn settings_derive_validates_key_len_type_attrs_numeric_ranges_and_generics() {
   let long_key = "k".repeat(129);
   assert!(
      expand_settings(quote! {
          struct Bad {
              #[setting(key = #long_key, default = true)]
              flag: bool,
          }
      })
      .is_err()
   );

   assert!(
      expand_settings(quote! {
          struct Bad { #[setting(default = true, step = 1.0)] flag: bool }
      })
      .is_err()
   );
   assert!(
      expand_settings(quote! {
          struct Bad { #[setting(default = true, placeholder = "x")] flag: bool }
      })
      .is_err()
   );
   assert!(
      expand_settings(quote! {
          struct Bad { #[setting(default = true, unit = "%")] flag: bool }
      })
      .is_err()
   );
   assert!(
      expand_settings(quote! {
          struct Bad { #[setting(default = "a", unit = "s")] text: String }
      })
      .is_err()
   );
   assert!(
      expand_settings(quote! {
          struct Bad {
              #[setting(default = "a", options = ["a", "b"], placeholder = "pick")]
              mode: String,
          }
      })
      .is_err()
   );

   // Numeric target type overflow/range guards.
   assert!(
      expand_settings(quote! {
          struct Bad { #[setting(default = 0, min = -1, max = 10)] count: u32 }
      })
      .is_err()
   );
   assert!(
      expand_settings(quote! {
          struct Bad { #[setting(default = 0, min = 0, max = 5000000000)] count: u32 }
      })
      .is_err()
   );
   assert!(
      expand_settings(quote! {
          struct Bad { #[setting(default = 0.0, min = 0.0, max = 1e40)] scale: f32 }
      })
      .is_err()
   );
   assert!(
      expand_settings(quote! {
          struct Bad { #[setting(default = 0, min = 0, max = 9007199254740993)] offset: i64 }
      })
      .is_err()
   );

   assert!(
      expand_settings(quote! {
          struct Generic<T> {
              #[setting(default = true)]
              flag: bool,
              _marker: T,
          }
      })
      .is_err()
   );

   let ok = expand_settings(quote! {
       struct Good { #[setting(default = true)] flag: bool }
   })
   .expect("valid")
   .to_string();
   assert!(ok.contains(":: std :: vec :: Vec"));
   assert!(ok.contains(":: std :: vec !"));
}
