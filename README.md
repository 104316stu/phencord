<p align="center">
  <img src="assets/phencord.svg" width="96" height="96" alt="">
</p>

<h1 align="center">Phencord</h1>

<p align="center">
  <b>Vencord-style plugins, themes and custom wallpapers for Discord Phoenix.</b><br>
  A client mod in Rust for the new native Discord, which Vencord and BetterDiscord cannot load into.
</p>

<p align="center">
  <a href="https://github.com/104316stu/phencord/releases/latest/download/PhencordInstaller-windows-x86_64.exe"><img src="docs/media/get-windows.svg" height="60" alt="Get it for Windows"></a>
  <a href="https://github.com/aerosstube/phencord/releases/latest/download/PhencordInstaller-macos-universal.dmg"><img src="docs/media/get-macos.svg" height="60" alt="Get it for macOS"></a>
  <a href="https://github.com/aerosstube/phencord/releases/latest/download/PhencordInstaller-linux-x86_64"><img src="docs/media/get-linux.svg" height="60" alt="Get it for Linux"></a>
</p>

<p align="center">
  This is a fork of <a href="https://github.com/aerosstube/phencord">aerosstube/phencord</a> for Windows. It goes into <b>the Discord you already have</b>, brings <a href="#what-this-fork-adds">nine more plugins</a> and updates from here.<br>
  The downloads for macOS and Linux are the ones of the main project.
</p>

<p align="center">
  Free and open source. The files of your Discord stay as they are.<br>
  Windows and macOS warn about the download, <a href="#the-warnings">here is why</a>.
</p>

<p align="center">
  <a href="https://github.com/104316stu/phencord/actions/workflows/ci.yml"><img src="https://github.com/104316stu/phencord/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/104316stu/phencord/releases/latest"><img src="https://img.shields.io/github/v/release/104316stu/phencord?label=release" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>

<p align="center">
  <a href="#what-this-fork-adds">What this fork adds</a> ·
  <a href="docs/PLUGINS.md">All plugins</a> ·
  <a href="#themes">Themes</a> ·
  <a href="#custom-wallpapers">Wallpapers</a> ·
  <a href="#install">Install</a> ·
  <a href="#questions">Questions</a> ·
  <a href="docs/ADVANCED.md">Manual</a>
</p>

<p align="center">
  <img src="docs/media/hero.webp" width="880" alt="Discord Phoenix with Phencord. A mountain wallpaper shows through the chat, the list includes channels you cannot open, and names appear next to the reactions"><br>
  <sub>A wallpaper behind the chat, hidden channels in the list, names next to the reactions. The people and the server are made up.</sub>
</p>

Vencord, Equicord and BetterDiscord change a web page, so they do not start in Discord Phoenix, a native program written in Rust with the GPUI toolkit. Phencord is made for it. Its pages sit in Discord's own settings and work the way you know from Vencord.

