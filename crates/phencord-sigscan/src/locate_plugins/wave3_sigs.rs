//! Serializable Wave 3 / Wave 4 plugin hook signature bundle.

#![forbid(unsafe_code)]

use serde::{
   Deserialize,
   Serialize,
};

/// Dynamically located RVAs for Wave 3/4 plugin hook targets.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wave3HookSigs {
   /// `ops-chat` masked-link trust and warning gate
   /// (`check_link(sret, client, url_ptr, url_len, ...)`), invoked by
   /// `chat::links::open_checked`. Powers `AlwaysTrust` (`domain`).
   pub link_open_checked_rva:              Option<u64>,
   /// `libdiscord/crates/markup/src/suspicious_download.rs` URL classifier
   /// (`check_url(sret, url_ptr, url_len) -> Option<...>`). Powers
   /// `AlwaysTrust` (`file`).
   pub suspicious_download_rva:            Option<u64>,
   /// `ChatPaneView::chat_start_edit` (`chat::ChatStartEdit`).
   /// `None` when not uniquely locatable line-free.
   pub chat_start_edit_rva:                Option<u64>,
   /// `ChatPaneView` pending-reply setter.
   /// `None` when not uniquely locatable line-free.
   pub chat_set_reply_rva:                 Option<u64>,
   /// Emoji autocomplete candidate builder.
   /// `None` when not uniquely locatable line-free.
   pub emoji_autocomplete_rva:             Option<u64>,
   /// `GifPicker::fetch_front_page` async task launcher (unique caller of the
   /// `fetch_front_page::{{closure}}` boxing helper). Powers `BetterGifPicker`.
   pub gif_picker_front_page_rva:          Option<u64>,
   /// `GifPicker::fetch_front_page::{{closure}}` `Future::poll` entry point
   /// decoded from the boxing helper's `Future` vtable.
   pub gif_picker_front_page_poll_rva:     Option<u64>,
   /// `GifPicker::load_favorites` async task launcher (unique caller of the
   /// `load_favorites::{{closure}}` boxing helper). Powers `BetterGifPicker`.
   pub gif_picker_load_favorites_rva:      Option<u64>,
   /// `GifPicker::load_favorites::{{closure}}` `Future::poll` entry point
   /// decoded from the boxing helper's `Future` vtable.
   pub gif_picker_load_favorites_poll_rva: Option<u64>,
   /// `GifPicker::new` (`sret`, `0x4f0` B on `2.0.101686`, `0x4c8` B on
   /// `2.0.101991`), located as the unique function calling `fetch_front_page`
   /// directly and `load_favorites` (directly or via its 1-hop launcher).
   /// Powers `BetterGifPicker`.
   pub gif_picker_new_rva:                 Option<u64>,
   /// Byte size of `GifPicker` decoded from `GifPicker::new` (`0x4f0` on
   /// `2.0.101686`, `0x4c8` on `2.0.101991`).
   pub gif_picker_struct_len:              Option<usize>,
   /// Byte offset of `GifPicker`'s optional embedded Expression Picker context
   /// pointer (`0x4d8` on `2.0.101686`, `0x4b0` on `2.0.101991`).
   pub gif_picker_ctx_off:                 Option<usize>,
   /// Byte offset of `GifPicker.active_view` (`0x4e7` on `2.0.101686`, `0x4bf`
   /// on `2.0.101991`).
   pub gif_picker_view_off:                Option<usize>,
   /// Byte offset of `GifPicker.favorites_flag` (`0x4e8` on `2.0.101686`,
   /// `0x4c0` on `2.0.101991`).
   pub gif_picker_flag_off:                Option<usize>,
   /// `animate_gifs` runtime setting gate (`AlwaysAnimate`).
   /// `None` when inlined without a standalone gate function.
   pub animate_gifs_rva:                   Option<u64>,
   /// `animate_emojis` runtime setting gate (`AlwaysAnimate`).
   /// `None` when inlined without a standalone gate function.
   pub animate_emojis_rva:                 Option<u64>,
   /// `animate_stickers` runtime setting gate (`AlwaysAnimate`).
   /// `None` when inlined without a standalone gate function.
   pub animate_stickers_rva:               Option<u64>,
   /// Forum default sort order resolver (`OverrideForumDefaults`).
   pub forum_default_sort_rva:             Option<u64>,
   /// Forum default layout resolver (`OverrideForumDefaults`).
   pub forum_default_layout_rva:           Option<u64>,
   /// Forum default tag-setting resolver (`OverrideForumDefaults`).
   pub forum_default_tag_setting_rva:      Option<u64>,
   /// Pending requests badge/count aggregator (`NoPendingCount`).
   /// `None` when inlined without a standalone count function.
   pub pending_count_rva:                  Option<u64>,
   /// Guild-folder media badge mute gate (`MutedServersActivityBadge`).
   pub guild_muted_badge_rva:              Option<u64>,
   /// Guild activity badge builder (`MutedServersActivityBadge`).
   pub guild_activity_badge_rva:           Option<u64>,
   /// Builds a person's avatar in a direct call (`hideSoundboardMute`).
   pub dm_call_avatar_rva:                 Option<u64>,
   /// Offset of the status icon in that person.
   pub dm_call_avatar_icon_off:            Option<usize>,
   /// Emoji autocomplete sort+truncate helper (`favEmojiFirst` /
   /// `noServerEmojis`).
   pub emoji_sort_truncate_rva:            Option<u64>,
   /// `drop_in_place::<[ScoredEmoji]>` helper (`noServerEmojis`).
   pub emoji_drop_slice_rva:               Option<u64>,
   /// `State::frecency_lookup` helper (`favEmojiFirst`).
   pub emoji_frecency_lookup_rva:          Option<u64>,
   /// `State.frecency_settings` byte offset (`0x7bb0` on `2.0.101686`).
   pub state_frecency_off:                 Option<u32>,
   /// `State.favorite_emojis` byte offset (`0x7c18` on `2.0.101686`).
   pub state_favorite_emojis_off:          Option<u32>,
   /// Chat sticky media PiP gate (`track_exposure = 1`, reads
   /// `chat_media_pip`).
   pub media_pip_gate_1_rva:               Option<u64>,
   /// Chat sticky media PiP gate (`track_exposure = 0`, reads
   /// `chat_media_pip`).
   pub media_pip_gate_2_rva:               Option<u64>,
   /// Chat sticky media PiP settings toggle gate (`track_exposure = 0`).
   pub media_pip_gate_3_rva:               Option<u64>,
   /// Voice message recording gate (checks audio backend + experiment).
   pub voice_msg_recording_gate_rva:       Option<u64>,
   /// Voice message recording direct experiment evaluation.
   pub voice_msg_recording_exp_rva:        Option<u64>,
   /// Inline markdown spoiler revealed predicate (`||text||`).
   pub spoiler_inline_revealed_rva:        Option<u64>,
   /// App-taking attachment/embed/container spoiler revealed predicate.
   pub spoiler_app_revealed_rva:           Option<u64>,
   /// State-taking attachment/embed spoiler revealed predicate.
   pub spoiler_state_revealed_rva:         Option<u64>,
   /// Avatar crop zoom slider props builder (`1.0..=2.0`, `step = 0.025`).
   pub avatar_zoom_slider_rva:             Option<u64>,
   /// Avatar crop zoom state clamp setter (`1.0..=2.0`).
   pub avatar_zoom_set_rva:                Option<u64>,
   /// Avatar status indicator geometry builder (`colorSighted`).
   pub avatar_status_geom_rva:             Option<u64>,
   /// `ProfileThemeSurface::render` (`noProfileThemes` / `fakeProfileThemes`).
   pub profile_theme_render_rva:           Option<u64>,
   /// Syntax highlighting dispatcher (`shikiCodeblocks.desktop`).
   pub syntax_highlight_dispatch_rva:      Option<u64>,
   /// Collapsed blocked/ignored message row builders (`noBlockedMessages`).
   pub blocked_row_builder_rvas:           Vec<u64>,
   /// `Interactivity::tooltip_builder` byte offset (`Option<Box<dyn Fn>>`).
   pub tooltip_builder_off:                Option<usize>,
   /// `Interactivity::hoverable_tooltip` byte offset (`bool`).
   pub hoverable_tooltip_off:              Option<usize>,
   /// Media viewer zoom toolbar builder (`imageZoom`).
   pub media_viewer_zoom_rva:              Option<u64>,
   /// `Viewer.zoom: f32` byte offset inside the media viewer.
   pub media_viewer_zoom_off:              Option<usize>,
   /// Media viewer max zoom formula (`imageZoom`, pure-float leaf).
   pub max_zoom_formula_rva:               Option<u64>,
   /// Media viewer wheel/pinch zoom step (`imageZoom`, `cur * expf(delta *
   /// 0.01)`).
   pub zoom_wheel_step_rva:                Option<u64>,
   /// Media viewer zoom-out key step (`imageZoom`, pure-float leaf).
   pub zoom_out_step_rva:                  Option<u64>,
   /// Composer `upload-file` action handler (`betterUploadButton`).
   pub upload_file_action_rva:             Option<u64>,
   /// Composer `channel-attach` menu opener (`betterUploadButton`).
   pub channel_attach_open_rva:            Option<u64>,
   /// Pending friend-request list sorter (`sortFriendRequests`).
   pub friend_requests_sort_rva:           Option<u64>,
   /// `ExpandedGuildFolderStore::toggle_expanded_folder` (`betterFolders`).
   pub folder_toggle_rva:                  Option<u64>,
   /// `ExpandedGuildFolderStore::collapse_all_folders` (`betterFolders`).
   pub folder_collapse_all_rva:            Option<u64>,
   /// Member timeout icon `MODERATE_MEMBERS` permission gate
   /// (`showHiddenThings`).
   pub timeout_perm_gate_rva:              Option<u64>,
   /// Mod View shared guild-permission gate (`showHiddenThings`).
   pub mod_view_perm_gate_rva:             Option<u64>,
   /// Profile menu builder referencing `"view-server-profile"` and
   /// `"view-main-profile"` (`accountPanelServerProfile`).
   pub view_server_profile_menu_rva:       Option<u64>,
   /// Host-trait thunk opening a user or server profile modal (derived from
   /// `view_server_profile_menu_rva`; `accountPanelServerProfile`).
   pub open_user_profile_rva:              Option<u64>,
   /// Drop helper for the non-zero `sret` result returned by
   /// `open_user_profile_rva` (`accountPanelServerProfile`).
   pub open_user_profile_drop_rva:         Option<u64>,
   /// Returns the function that opens the small profile card.
   pub profile_card_fn_rva:                Option<u64>,
   /// Account panel builder referencing `"user-panel-account-trigger"` and
   /// `"account-target"` (`accountPanelServerProfile`).
   pub user_panel_account_trigger_rva:     Option<u64>,
   /// `Window::dispatch_action_on_node` (`messageClickActions` /
   /// `betterUploadButton`).
   pub window_dispatch_action_rva:         Option<u64>,
   /// `TypeId::of::<nav::UploadFile>()` rodata constant RVA
   /// (`betterUploadButton`).
   pub nav_upload_file_typeid_rva:         Option<u64>,
   /// `on_action::<nav::UploadFile>` handler RVA (`betterUploadButton`).
   pub nav_upload_file_handler_rva:        Option<u64>,
   /// `TypeId::of::<ChatPaneView>()` rodata constant RVA
   /// (`messageClickActions`).
   pub chat_pane_view_typeid_rva:          Option<u64>,
   /// `TypeId::of::<ChatPaneOps>()` rodata constant RVA
   /// (`messageClickActions`).
   pub chat_pane_ops_typeid_rva:           Option<u64>,
   /// `App::try_global::<ChatPaneOps>` (`0xB0`-byte singleton getter).
   pub chat_pane_ops_get_rva:              Option<u64>,
   /// `ChatPaneOps` slot `+0x00` Reply handler RVA.
   pub chat_pane_reply_rva:                Option<u64>,
   /// `ChatPaneOps` slot `+0x10` Edit handler RVA.
   pub chat_pane_edit_rva:                 Option<u64>,
   /// Monomorphized mention-pill icon builders referencing `"mention-icon"`,
   /// `"mention-guild-icon"`, and `"game-mention-icon"` (`mentionAvatars`).
   pub mention_pill_builder_rvas:          Vec<u64>,
   /// Bounds-reporter overlay builder invoked inside the `leyline`
   /// `{}/word-splits` + `{}/link-target` pill renderer (`mentionAvatars`).
   pub mention_bounds_overlay_rva:         Option<u64>,
   /// `Div::children` push helper immediately following
   /// `mention_bounds_overlay_rva` (`mentionAvatars`).
   pub mention_div_children_rva:           Option<u64>,
   /// `user-mention:` binder reachable at minimum call depth from the
   /// `message-content` renderer (`mentionAvatars`).
   pub bind_user_mention_rva:              Option<u64>,
   /// Chat `message-content` `user-mention:` `Rc<dyn Fn() -> SharedString>`
   /// closure vtable (`size == 8, align == 8`, `mentionAvatars` direct capture
   /// read).
   pub user_mention_vtable_rva:            Option<u64>,
   /// Chat `message-content` `role-mention:` `Rc<dyn Fn() -> SharedString>`
   /// closure vtable (`size == 8, align == 8`, `mentionAvatars` direct capture
   /// read).
   pub role_mention_vtable_rva:            Option<u64>,
   /// Hands out the channel list of a server, from its cache while nothing has
   /// changed: `(state, guild_id, &key, now_ms, ..4) -> [usize; 3]`
   /// (`showHiddenChannels`).
   pub channel_list_memo_rva:              Option<u64>,
   /// Builds the rows of that list: `(sret; state, guild_id, selected_tag,
   /// selected_id, now_ms, bool)` (`showHiddenChannels`).
   pub channel_list_rows_rva:              Option<u64>,
   /// Permissions of the signed-in account in one channel, not cached:
   /// `(&context, &Channel) -> u64` (`showHiddenChannels`).
   pub channel_access_rva:                 Option<u64>,
   /// Brings one channel list on screen up to date: `(&mut view, &client,
   /// force)` (`showHiddenChannels`).
   pub channel_list_update_rva:            Option<u64>,
   /// Tells the client that the pictures of some games changed, which makes it
   /// look at all its lists: `(&client, ids, len)` (`showHiddenChannels`).
   pub announce_games_rva:                 Option<u64>,
   /// Whether the view of a server has to leave the channel it has open:
   /// `(&view, guild_id, &cx) -> bool` (`showHiddenChannels`).
   pub leaves_channel_rva:                 Option<u64>,
   /// The ids of the list of direct messages in its order: `(&workspace, &app)
   /// -> &[u64]`, in two registers (`pinDms`).
   pub dm_list_ids_rva:                    Option<u64>,
   /// Collects the rows for the menu of a direct message: `(sret; &client,
   /// &(user_id, channel_id, ..), bool)` (`pinDms`).
   pub dm_menu_rows_rva:                   Option<u64>,
   /// First byte of the row for Discord's own "Pin" among them (`pinDms`).
   pub dm_menu_pin_tag:                    Option<usize>,
   /// Builds the menu of a group: `(sret; channel_id, &app)` (`pinDms`).
   pub group_dm_menu_rva:                  Option<u64>,
   /// Draw a member: `(sret; &row, _, _, _)`, each with the offset of the id
   /// of the member in the row (`forceOwnerCrown`).
   pub member_rows:                        Vec<(u64, u32)>,
   /// Draws the tooltip of a server: `(sret; &data, _, _)`
   /// (`showHiddenThings`).
   pub guild_tooltip_rva:                  Option<u64>,
   /// Until when a member is timed out: `(&store, guild_id, user_id) ->
   /// Option<u64>`, in two registers (`showHiddenThings`).
   pub timeout_until_rva:                  Option<u64>,
   /// The current time for that: `() -> u64` (`showHiddenThings`).
   pub timeout_now_rva:                    Option<u64>,
   /// Find the row that was prepared before for a message, null if it has to be
   /// prepared anew: `(&before, &app, _, &message, ..) -> row`
   /// (`messageLogger`).
   pub edit_reuse_rvas:                    Vec<u64>,
   /// Prepares what a message looks like: `(sret; &message, ..)` with 15
   /// arguments (`messageLogger`).
   pub edit_prepare_rva:                   Option<u64>,
   /// Changes that for some rows: `(&row, &message, _, _)` (`messageLogger`).
   pub edit_lower_rva:                     Option<u64>,
   /// Reads the text of a message, unless it did before: `(sret; &cache, &key,
   /// &text, bool)` (`messageLogger`).
   pub edit_parse_rva:                     Option<u64>,
   /// Adds a piece of text with something about it: `(&all, text, len, &style,
   /// &about)` (`messageLogger`).
   pub edit_note_rva:                      Option<u64>,
}

