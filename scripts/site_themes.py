"""The themes on the website, for build_site.py: those that come with a wallpaper, and the ones of other people that somebody has tried."""

from dataclasses import dataclass


@dataclass(frozen=True)
class Theme:
    """A theme somebody tried in Discord Phoenix. One with colors has a picture and a page of its own."""

    slug: str
    name: str
    author: str
    home: str
    file: str
    words: str = ""
    colors: tuple[str, ...] = ()

    @property
    def path(self):
        return f"themes/{self.slug}/"

    @property
    def picture(self):
        return f"theme-{self.slug}"


RAW, FLAVORS = "https://raw.githubusercontent.com/", "https://catppuccin.github.io/discord/dist/"
THEMES = (
    Theme("gruvbox", "Gruvbox Dark", "shvedes", "https://github.com/shvedes/discord-gruvbox", f"{RAW}shvedes/discord-gruvbox/refs/heads/main/gruvbox-dark.theme.css",
          "Warm dark browns with muted red, green and yellow, after the Gruvbox colors that many know from their editor.", ("#fabd2f", "#fb4934", "#b8bb26", "#fe8019", "#8ec07c")),
    Theme("tokyo-night", "Tokyo Night", "ashtrath", "https://github.com/ashtrath/Tokyo-Night", f"{RAW}ashtrath/Tokyo-Night/main/themes/tokyo-night.theme.css",
          "Deep blue with violet and cyan, made after the theme of the same name for VS Code.", ("#7aa2f7", "#bb9af7", "#7dcfff", "#1a1b26", "#c0caf5")),
    Theme("catppuccin-mocha", "Catppuccin Mocha", "Catppuccin", "https://github.com/catppuccin/discord", f"{FLAVORS}catppuccin-mocha.theme.css",
          "Soft pastel colors on a dark blue gray, the darkest of the four Catppuccin flavors.", ("#cba6f7", "#f5c2e7", "#89b4fa", "#a6e3a1", "#fab387")),
    Theme("midnight", "Midnight", "refact0r", "https://github.com/refact0r/midnight-discord", f"{RAW}refact0r/midnight-discord/refs/heads/master/themes/midnight.theme.css",
          "Dark blue gray with quiet colors. Its own layout needs the web-based Discord, but the colors work here.", ("#11131a", "#1c1f2b", "#5c6ac4", "#a3abd9", "#0b0c10")),
    Theme("system24", "System24", "refact0r", "https://github.com/refact0r/system24", f"{RAW}refact0r/system24/refs/heads/main/theme/system24.theme.css"),
    Theme("catppuccin-latte", "Catppuccin Latte", "Catppuccin", "https://github.com/catppuccin/discord", f"{FLAVORS}catppuccin-latte.theme.css",
          "The light one of the four Catppuccin flavors. Turn on light mode in Discord's settings too.", ("#eff1f5", "#8839ef", "#ea76cb", "#df8e1d", "#ccd0da")),
)
SHOWN = tuple(theme for theme in THEMES if theme.colors)


@dataclass(frozen=True)
class Wallpaper:
    """A theme of Phencord's own with a wallpaper. Its page shows it in the mode that suits it best, and in the other one."""

    slug: str
    name: str
    words: str
    colors: tuple[str, ...]
    follows: str = "The colors follow Discord's dark and light mode, and the picture stays."
    more: str = ""
    mode: str = "dark"

    path = Theme.path
    picture = Theme.picture

    @property
    def other_mode(self):
        return "light" if self.mode == "dark" else "dark"


# In the order of the Themes page in Phencord's settings.
WITH_WALLPAPER = (
    Wallpaper("cord-garden", "Cord Garden", "A garden raked in cord, with warm stones on deep teal.", ("#f2895f", "#d9b27c", "#1f6a70", "#0f3b45", "#b98a64")),
    Wallpaper("blue-hour", "Blue Hour", "A mountain lake after sunset. One cabin still has its light on.", ("#0f1c33", "#2b4468", "#7f97bd", "#ffb27a", "#1a2d4c")),
    Wallpaper("northern-lights", "Northern Lights", "Green light over a snowy valley and its lake.", ("#072520", "#1d7f5f", "#4fe0a0", "#b7f5d8", "#0f4a3f")),
    Wallpaper("last-light", "Last Light", "Dunes at the end of the day, with the moon already up.", ("#2a150d", "#a8562a", "#f2a04a", "#ecc79a", "#6b3418")),
    Wallpaper("rainy-evening", "Rainy Evening", "City lights behind a wet window.", ("#141d28", "#5fc6cc", "#33475a", "#e0a05a", "#c9484c")),
    Wallpaper("above-the-clouds", "Above the Clouds", "Peaks over a sea of clouds in the first sun.", ("#f4f8fa", "#c3dae7", "#8fb2c6", "#ffb070", "#5d7d92"), mode="light"),
    Wallpaper("new-year", "New Year", "A knitted sweater, a garland of pompoms, and snow you can sweep away with the mouse.", ("#bd352a", "#f4f1ea", "#1c6b4f", "#f2b84b", "#0e2e37"),
              "In light mode Discord wears another sweater, ice blue with white snow.",
              "From December 15 to January 25 Phencord puts this theme on by itself, once, and asks if you want to keep it. The falling snow and the snow that lies on the edges have a switch each."),
)