Windows and Macs with Apple Silicon get everything below. Linux and Intel Macs get less. [See what works where](#what-works-where)

## What this fork adds

It is built on version 0.3.13 of the main project and adds this on Windows:

- **Phencord in your usual Discord.** The main project makes a second Discord for it. Here it goes into yours, with your login and your icon. [Install](#install)
- **StreamClips** keeps the last minutes of every screen share you watch. **Alt+C** saves them as a clip, only the stream and without sound.
- **KeepDeleted** keeps deleted messages on the screen and marks them, also over restarts.
- **ProfileHistory** lists what your friends changed about their profile, and who added or removed you.
- **LastOnline** shows under a name how long ago somebody was online. It counts from the moment you turn it on.
- **PinDMs** pins direct messages to the top of the list.
- **AutoRing** rings somebody again until they join the call.
- **VoiceDownload** adds a download to voice messages.
- **HideSoundboardMute** hides the soundboard mute icon on people in calls.
- **NoAds** hides quests, Shop marketing and Nitro promotions.

## Plugins, themes and wallpapers

### 151 plugins with the names you know

Most of the plugins start and stop while Discord is running, and Phencord tells you when one needs a restart. All 151 built-in plugins work on at least one system, fully or partly.

- **FakeNitro** sends emoji and stickers from any server. Others see them as pictures.
- **ShowHiddenChannels** lists channels you cannot open and shows who is in the voice channels. Channel names and messages stay hidden, because Discord does not send them.
- **MessageLogger** keeps what a message said before it was edited, and **KeepDeleted** keeps deleted messages.
- **WhoReacted** shows up to three names next to each reaction.
- **SilentTyping** hides that you are typing.
- **NoTrack** stops the usage reports Discord sends about you.
- **ClearURLs** takes the tracking parts out of links you send.
- **VolumeBooster** makes a quiet friend up to four times as loud, or up to ten times if you raise its Multiplier.
- **ImageZoom** zooms in on pictures up to 50x.
- **ShikiCodeblocks** colors code like an editor does.

**[See all plugins](docs/PLUGINS.md)**, what each one does and where it works.

<img src="docs/media/plugins.webp" width="880" alt="Phencord's Plugins page in the Discord Phoenix settings, with a switch for every plugin">

### Themes

Twelve themes are built in, and seven of them bring a wallpaper. Open **User Settings > Phencord Settings > Themes** and click a card. **Add a picture** makes a theme of a picture of your own, with colors that go with it.

The `.theme.css` files made for Vencord and BetterDiscord work too. Put one into the folder that **Open Themes Folder** opens, or paste its direct link under **Online Themes**. Parts that change the layout of the web-based Discord have no effect, and [fonts](docs/ADVANCED.md#themes) have to be on your computer.

<img src="docs/media/themes.webp" width="880" alt="One Discord Phoenix window in four of the built-in themes: Cord Garden, Northern Lights, Last Light and Blue Hour">

### Custom wallpapers

Pick one of the seven built-in wallpaper themes on **User Settings > Phencord Settings > Themes**, or click **Add a picture** under **Yours** to turn your own image into a theme. **Default**, the first card, brings back Discord's own look. Below the cards, **Wallpaper** lets you toggle **Show the wallpaper** and adjust **How much the window hides**, **Shade on the picture**, **Blur** and **Size** for each theme separately. Settings and menus stay solid and easy to read. This needs Windows or a Mac with Apple Silicon. While windows of several accounts are open, the picture is hidden.

### All of it without a restart

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/hero.webp">
  <img src="docs/media/live.webp" width="880" alt="Discord Phoenix as it comes, then with Phencord plugins on, in three themes and with a wallpaper, one after the other">
</picture>

## What works where

| | Windows | Mac, Apple Silicon | Mac, Intel | Linux |
|---|:--:|:--:|:--:|:--:|
| Plugins that do something today, of 151 | 151 | 141 | 66 | 50 |
| Themes | ✓ | ✓ | - | ✓ |
| Wallpaper | ✓ | ✓ | - | - |

Checked with Discord Phoenix 2.0.102170 from Discord's Stable channel, for this fork only on Windows, on Linux with 2.0.102204. We counted the plugins by reading the code of each one. On Windows we also tried all of them in Discord, except some that only make sounds, need a real call or work in other programs, and on a Mac with Apple Silicon we tried nearly all of them too. On an Intel Mac we only tried that Discord starts with Phencord and updates, nobody has tried the plugins there yet. Windows and Linux here mean standard 64-bit PCs. There are [installers for Windows and Linux on ARM](https://github.com/aerosstube/phencord/releases/latest) too, but Phencord has no settings pages there yet, and Discord has no Stable build for Linux on ARM.

With all plugins on, Discord opens 0.3 seconds later on Windows and 0.1 seconds later on Linux. On a Mac we could not measure a difference. [How we measured](https://github.com/aerosstube/phencord/pull/62)

## Install

### In your usual Discord on Windows

1. Your Discord has to be the new one: open its settings, search for Phoenix and choose **Switch to Phoenix**.
2. Get [PhencordInstaller](https://github.com/104316stu/phencord/releases/latest/download/PhencordInstaller-windows-x86_64.exe) and open it.
3. It closes Discord, opens it again and says whether Phencord is in it. If not, it leaves `phencord-report.txt` on your desktop with the reason. From then on, open Discord with its usual icon.

Discord's files stay as they are. Your Discord shortcuts start it together with Phencord, and if that goes wrong, Discord opens without it. The pages are in **User Settings**, under **Phencord Settings**. [Some plugins](#which-plugins-are-on-by-default) are on from the start.

This line in PowerShell does the same as the program:

```powershell
irm https://raw.githubusercontent.com/104316stu/phencord/main/scripts/install-main.ps1 | iex
```

To take Phencord out again, put the shortcuts back with this line and restart Discord. After that you can delete the folder `%LOCALAPPDATA%\PhencordMain`. Your settings are in there too.

```powershell
powershell -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\PhencordMain\phencord\install-main.ps1" -Undo
```

### In a Discord of its own

This makes a second Discord next to the one you have. On macOS and Linux it is the only way.

1. Get the installer for [Windows](https://github.com/104316stu/phencord/releases/latest/download/Phencord-in-a-separate-Discord.exe), [macOS](https://github.com/aerosstube/phencord/releases/latest/download/PhencordInstaller-macos-universal.dmg) or [Linux](https://github.com/aerosstube/phencord/releases/latest/download/PhencordInstaller-linux-x86_64) and open it.
2. Click **Download and install**. Discord Phoenix comes straight from Discord, 230 to 340 MB.
3. Click **Start Discord** and sign in. The new pages are in **User Settings**, under **Phencord Settings**.

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/installer-still.webp">
  <img src="docs/media/installer.webp" width="720" alt="The Phencord installer at work. While Discord downloads, a single cord draws a phoenix. When Phencord is added, the phoenix gets its colors">
</picture>

<details>
<summary>Install from a terminal</summary>

<br>

The command downloads the release, verifies its checksum and opens the installer. On a Mac this avoids the warning.

```powershell
# Windows, PowerShell
irm https://raw.githubusercontent.com/104316stu/phencord/main/scripts/install.ps1 | iex
```

```sh
# macOS and Linux
curl -fsSL https://raw.githubusercontent.com/aerosstube/phencord/main/scripts/install.sh | sh
```

</details>

### The warnings

The files are not signed, because a certificate costs money every year. This is what you will see.

- **Windows** says "Windows protected your PC". Click **More info**, then **Run anyway**. If Smart App Control is on, Windows does not run unsigned programs at all.
- **macOS** says that it cannot check the app for malware. Allow it in **System Settings > Privacy & Security > Open Anyway**, or use the terminal command above. Later macOS asks for your Mac password, because Phencord signs the changed Discord with a key of its own, named privateKey. Discord would not start otherwise. Click **Always Allow**. macOS gets the password, not Phencord. When you update Discord from inside Discord, it takes your sign-in along and macOS asks nothing. After an update with the installer, macOS asks once more, because the new Discord has to open what the old one kept in your keychain.
- **Linux** needs you to run `chmod +x` on the downloaded file first. It also needs a graphics driver that supports Vulkan. If the window cannot open, the terminal command prints three more commands that finish the installation without it.

Do not turn off your antivirus for Phencord. If it complains, do not run the file.

## Before you install

- **Your account.** Client mods are against Discord's Terms of Service, and nobody can promise that your account is safe. If losing it would hurt, do not use a client mod.
- **What changes in your usual Discord.** Its files do not. Phencord lies in a folder of its own, `%LOCALAPPDATA%\PhencordMain`. Your Discord shortcuts, and the entry that opens Discord when you log in, start Discord together with it. [How to take it out](#install)
- **What the installer of a separate Discord changes.** That copy of Discord Phoenix, and nothing in your regular Discord. On Windows it adds `phencord.dll`, makes Discord load it, and puts Discord Phoenix into the Start menu and the list of installed apps. On macOS it adds a library to the app and signs it again. On both it also changes one media library so that noise suppression keeps working. On Linux it adds a library and puts a small startup script in place of Discord's program.
- **How to remove a separate Discord.** In its installer, choose **More**, then **Uninstall**. On Windows and Linux, this restores Discord's original files. On macOS, Discord's own signature is gone, so [get a fresh copy](docs/ADVANCED.md#remove-everything) if you want to keep Phoenix. Your settings and themes stay until you delete their folder.
- **What plugins are allowed to do.** All plugins except FakeNitro run in a WebAssembly sandbox. They cannot read your files or log your keystrokes. A plugin needs a permission to see the text in Discord's message box or the messages you send. In Discord, the details of each plugin list its permissions. FakeNitro is native code inside Discord, like Phencord itself, and it is on from the start.
- **What it sends.** Phencord itself sends nothing about you. When Discord starts and every hour while it stays open, Phencord checks GitHub and Discord for new versions, which you can change or turn off on the **Updater** page. The installers go to GitHub each time you open them. Plugins go online only while they are on. Seven of them, such as ReviewDB, can reach servers outside Discord, but only 16 fixed ones. In addition, MusicRichPresence contacts Last.fm or the ListenBrainz server you choose. Some plugins load files from Discord or send requests to it in your name.

## Questions

### Does Vencord work on Discord Phoenix?

No, and [its author has no plans for it](https://github.com/Vendicated/Vencord/issues/4890).

### Will I have two Discords?

No, PhencordInstaller puts Phencord into the Discord you have. Only `Phencord-in-a-separate-Discord.exe` makes a second one. That one is called Discord Phoenix, and your regular one works as before.

### Can I bring my Vencord settings?

Not your list of plugins. You have to turn them on again. You can keep your theme files, but [not every part of a theme works](#themes).

### Which plugins are on by default?

In your usual Discord, a set of 37 is on, among them MessageLogger, KeepDeleted, SilentTyping, ShowHiddenChannels, Translate, PinDMs and NoTrack. [The whole set](scripts/main-discord/config.json) is only used the first time, so your own choice stays when you install again. StreamClips and FakeNitro are off.

In a separate Discord, FakeNitro and NoTrack are on. Everything else stays off until you turn it on.

### What happens when Discord updates?

Your usual Discord updates itself, and Phencord starts with the new version too. A plugin that no longer fits stays off until there is a new Phencord. If Discord crashes with Phencord, it opens again without it.

In a separate Discord, Phencord tells you whether it is ready for the new Phoenix. When it is, one click updates both. Do not put it off for long. Discord turns off every separate copy of Phoenix 14 days after it was built, and a red bar at the top counts down the last week. If Discord has updated itself and Phencord is gone, open the installer and click **Install Phencord**. Your settings are still there.

### What about my separate Discord Development?

Before version 0.3.13 Phencord used the Development channel. Now it uses Stable, the channel of the regular Discord. Open the **Updater** page, update Phencord, then update Discord. That turns your copy into the Stable one, and you stay signed in. On a Mac the app keeps its old name.

### Something is broken

Check [the manual](docs/ADVANCED.md#when-something-goes-wrong) first. In your usual Discord, opening PhencordInstaller again repairs Phencord. What this fork adds is not the work of the main project, so please [open an issue there](https://github.com/aerosstube/phencord/issues/new/choose) only if it goes wrong with their Phencord as well.

## More

- [Files, Safe Mode, command line, nightly builds, building from source, your own plugin](docs/ADVANCED.md)
- [Website](https://phencord.com/) and [discussions](https://github.com/aerosstube/phencord/discussions) of the main project
- [How to contribute](CONTRIBUTING.md)

If Phencord is useful to you, a star helps other people find it.

## Credits and license

The plugin names and ideas come from [Vencord](https://github.com/Vendicated/Vencord) and its contributors. The built-in color themes use palettes from [Catppuccin](https://catppuccin.com/) (MIT), [Tokyo Night](https://github.com/tokyo-night/tokyo-night-vscode-theme) by enkia (MIT), [Gruvbox](https://github.com/morhetz/gruvbox) by Pavel Pertsev (MIT/X11) and [Midnight](https://github.com/refact0r/midnight-discord) by refact0r (MIT). Phencord is an independent project and is not affiliated with Discord Inc., Vencord or BetterDiscord.

[MIT](LICENSE)
