//! Safe types for plugins that change Discord's interface (`HookCaps::UI`).
//!
//! A plugin names the elements it wants in [`NativePlugin::ui_targets`](super::NativePlugin) and
//! gets each of them in `on_ui` right before Discord lays the element out, every time it does. It
//! can insert native elements described by [`Ui`], remove children or hide the element. Texts
//! inside the elements named in `ui_text_scopes` reach `on_ui_text` and can be rewritten there.
//! Clicks on inserted buttons come back through `on_ui_action`.
//!
//! Discord keeps unchanged parts of the window between frames. Phencord lays the window out again
//! when UI plugins are switched or the config changes; a plugin whose output changes for another
//! reason than that or Discord's own re-render calls `PluginContext::refresh_ui`.

/// Picks Discord elements by what identifies them in Discord's element tree (`lab tree` shows it).
// Plugin API: not every part has a consumer plugin yet.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiTarget {
    /// Element id: the full name (`tb-pins`) or the name part of a numbered id (`msg` in
    /// `msg#<message id>`). When the id belongs to a component rather than a `Div`, the targets are
    /// the outermost `Div`s with an id inside it.
    Id(&'static str),
    /// Element id that starts with this text, for ids that carry data in the name itself such as
    /// `embed-article-<message id>-<n>`. Components are handled as for `Id`.
    IdPrefix(&'static str),
    /// Automation id, for example `chat-composer` or `cm1-root-reply`.
    Automation(&'static str),
    /// Accessibility label, for example `Message Actions`.
    Label(&'static str),
    /// The element that directly contains an element picked by the inner target, also when Discord
    /// wraps that element in a component. It is learned from the frame in which the inner element
    /// is laid out, so `on_ui` sees the container from the next frame on (Phencord asks Discord
    /// for that frame at once). Only containers with an element id or a stable position under one
    /// can be learned. Nested, it goes further up: `ParentOf(&ParentOf(&x))` is the element
    /// around that container (four levels at most).
    ParentOf(&'static UiTarget),
}

/// Text colour from Discord's live theme, or a fixed `0xRRGGBB`.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiColor {
    Normal,
    Strong,
    Muted,
    Link,
    Error,
    Rgb(u32),
}

/// What a click on an inserted button reports to `on_ui_action`: a plugin defined key and a
/// number, for example the id of the message the button belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct UiAction {
    pub key: u32,
    pub arg: u64,
}

/// Native elements a plugin inserts, built with Discord's own components.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq)]
pub enum Ui {
    /// A line of text in the surrounding font.
    Text {
        text: String,
        color: Option<UiColor>,
        size: Option<f32>,
        weight: Option<f32>,
    },
    /// Discord's icon button with a hover tooltip. `icon` is a Mana icon name such as `Language`,
    /// `Copy` or `Bell`; an unknown name shows `fallback` text instead.
    IconButton {
        icon: &'static str,
        fallback: &'static str,
        tooltip: String,
        size: f32,
        action: UiAction,
    },
    /// Discord's text button.
    Button { label: String, action: UiAction },
    /// Children side by side, centred vertically.
    Row { gap: f32, children: Vec<Ui> },
    /// Children below each other.
    Column { gap: f32, children: Vec<Ui> },
}

#[allow(dead_code)]
impl Ui {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text {
            text: text.into(),
            color: None,
            size: None,
            weight: None,
        }
    }

    /// Sets the colour of a [`Ui::Text`], other kinds stay unchanged.
    pub fn color(mut self, value: UiColor) -> Self {
        if let Self::Text { color, .. } = &mut self {
            *color = Some(value);
        }
        self
    }

    /// Sets the font size in pixels of a [`Ui::Text`], other kinds stay unchanged.
    pub fn size(mut self, px: f32) -> Self {
        if let Self::Text { size, .. } = &mut self {
            *size = Some(px);
        }
        self
    }

    /// Sets the font weight (400 regular, 600 semibold) of a [`Ui::Text`].
    pub fn weight(mut self, value: f32) -> Self {
        if let Self::Text { weight, .. } = &mut self {
            *weight = Some(value);
        }
        self
    }

    /// An icon button the size of the buttons in Discord's message hover bar.
    pub fn icon_button(icon: &'static str, tooltip: impl Into<String>, action: UiAction) -> Self {
        Self::IconButton {
            icon,
            fallback: "?",
            tooltip: tooltip.into(),
            size: 28.0,
            action,
        }
    }

    pub fn button(label: impl Into<String>, action: UiAction) -> Self {
        Self::Button {
            label: label.into(),
            action,
        }
    }

    pub fn row(gap: f32, children: Vec<Ui>) -> Self {
        Self::Row { gap, children }
    }

    pub fn column(gap: f32, children: Vec<Ui>) -> Self {
        Self::Column { gap, children }
    }
}