impl Wave3HookSigs {
   pub const TOTAL_FIELDS: usize = 81;
   pub const TOTAL_OFFSET_FIELDS: usize = 11;

   /// Returns every scalar Wave 3/4 RVA field paired with its optional RVA.
   pub fn all_fields(&self) -> [(&'static str, Option<u64>); Self::TOTAL_FIELDS] {
      [
         ("link_open_checked_rva", self.link_open_checked_rva),
         ("suspicious_download_rva", self.suspicious_download_rva),
         ("chat_start_edit_rva", self.chat_start_edit_rva),
         ("chat_set_reply_rva", self.chat_set_reply_rva),
         ("emoji_autocomplete_rva", self.emoji_autocomplete_rva),
         ("gif_picker_front_page_rva", self.gif_picker_front_page_rva),
         (
            "gif_picker_front_page_poll_rva",
            self.gif_picker_front_page_poll_rva,
         ),
         (
            "gif_picker_load_favorites_rva",
            self.gif_picker_load_favorites_rva,
         ),
         (
            "gif_picker_load_favorites_poll_rva",
            self.gif_picker_load_favorites_poll_rva,
         ),
         ("gif_picker_new_rva", self.gif_picker_new_rva),
         ("animate_gifs_rva", self.animate_gifs_rva),
         ("animate_emojis_rva", self.animate_emojis_rva),
         ("animate_stickers_rva", self.animate_stickers_rva),
         ("forum_default_sort_rva", self.forum_default_sort_rva),
         ("forum_default_layout_rva", self.forum_default_layout_rva),
         (
            "forum_default_tag_setting_rva",
            self.forum_default_tag_setting_rva,
         ),
         ("pending_count_rva", self.pending_count_rva),
         ("guild_muted_badge_rva", self.guild_muted_badge_rva),
         ("guild_activity_badge_rva", self.guild_activity_badge_rva),
         ("dm_call_avatar_rva", self.dm_call_avatar_rva),
         ("emoji_sort_truncate_rva", self.emoji_sort_truncate_rva),
         ("emoji_drop_slice_rva", self.emoji_drop_slice_rva),
         ("emoji_frecency_lookup_rva", self.emoji_frecency_lookup_rva),
         ("media_pip_gate_1_rva", self.media_pip_gate_1_rva),
         ("media_pip_gate_2_rva", self.media_pip_gate_2_rva),
         ("media_pip_gate_3_rva", self.media_pip_gate_3_rva),
         (
            "voice_msg_recording_gate_rva",
            self.voice_msg_recording_gate_rva,
         ),
         (
            "voice_msg_recording_exp_rva",
            self.voice_msg_recording_exp_rva,
         ),
         (
            "spoiler_inline_revealed_rva",
            self.spoiler_inline_revealed_rva,
         ),
         ("spoiler_app_revealed_rva", self.spoiler_app_revealed_rva),
         (
            "spoiler_state_revealed_rva",
            self.spoiler_state_revealed_rva,
         ),
         ("avatar_zoom_slider_rva", self.avatar_zoom_slider_rva),
         ("avatar_zoom_set_rva", self.avatar_zoom_set_rva),
         ("avatar_status_geom_rva", self.avatar_status_geom_rva),
         ("profile_theme_render_rva", self.profile_theme_render_rva),
         (
            "syntax_highlight_dispatch_rva",
            self.syntax_highlight_dispatch_rva,
         ),
         ("media_viewer_zoom_rva", self.media_viewer_zoom_rva),
         ("max_zoom_formula_rva", self.max_zoom_formula_rva),
         ("zoom_wheel_step_rva", self.zoom_wheel_step_rva),
         ("zoom_out_step_rva", self.zoom_out_step_rva),
         ("upload_file_action_rva", self.upload_file_action_rva),
         ("channel_attach_open_rva", self.channel_attach_open_rva),
         ("friend_requests_sort_rva", self.friend_requests_sort_rva),
         ("folder_toggle_rva", self.folder_toggle_rva),
         ("folder_collapse_all_rva", self.folder_collapse_all_rva),
         ("timeout_perm_gate_rva", self.timeout_perm_gate_rva),
         ("mod_view_perm_gate_rva", self.mod_view_perm_gate_rva),
         (
            "view_server_profile_menu_rva",
            self.view_server_profile_menu_rva,
         ),
         ("open_user_profile_rva", self.open_user_profile_rva),
         (
            "open_user_profile_drop_rva",
            self.open_user_profile_drop_rva,
         ),
         ("profile_card_fn_rva", self.profile_card_fn_rva),
         (
            "user_panel_account_trigger_rva",
            self.user_panel_account_trigger_rva,
         ),
         (
            "window_dispatch_action_rva",
            self.window_dispatch_action_rva,
         ),
         (
            "nav_upload_file_typeid_rva",
            self.nav_upload_file_typeid_rva,
         ),
         (
            "nav_upload_file_handler_rva",
            self.nav_upload_file_handler_rva,
         ),
         ("chat_pane_view_typeid_rva", self.chat_pane_view_typeid_rva),
         ("chat_pane_ops_typeid_rva", self.chat_pane_ops_typeid_rva),
         ("chat_pane_ops_get_rva", self.chat_pane_ops_get_rva),
         ("chat_pane_reply_rva", self.chat_pane_reply_rva),
         ("chat_pane_edit_rva", self.chat_pane_edit_rva),
         (
            "mention_bounds_overlay_rva",
            self.mention_bounds_overlay_rva,
         ),
         ("mention_div_children_rva", self.mention_div_children_rva),
         ("bind_user_mention_rva", self.bind_user_mention_rva),
         ("user_mention_vtable_rva", self.user_mention_vtable_rva),
         ("role_mention_vtable_rva", self.role_mention_vtable_rva),
         ("channel_list_memo_rva", self.channel_list_memo_rva),
         ("channel_list_rows_rva", self.channel_list_rows_rva),
         ("channel_access_rva", self.channel_access_rva),
         ("channel_list_update_rva", self.channel_list_update_rva),
         ("announce_games_rva", self.announce_games_rva),
         ("leaves_channel_rva", self.leaves_channel_rva),
         ("dm_list_ids_rva", self.dm_list_ids_rva),
         ("dm_menu_rows_rva", self.dm_menu_rows_rva),
         ("group_dm_menu_rva", self.group_dm_menu_rva),
         ("guild_tooltip_rva", self.guild_tooltip_rva),
         ("timeout_until_rva", self.timeout_until_rva),
         ("timeout_now_rva", self.timeout_now_rva),
         ("edit_prepare_rva", self.edit_prepare_rva),
         ("edit_lower_rva", self.edit_lower_rva),
         ("edit_parse_rva", self.edit_parse_rva),
         ("edit_note_rva", self.edit_note_rva),
      ]
   }

   /// Returns every dynamically decoded Wave 3/4 struct field offset.
   pub fn offset_fields(&self) -> [(&'static str, Option<usize>); Self::TOTAL_OFFSET_FIELDS] {
      [
         ("tooltip_builder_off", self.tooltip_builder_off),
         ("hoverable_tooltip_off", self.hoverable_tooltip_off),
         ("media_viewer_zoom_off", self.media_viewer_zoom_off),
         (
            "state_frecency_off",
            self.state_frecency_off.map(|v| v as usize),
         ),
         (
            "state_favorite_emojis_off",
            self.state_favorite_emojis_off.map(|v| v as usize),
         ),
         ("gif_picker_struct_len", self.gif_picker_struct_len),
         ("gif_picker_ctx_off", self.gif_picker_ctx_off),
         ("gif_picker_view_off", self.gif_picker_view_off),
         ("gif_picker_flag_off", self.gif_picker_flag_off),
         ("dm_call_avatar_icon_off", self.dm_call_avatar_icon_off),
         ("dm_menu_pin_tag", self.dm_menu_pin_tag),
      ]
   }

   /// Counts how many Wave 3/4 targets resolved (scalar RVAs, offsets, and
   /// non-empty list fields `blocked_row_builder_rvas` /
   /// `mention_pill_builder_rvas`).
   pub fn resolved_count(&self) -> usize {
      self
         .all_fields()
         .into_iter()
         .filter(|(_, v)| v.is_some())
         .count()
         + self
            .offset_fields()
            .into_iter()
            .filter(|(_, v)| v.is_some())
            .count()
         + usize::from(!self.blocked_row_builder_rvas.is_empty())
         + usize::from(!self.mention_pill_builder_rvas.is_empty())
   }

   /// Whether both `AlwaysTrust` gates (`link_open_checked_rva` and
   /// `suspicious_download_rva`) resolved.
   pub const fn has_always_trust(&self) -> bool {
      self.link_open_checked_rva.is_some() && self.suspicious_download_rva.is_some()
   }

   /// Whether the `BetterGifPicker` constructor hook target
   /// (`gif_picker_new_rva`) resolved.
   pub const fn has_better_gif_picker(&self) -> bool {
      self.gif_picker_new_rva.is_some()
   }
}
