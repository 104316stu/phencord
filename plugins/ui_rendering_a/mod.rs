//! Native UI/UX rendering plugins (A–M) ported from Vencord into Phencord.
//!
//! Includes 16 native plugins:
//! `accountPanelServerProfile`, `alwaysAnimate`, `betterFolders`, `betterGifAltText`,
//! `betterGifPicker`, `betterSearch`, `betterSettings`, `dontRoundMyTimestamps`,
//! `editUsers`, `hideAttachments`, `imageFilename`, `imageZoom`, `jumpToTop`,
//! `loadingQuotes`, `memberCount`, and `mentionAvatars`.

mod account_and_animate;
mod better_folders;
mod edit_users;
mod gif_alt_and_picker;
mod gif_and_media_helpers;
mod hide_attachments;
mod images;
mod jump_and_quotes;
mod members_and_mentions;
mod search_and_settings;
mod timestamps;

#[cfg(test)]
mod tests_a;
#[cfg(test)]
mod tests_b;
#[cfg(test)]
mod tests_search_settings;

use crate::plugins::api::NativePlugin;

#[allow(unused_imports)]
pub use account_and_animate::{
    ACCOUNT_PANEL_SERVER_PROFILE_SPEC, ALWAYS_ANIMATE_SPEC, AccountPanelServerProfilePlugin,
    AlwaysAnimatePlugin, upgrade_animated_cdn_url,
};
#[allow(unused_imports)]
pub use better_folders::{
    BETTER_FOLDERS_SPEC, BetterFoldersPlugin, BetterFoldersSettings, FolderIconMode,
};
#[allow(unused_imports)]
pub use edit_users::{
    EDIT_USERS_SPEC, EditUsersPlugin, UserOverride, apply_user_overrides_to_message,
    get_user_override, parse_user_overrides_store, remove_user_override,
    serialize_user_overrides_store, set_user_override,
};
#[allow(unused_imports)]
pub use gif_alt_and_picker::{
    BETTER_GIF_ALT_TEXT_SPEC, BETTER_GIF_PICKER_SPEC, BetterGifAltTextPlugin,
    BetterGifPickerPlugin, derive_gif_alt_text,
};
#[allow(unused_imports)]
pub use hide_attachments::{HIDE_ATTACHMENTS_SPEC, HideAttachmentsPlugin};
#[allow(unused_imports)]
pub use images::{
    IMAGE_FILENAME_SPEC, IMAGE_ZOOM_SPEC, ImageFilenamePlugin, ImageZoomPlugin, ImageZoomState,
    compute_image_filename_label,
};
#[allow(unused_imports)]
pub use jump_and_quotes::{
    DISCORD_PRESET_QUOTES, JUMP_TO_TOP_SPEC, JumpToTopPlugin, LOADING_QUOTES_SPEC,
    LoadingQuotesPlugin, PLUGIN_PRESET_QUOTES, active_loading_quote, collect_loading_quotes,
    first_message_jump_path, is_loading_quote_i18n_key, select_loading_quote,
};
#[allow(unused_imports)]
pub use members_and_mentions::{
    GuildMemberCountEntry, MEMBER_COUNT_SPEC, MENTION_AVATARS_SPEC, MemberCountPlugin,
    MentionAvatarsPlugin, extract_mention_avatar_urls, format_member_count_summary,
    live_member_counts_snapshot,
};
#[allow(unused_imports)]
pub use search_and_settings::{
    better_search_policy_from_ctx, organize_settings_menu_enabled, settings_section_group,
    BETTER_SEARCH_SPEC, BETTER_SETTINGS_SPEC, BetterSearchPlugin, BetterSettingsPlugin,
    EXTENDED_SEARCH_FILTERS, ORGANIZED_SETTINGS_GROUPS,
};
#[allow(unused_imports)]
pub use timestamps::{
    DONT_ROUND_MY_TIMESTAMPS_SPEC, DontRoundMyTimestampsPlugin, annotate_message_timestamps,
    extract_message_timestamp_ms, format_exact_utc_timestamp, format_floored_relative,
    parse_iso8601_timestamp_ms,
};

// ---------------------------------------------------------------------------
// Plugin batch export
// ---------------------------------------------------------------------------

pub fn plugins() -> Vec<Box<dyn NativePlugin>> {
    vec![
        Box::new(AccountPanelServerProfilePlugin),
        Box::new(AlwaysAnimatePlugin),
        Box::new(BetterFoldersPlugin),
        Box::new(BetterGifAltTextPlugin),
        Box::new(BetterGifPickerPlugin),
        Box::new(BetterSearchPlugin),
        Box::new(BetterSettingsPlugin),
        Box::new(DontRoundMyTimestampsPlugin),
        Box::new(EditUsersPlugin),
        Box::new(HideAttachmentsPlugin),
        Box::new(ImageFilenamePlugin),
        Box::new(ImageZoomPlugin),
        Box::new(JumpToTopPlugin),
        Box::new(LoadingQuotesPlugin),
        Box::new(MemberCountPlugin),
        Box::new(MentionAvatarsPlugin),
    ]
}
