//! The version a build calls itself, a part of `build.rs`.

/// With the channel and the commit it has to fit into a build stamp.
pub const MAX_LEN: usize = 40;

/// A nightly build is newer than the version in `Cargo.toml`, and the workflow
/// tells it which one it is. Anything that is not a version does not count.
pub fn build_version(told: Option<String>, package: &str) -> String {
   told
      .map(|version| version.trim().to_owned())
      .filter(|version| is_version(version))
      .unwrap_or_else(|| package.to_owned())
}

fn is_version(text: &str) -> bool {
   let (core, prerelease) = match text.split_once('-') {
      Some((core, prerelease)) => (core, Some(prerelease)),
      None => (text, None),
   };
   let numbers: Vec<&str> = core.split('.').collect();
   text.len() <= MAX_LEN
      && numbers.len() == 3
      && numbers.iter().all(|part| is_number(part))
      && prerelease.is_none_or(|parts| parts.split('.').all(is_identifier))
}

fn is_number(text: &str) -> bool {
   text.bytes().all(|b| b.is_ascii_digit()) && text.parse::<u64>().is_ok()
}

fn is_identifier(text: &str) -> bool {
   let digits_only = text.bytes().all(|b| b.is_ascii_digit());
   !text.is_empty()
      && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
      && (!digits_only || is_number(text))
}
