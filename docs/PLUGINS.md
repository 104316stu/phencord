# Phencord plugins for Discord Phoenix

[Install Phencord](../README.md#install) · [Manual](ADVANCED.md)

Phencord comes with 142 built-in plugins, and each of them works on at least one system. [FakeNitro](#emoji-stickers-and-gifs) and [NoTrack](#privacy) are on by default. All the others stay off until you turn them on in **User Settings > Phencord Settings > Plugins**. Most start right away, and Phencord tells you when one needs a restart. Discord draws some things once and keeps them, so if a message looks the same after you turn a plugin on or off, open another channel and come back. If that is not enough, restart Discord.

Names and ideas come from [Vencord](https://github.com/Vendicated/Vencord), so a plugin you know from there has the same name here. These versions are written in Rust for Phoenix, and some do less than the original. The list says what each one does **here**.

A few Vencord plugins are missing because Discord now does the same on its own, for example pin a DM or save a voice message from the right-click menu. Others are missing because they changed the web page inside the old Discord, and Phoenix has none.

[Reading chat](#reading-chat) ·
[Writing messages](#writing-messages) ·
[Emoji, stickers and GIFs](#emoji-stickers-and-gifs) ·
[Images, files and links](#images-files-and-links) ·
[Voice and sound](#voice-and-sound) ·
[Servers and channels](#servers-and-channels) ·
[People and profiles](#people-and-profiles) ·
[Your status](#your-status) ·
[Privacy](#privacy) ·
[Look and feel](#look-and-feel) ·
[Notifications](#notifications) ·
[Tools for moderators and developers](#tools-for-moderators-and-developers) ·
[Your own plugins](#your-own-plugins)

| | Windows | Mac, Apple Silicon | Mac, Intel | Linux |
|---|:--:|:--:|:--:|:--:|
| Plugins that do something useful today | 142 | 141 | 69 | 50 |

✓ works, *part* partly works, - does not work there. Windows and Linux here mean standard 64-bit PCs. On Windows on ARM and Linux on ARM, Phencord has no settings pages yet, so plugins cannot be turned on there.

The list was written from the code of each plugin and checked against Discord 2.0.102170. On Windows we also tried all of them in Discord, except some that only make sounds, need a real call or work in other programs, and on a Mac with Apple Silicon we tried nearly all of them too. Nobody has tried every plugin on every system, and on an Intel Mac nobody has tried any yet. If one behaves differently for you, please [open an issue](https://github.com/aerosstube/phencord/issues/new/choose).

## Reading chat

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **BetterSearch** | Sets a default order for message search and lets you copy message IDs from the results | ✓ | ✓ | - | - |
| **DontRoundMyTimestamps** | Rounds times like "8 years ago" down, so 7.6 years ago reads 7 years ago | ✓ | ✓ | ✓ | ✓ |
| **FullSearchContext** | Adds jump, copy link and copy ID to the right-click menu of search results. *No reply, reaction, edit or delete entries.* | ✓ | ✓ | - | - |
| **iLoveSpam** | Shows messages from accounts Discord marked as spammers instead of collapsing them. *Only messages that arrive while Discord is open. Older ones stay collapsed.* | ✓ | ✓ | ✓ | - |
| **JumpToTop** | Puts a button in the channel header that opens the oldest message | ✓ | ✓ | - | - |
| **MentionAvatars** | Puts a small picture into each mention, the avatar or the role's icon | ✓ | ✓ | - | - |
| **MessageLatency** | Shows the delay on messages that arrived two or more seconds late. *Marks only messages from other people, not your own.* | ✓ | ✓ | ✓ | - |
| **MessageLinkEmbeds** | Shows the author and text of a linked message under the link. *A message that Discord had not loaded before is shown as plain lines without a card. On an Intel Mac it is not shown at all.* | ✓ | ✓ | part | - |
| **MessageLogger** | Shows the crossed-out old text above messages that other people edited. *Keeps edits, not deleted messages, and forgets them after a restart.* | ✓ | ✓ | ✓ | - |
| **NoBlockedMessages** | Hides chat messages from people you have blocked or ignored. *On an Intel Mac only Ignore Messages works, and it leaves empty messages.* | ✓ | ✓ | part | - |
| **NoUnblockToJump** | Takes you straight to messages from blocked or ignored people, without a warning window | ✓ | ✓ | ✓ | ✓ |
| **ReplyTimestamp** | Shows above a reply when the original message was written | ✓ | ✓ | - | - |
| **RevealAllSpoilers** | Reveals every spoiler in a message when you Ctrl-click. Add Shift for the whole channel. | ✓ | ✓ | - | - |
| **ShikiCodeblocks** | Colors code in chat like a code editor, with ten themes or your own. *Only for code blocks that name their language.* | ✓ | ✓ | - | ✓ |
| **ShowAllMessageButtons** | Shows the full row of buttons when you hover over a message, without holding Shift | ✓ | ✓ | ✓ | - |
| **Translate** | Shows a translation below a message when you right-click it and choose Translate, and turns your draft into another language with a button in the message box. *The text goes to Google, DeepL or Kagi, and the last two need your key. Type languages as codes like en or de in the settings.* | ✓ | ✓ | - | - |
| **ValidReply** | Shows the original above a reply when Discord says it could not be loaded. *On an Intel Mac only if Discord has read the original since it started.* | ✓ | ✓ | part | - |
| **UserMessagesPronouns** | Shows people's pronouns next to the time of their messages. *Asks PronounDB, and uses the ones from Discord for people whose profile you have opened.* | ✓ | ✓ | - | - |
| **ValidUser** | Replaces unknown-user mentions in messages with the person's name | ✓ | ✓ | - | - |
| **WhoReacted** | Shows the names of up to three people next to each reaction | ✓ | ✓ | - | - |

## Writing messages

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **CharacterCounter** | Shows in the message box how many of the 2000 characters you have used, in red near the limit. *Always counts to 2000, even with Nitro.* | ✓ | ✓ | - | - |
| **CustomCommands** | Turns short commands like /hello into text you saved, even when you edit a message. *Write a command as name=text in the plugin settings first.* | ✓ | ✓ | ✓ | ✓ |
| **MessageClickActions** | Deletes a message when you hold Backspace and click it, replies to one or edits your own when you double-click it. *Editing works only on Apple Silicon for now. Elsewhere there is no reply bar, a note tells you that your next message is the reply.* | part | ✓ | - | - |
| **NoMaskedUrlPaste** | Pastes a link over selected text as is, without making the text clickable | ✓ | ✓ | ✓ | - |
| **NoReplyMention** | Turns off the ping in every reply, except for people and roles you list. *Click @ OFF above the message box to ping anyway. On an Intel Mac Discord shows @ ON all the time and you cannot ping. On Linux your lists do nothing.* | ✓ | ✓ | part | part |
| **PreviewMessage** | Adds an eye button that shows your unsent message in a small pop-up. *One short line of text, without images or embeds.* | ✓ | ✓ | - | - |
| **QuickMention** | Adds a button to messages that inserts a mention of the author into your text | ✓ | ✓ | - | - |
| **QuickReply** | Lets you use Ctrl+Up and Ctrl+Down to choose a message to reply to. Add Shift to flip whether the reply pings. *Only a small notice shows which message you chose. macOS may already use these keys.* | ✓ | ✓ | - | - |
| **SendTimestamps** | Turns a time you type into one that everyone sees in their own time zone. Type it in backticks or after /ts. *There is no button.* | ✓ | ✓ | ✓ | ✓ |
| **SilentMessageToggle** | Puts a bell button by the message box for sending without a notification | ✓ | ✓ | - | ✓ |
| **SpotifyShareCommands** | Makes a Spotify link from an address or ID typed after /track, /album or /artist. *It cannot read the current song, so always add an address or ID after the command.* | ✓ | ✓ | ✓ | ✓ |
| **TextReplace** | Swaps words in the messages you send, following rules you write yourself. *It comes without rules. You type one in as find=>replace.* | ✓ | ✓ | ✓ | ✓ |
| **Unindent** | Removes the shared indent from code blocks in messages you send or edit | ✓ | ✓ | ✓ | ✓ |

## Emoji, stickers and GIFs

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **BetterGifAltText** | Gives GIFs a description made from their file name or link. *You see it as text or an ALT badge when Show Image Descriptions is on in Discord's Accessibility settings. On an Intel Mac GIFs from links keep the word GIF.* | ✓ | ✓ | part | - |
| **BetterGifPicker** | Opens the GIF picker on your favorites | ✓ | ✓ | ✓ | ✓ |
| **CopyEmojiMarkdown** | Adds a right-click option that copies the emoji of a message as text with their names and IDs. *The emoji picker does not show it.* | ✓ | ✓ | - | - |
| **ExpressionManager** | Adds options to the right-click menu of a message that clone its emoji to your server and save, rename or delete its emoji and stickers. *Stickers cannot be cloned. You type new names in the plugin settings. The emoji picker does not show these options.* | ✓ | ✓ | - | - |
| **FakeNitro** | Sends emoji and stickers from any server as pictures and unlocks Nitro themes and stream quality. *Other people get a picture or a link, not a real emoji.* | ✓ | ✓ | ✓ | part |
| **FavoriteEmojiFirst** | Lists your favorite emoji on top when you type a colon and a name | ✓ | ✓ | ✓ | ✓ |
| **GifPaste** | Puts a chosen GIF's link in the message box so you can add text | ✓ | ✓ | - | - |
| **GreetStickerPicker** | Lets you pick one of six greeting stickers when you right-click a wave button, like Wave to say hi! *The stickers are listed by name, without pictures. You can also type /greet, or /greet and a sticker ID.* | ✓ | ✓ | - | - |
| **MoreQuickReactions** | Lets you choose how many quick reactions appear over a message, up to 42. *A new number shows after you open another channel.* | ✓ | ✓ | ✓ | - |
| **NoServerEmojis** | Leaves only standard emoji in the suggestions shown while you type. *The option for emoji from the current server gives wrong results.* | ✓ | ✓ | ✓ | ✓ |
| **petpet** | Saves a petting GIF of an avatar or image to Downloads with /petpet. *Takes only PNG images from Discord and does not send the GIF. An Intel Mac shows no message when it is saved.* | ✓ | ✓ | part | - |
| **StickerPaste** | Puts a picked sticker above the message box, so you can add text before you send it | ✓ | ✓ | ✓ | ✓ |
| **SuperReactionTweaks** | Opens the reaction picker on Super Reactions and sets how many play together. *Without Nitro the picker opens on normal reactions, because Discord lets only Nitro members send Super Reactions. On Linux the number that play together stays as it is.* | ✓ | ✓ | ✓ | part |

## Images, files and links

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **AlwaysTrust** | Opens risky file downloads without the warning Discord normally shows first | ✓ | ✓ | - | - |
| **AnonymiseFileNames** | Replaces the names of files you upload with random characters, a fixed word or a timestamp | ✓ | ✓ | part | ✓ |
| **BetterUploadButton** | Opens the file picker when you click the plus button. Shift-click opens the menu. | ✓ | ✓ | - | - |
| **CopyFileContents** | Puts a button on text and code files that copies everything inside. *Works only for files up to 256 KB.* | ✓ | ✓ | - | - |
| **Dearrow** | Swaps clickbait YouTube titles and pictures for ones suggested by DeArrow users, and a button on the card brings the title back. *Pictures change only in messages that load while it is on.* | ✓ | ✓ | part | - |
| **DirectFileDownload** | Saves attachments straight to your Downloads folder, without a browser tab. *Works with common picture, audio and video files, PDF, TXT, JSON and ZIP, up to 64 MB. On an Intel Mac there is no menu entry and no message.* | ✓ | ✓ | part | - |
| **FixImagesQuality** | Loads images up to about 2000 x 1200 pixels in full quality, and lossless previews of larger ones. *Uses more data. Pictures that are already loaded stay as they are. On Linux only the previews are better.* | ✓ | ✓ | ✓ | part |
| **HideMedia** | Adds a button that hides the pictures, files, stickers and embeds of one message | ✓ | ✓ | - | ✓ |
| **ImageFilename** | Writes the file name, or the full link, below pictures and GIFs in chat | ✓ | ✓ | - | - |
| **ImageLink** | Keeps the address visible when a message holds nothing but a picture link. *Messages from before you turned it on change only after a restart. When you send such a link, an invisible character goes out with it.* | ✓ | ✓ | ✓ | part |
| **ImageZoom** | Zooms in on images in the viewer up to 50x, with adjustable scroll speed | ✓ | ✓ | ✓ | ✓ |
| **NoMosaic** | Shows the pictures in a message one below the other, uncropped, instead of tiling them | ✓ | ✓ | - | ✓ |
| **OpenInApp** | Opens Spotify, Steam, Epic Games, Tidal and Apple Music links in their desktop apps | ✓ | ✓ | ✓ | - |
| **PictureInPicture** | Keeps a playing video or sound in a small floating player when you scroll away or change the channel. *The player opens over the top of the channel list and has no close button. Go back to the message to put it away.* | ✓ | ✓ | ✓ | ✓ |
| **ReplaceGoogleSearch** | Opens Google search links in another engine, such as DuckDuckGo or your own. *Changes nothing until you choose an engine in the settings.* | ✓ | ✓ | ✓ | - |
| **ReverseImageSearch** | Adds Google Lens, TinEye, Yandex and three more searches to the menu of a picture, in chat and in the viewer | ✓ | ✓ | - | - |
| **UnsuppressEmbeds** | Adds a message button that hides link previews or brings them back. *On other people's messages it works only where you are allowed to manage messages.* | ✓ | ✓ | - | - |

## Voice and sound

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **BiggerStreamPreview** | Adds an option to the menu of a person who streams that opens the preview picture in full size. *It opens in your browser.* | ✓ | ✓ | - | - |
| **CallTimer** | Tells you in a pop-up how long a call lasted once you leave. *There is no running timer during the call. If you turn the plugin on during a call, the time comes out too short.* | part | part | part | - |
| **DisableCallIdle** | Keeps you in a quiet call and stops the move to the AFK channel. *On Linux only the direct call part works.* | ✓ | ✓ | ✓ | part |
| **SecretRingToneEnabler** | Plays Discord's rare ringtone for calls, or the Snow Halation one if you choose | ✓ | ✓ | - | - |
| **SpotifyControls** | Adds Previous, Play and Next buttons for the Spotify app to Phencord settings. *The track title does not show, and the buttons sit only in settings.* | part | part | part | - |
| **UserVoiceShow** | Shows which voice channel people are in, in the member list, on their profiles and after their names in chat | ✓ | ✓ | - | - |
| **VcNarrator** | Says out loud who joins or leaves your voice channel, and when you mute yourself | ✓ | ✓ | ✓ | - |
| **VoiceChatDoubleClick** | Connects you to a voice channel only after two quick clicks | ✓ | ✓ | ✓ | - |
| **VoiceMessages** | Lets you record voice messages on your computer. The plus button gets the entry Record Voice Message. | ✓ | ✓ | ✓ | - |
| **VolumeBooster** | Makes people and streams much louder once their volume slider passes 100%. *The slider still ends at 200%, but the real volume reaches 400% by default.* | ✓ | ✓ | ✓ | - |

## Servers and channels

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **BetterFolders** | Closes the other server folders when you open one. *There is no separate folder sidebar.* | ✓ | ✓ | ✓ | ✓ |
| **ChannelListCollapse** | Collapses the channel list of a server with a button or a shortcut, and remembers it for each server | ✓ | ✓ | - | - |
| **ForceOwnerCrown** | Shows the owner's gold crown in the member list of servers where Discord leaves it out. *Discord does so where administrators have a group of their own in the list.* | ✓ | ✓ | - | - |
| **KeepCurrentChannel** | Reopens your last channel when Discord starts or you switch accounts | ✓ | ✓ | - | - |
| **MemberCount** | Shows how many members a server has, are online and in voice above the member list, and counts in the tooltip of its icon. *Knows who is online once you have opened the server.* | ✓ | ✓ | - | - |
| **MutedServersActivityBadge** | Shows the small activity icon, such as for voice chats, on muted servers too. *After you turn it on, the icon appears once you open the server or something happens there.* | ✓ | ✓ | ✓ | ✓ |
| **OverrideForumDefaults** | Opens forums as a list or gallery, sorted the way you choose | ✓ | ✓ | ✓ | ✓ |
| **PauseInvitesForever** | Adds server menu entries that pause invites for a day or resume them. *Lasts 24 hours, not forever, and needs the Manage Server permission.* | ✓ | ✓ | - | - |
| **PlainFolderIcon** | Shows closed server folders as one folder symbol in the folder's color | ✓ | ✓ | - | ✓ |
| **ServerInfo** | Shows the owner, the member, channel and role counts, the boost level and the dates of your servers on the Phencord page. *The option in a server's menu shows only a short pop-up.* | ✓ | ✓ | - | - |
| **ServerListIndicators** | Shows how many friends are online, how many servers you have, or both | ✓ | ✓ | - | - |
| **ShowHiddenChannels** | Lists channels you have no access to and shows who is in the voice channels. *The channels' names, topics and messages stay hidden, because Discord does not send them.* | ✓ | ✓ | part | part |
| **ShowHiddenThings** | Marks timed-out people, says in a server's tooltip when its invites are paused, and adds Open in Mod View to every member's menu. *On an Intel Mac and on Linux it only adds the menu item.* | ✓ | ✓ | part | part |
| **TypingIndicator** | Shows who is typing in your channels, as pictures and dots in the channel list and as dots beside servers and direct messages. *The dots do not move.* | ✓ | ✓ | - | - |
| **TypingTweaks** | Shows pictures of the people who are typing and colors their names by role. *When more than three people type it names two of them and counts the rest.* | ✓ | ✓ | - | - |

## People and profiles

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **AccountPanelServerProfile** | Opens your profile for the current server when you right-click your name at the bottom left | ✓ | ✓ | - | - |
| **AlwaysExpandRoles** | Shows all of a person's roles on their profile right away | ✓ | ✓ | ✓ | ✓ |
| **Decor** | Shows a small Decor label on profiles of people who use the Decor service. *Avatar decorations are not shown. Your own profile gets a sign-in button, and a line about the guidelines until you turn on Agreed To Guidelines.* | part | part | - | part |
| **EditUsers** | Gives people a nickname, tag and name color that only you see. Choose Edit User in a person's menu or type /edituser. | ✓ | ✓ | - | part |
| **FakeProfileThemes** | Turns two colors into invisible text for your bio with the /fakeprofiletheme command. *Profiles in Phencord stay uncolored. Only other client mods can show the colors.* | part | part | part | - |
| **FriendInvites** | Makes, lists and cancels friend invite links. Type /friendinvite create, view or revoke in the message box. | ✓ | ✓ | - | - |
| **ImplicitRelationships** | Shows how much you have to do with people who are not your friends. The member list gets a score, and /implicit-relationships names the closest ones. *It counts messages from the moment Discord starts.* | ✓ | ✓ | - | - |
| **MutualGroupDMs** | Lists the group chats you share with someone on their small profile, and opens them from the right-click menu. *The profile names up to five, the menu four.* | ✓ | ✓ | - | - |
| **NoProfileThemes** | Shows profiles in the normal Discord colors instead of their Nitro ones. *Your own profile loses its colors on your screen too.* | ✓ | ✓ | - | - |
| **PlatformIndicators** | Shows whether people use Discord on a computer, a phone or in a browser, in the member list, on profiles and after names in chat. *Not for yourself.* | ✓ | ✓ | - | - |
| **ReviewDB** | Shows a person's ReviewDB reviews on their profile. *You can only read reviews, not write them.* | part | part | - | part |
| **ShowConnections** | Shows linked accounts as icons on small profiles and next to direct messages. Click an icon to open the account's page. *The icons are plain symbols, not brand logos. If an account has no page, a click copies its name.* | ✓ | ✓ | - | part |
| **ShowMeYourName** | Shows usernames beside nicknames in chat, or only one of the two. *Works in chat only, not in the member list.* | ✓ | ✓ | - | - |
| **SortFriendRequests** | Shows when each friend request arrived and keeps the newest on top | ✓ | ✓ | - | - |
| **UnlockedAvatarZoom** | Lets you zoom in further, up to 16x, while cropping a new avatar | ✓ | ✓ | - | - |
| **USRBG** | Marks profiles of people who have a banner on USRBG. *Shows only the words USRBG Banner, not the picture. People who also have a Nitro banner are left out unless you set Nitro First to USRBG banner.* | part | part | - | part |
| **ViewIcons** | Opens avatars, banners and server icons in your browser from menus and profiles. *Not from the menu of a chat in your list of direct messages.* | ✓ | ✓ | - | - |

## Your status

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **AutoDNDWhilePlaying** | Switches you to Do Not Disturb during games and restores your old status afterwards, unless you picked another one while playing. *On an Intel Mac, and when set to Invisible, others see the new status, but your own Discord keeps showing the old one.* | ✓ | ✓ | part | - |
| **CustomIdle** | Sets after how many minutes without input you go idle, or keeps you online all the time | ✓ | ✓ | ✓ | ✓ |
| **CustomRPC** | Shows an activity you write yourself, with your own text, pictures and two buttons. *Needs the ID of your own application from the Discord Developer Portal.* | ✓ | ✓ | ✓ | ✓ |
| **GameActivityToggle** | Puts a button beside your microphone that hides the game you are playing. *Others stop seeing the game with your next status update. A second switch, for Spotify, is on the Phencord page. An Intel Mac has only the two switches there.* | ✓ | ✓ | part | - |
| **IgnoreActivities** | Keeps chosen games, music or streams out of the status others see. *Nothing is hidden at first. Once you add an app to Ids List, all apps that are not on it are hidden, unless you set List Mode to Blacklist.* | ✓ | ✓ | ✓ | - |
| **MusicRichPresence** | Shows the song you are listening to as your activity, with the help of Last.fm or ListenBrainz. *Needs an API key from a Last.fm Pro account and your username, or just a ListenBrainz username. Shows nothing while Spotify is your activity, unless you turn off Hide With Spotify. On Linux it cannot see your other activities.* | ✓ | ✓ | ✓ | part |

## Privacy

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **BetterSessions** | Warns you with a pop-up when your account is logged in somewhere new | ✓ | ✓ | - | - |
| **BlurNSFW** | Puts spoiler covers on pictures and videos in age-restricted channels. *Covers only uploaded files in newly loaded messages. Pictures and GIFs from links and your own uploads stay visible.* | ✓ | ✓ | ✓ | - |
| **ClearURLs** | Strips tracking parts from links in messages you send or edit | ✓ | ✓ | ✓ | ✓ |
| **NoTrack** | Stops Discord from sending usage statistics and crash reports about you, and takes tracking parts out of Discord links in messages you send. *On by default. Enable Sentry is the switch for crash reports.* | ✓ | ✓ | ✓ | ✓ |
| **SilentTyping** | Stops others from seeing that you are typing, except in channels you list | ✓ | ✓ | ✓ | ✓ |
| **StreamerModeOnStream** | Turns Streamer Mode on while you share your screen and off again afterwards | ✓ | ✓ | ✓ | - |

## Look and feel

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **AlwaysAnimate** | Keeps GIFs, emoji and stickers moving even when Discord's settings would stop them. *Covers GIFs, emoji and stickers only, not avatars or server icons. They still pause while the Discord window is in the background.* | ✓ | ✓ | ✓ | ✓ |
| **BetterRoleDot** | Copies a role's color code when you click its dot, and can color names in chat and in the member list as well. *Needs role colors shown as dots in Discord's accessibility settings. Names above replies keep their color.* | ✓ | ✓ | - | part |
| **BetterSettings** | Opens menus and pop-ups instantly, without the fade. *The Settings screen and dialogs still fade in.* | ✓ | ✓ | - | - |
| **ClientTheme** | Recolors Discord from a single color that you choose | ✓ | ✓ | - | ✓ |
| **ColorSighted** | Draws online, idle, busy and offline status as plain colored dots without symbols | ✓ | ✓ | ✓ | ✓ |
| **IrcColors** | Gives every person's name its own steady color in chat and the member list. *On Linux the setting that limits it to direct messages leaves all names uncolored.* | ✓ | ✓ | - | part |
| **LoadingQuotes** | Replaces the lines on the loading screen with jokes or your own text. *Discord shows that screen only when it has nothing saved yet, for example after you log in.* | ✓ | ✓ | ✓ | ✓ |
| **NoF1** | Stops the F1 key from opening Discord's help | ✓ | ✓ | ✓ | - |
| **NoTypingAnimation** | Freezes the moving dots shown while someone types | ✓ | ✓ | ✓ | - |
| **oneko** | Adds a small cat that runs after your mouse pointer in the Discord window | ✓ | ✓ | ✓ | - |
| **RoleColorEverywhere** | Colors names in voice channels, reactions, polls and the member list, role headings, mentions and, if you turn it on, messages by role. *In a message with a mention the plain words around it keep their color.* | ✓ | ✓ | - | - |
| **VencordToolbox** | Adds a wrench above the chat with shortcuts that open Phencord's settings and plugins, reload settings and themes and copy the debug info | ✓ | ✓ | - | - |

## Notifications

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **NewGuildSettings** | Mutes every server you join and applies the notification settings you chose | ✓ | ✓ | - | - |
| **NoPendingCount** | Hides the red numbers for friend requests, message requests and Nitro offers | ✓ | ✓ | - | ✓ |
| **NoSystemBadge** | Removes the unread badge from the Dock, the taskbar and the tray icon | ✓ | ✓ | ✓ | - |
| **NotificationVolume** | Makes message, call and interface sounds quieter than voices, by the percentage you set. *On an Intel Mac it only changes the notifications of macOS.* | ✓ | ✓ | part | - |
| **ReadAllNotificationsButton** | Puts a check mark above the Home button that marks every server as read | ✓ | ✓ | - | - |
| **OnePingPerDM** | Plays one sound per direct or group chat until you read it | ✓ | ✓ | - | - |
| **RelationshipNotifier** | Tells you who unfriended you and which servers or groups you lost. *Also reports friends you removed, requests you declined and servers you left yourself.* | ✓ | ✓ | ✓ | - |
| **XSOverlay** | Sends new messages to XSOverlay so you can read them in VR. *Needs XSOverlay, a Windows app. Messages from muted channels come through too.* | ✓ | - | - | - |

## Tools for moderators and developers

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **BetterRoleContext** | Adds entries to a role's menu that copy its color and its list of permissions. *Discord shows this menu only with Developer Mode on. Right-click a role in a small profile.* | ✓ | ✓ | - | - |
| **Experiments** | Shows Discord's hidden Experiments, Build Overrides and Developer Options pages in settings | ✓ | ✓ | ✓ | ✓ |
| **PermissionsViewer** | Lists what a member or a role may do, and what @everyone may do in a channel, from the right-click menu. *The pop-up names the first few and says how many more there are. Copy Permissions gives the full list for a member or channel. A role has its own menu only with Developer Mode on.* | ✓ | ✓ | - | - |
| **ShowTimeoutDuration** | Shows how long a timeout still lasts, in the member list and after the name in chat. *Knows the people Discord has listed or told about since it started. With In the Tooltip there is only a clock in the member list, point at it to see the time.* | ✓ | ✓ | - | - |
| **ViewRaw** | Copies the data behind a message, server, channel or person as JSON text. *Opens no viewer.* | ✓ | ✓ | - | - |

## Your own plugins

A plugin is a single `.wasm` file. Drop it into the `plugins` folder and it appears on the Plugins page, turned off. [How to build one](ADVANCED.md#write-a-plugin).
