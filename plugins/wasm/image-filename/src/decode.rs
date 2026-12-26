//! Streaming bounded serde decoders for `imageFilename` (no
//! `#[serde(untagged)]` DOM).

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::deserialize_opt_id;
use serde::{
   Deserialize,
   Deserializer,
   de::{
      IgnoredAny,
      SeqAccess,
      Visitor,
   },
};

pub const MAX_MEDIA_PER_MSG: usize = 16;

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessagePayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:          Option<String>,
   #[serde(default, deserialize_with = "deserialize_opt_bounded_attachments")]
   pub(crate) attachments: Option<Vec<AttachmentPayload>>,
   #[serde(default, deserialize_with = "deserialize_opt_bounded_embeds")]
   pub(crate) embeds:      Option<Vec<EmbedPayload>>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct AttachmentPayload {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   pub(crate) id:           Option<String>,
   #[serde(default)]
   pub(crate) filename:     Option<String>,
   #[serde(default)]
   pub(crate) url:          Option<String>,
   #[serde(default)]
   pub(crate) proxy_url:    Option<String>,
   #[serde(default)]
   pub(crate) content_type: Option<String>,
   #[serde(default)]
   pub(crate) width:        Option<u32>,
   #[serde(default)]
   pub(crate) height:       Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct EmbedPayload {
   #[serde(default, rename = "type")]
   pub(crate) kind:      Option<String>,
   #[serde(default)]
   pub(crate) url:       Option<String>,
   #[serde(default)]
   pub(crate) image:     Option<EmbedMedia>,
   #[serde(default)]
   pub(crate) thumbnail: Option<EmbedMedia>,
   #[serde(default)]
   pub(crate) video:     Option<EmbedMedia>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct EmbedMedia {
   #[serde(default)]
   pub(crate) url:       Option<String>,
   #[serde(default)]
   pub(crate) proxy_url: Option<String>,
   #[serde(default)]
   pub(crate) width:     Option<u32>,
   #[serde(default)]
   pub(crate) height:    Option<u32>,
}

fn read_bounded_seq<'de, T, A>(mut seq: A, cap: usize) -> Result<Vec<T>, A::Error>
where
   T: Deserialize<'de>,
   A: SeqAccess<'de>,
{
   let hint = seq.size_hint().unwrap_or(0).min(cap);
   let mut out = Vec::with_capacity(hint);
   while out.len() < cap {
      match seq.next_element::<T>()? {
         Some(item) => out.push(item),
         None => return Ok(out),
      }
   }
   while seq.next_element::<IgnoredAny>()?.is_some() {}
   Ok(out)
}

fn deserialize_opt_bounded_seq<'de, T, D>(
   deserializer: D,
   cap: usize,
) -> Result<Option<Vec<T>>, D::Error>
where
   T: Deserialize<'de>,
   D: Deserializer<'de>,
{
   struct OptSeqVisitor<T>(std::marker::PhantomData<T>, usize);

   impl<'de, T: Deserialize<'de>> Visitor<'de> for OptSeqVisitor<T> {
      type Value = Option<Vec<T>>;

      fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
         f.write_str("a sequence or null")
      }

      fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
         Ok(None)
      }

      fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
         struct BoundedVisitor<T>(std::marker::PhantomData<T>, usize);

         impl<'de, T: Deserialize<'de>> Visitor<'de> for BoundedVisitor<T> {
            type Value = Vec<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
               f.write_str("a sequence")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
               read_bounded_seq(seq, self.1)
            }
         }

         d.deserialize_seq(BoundedVisitor(std::marker::PhantomData, self.1))
            .map(Some)
      }
   }

   deserializer.deserialize_option(OptSeqVisitor(std::marker::PhantomData, cap))
}

fn deserialize_opt_bounded_attachments<'de, D: Deserializer<'de>>(
   deserializer: D,
) -> Result<Option<Vec<AttachmentPayload>>, D::Error> {
   deserialize_opt_bounded_seq(deserializer, MAX_MEDIA_PER_MSG)
}

fn deserialize_opt_bounded_embeds<'de, D: Deserializer<'de>>(
   deserializer: D,
) -> Result<Option<Vec<EmbedPayload>>, D::Error> {
   deserialize_opt_bounded_seq(deserializer, MAX_MEDIA_PER_MSG)
}
