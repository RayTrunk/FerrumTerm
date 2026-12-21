use std::fmt::{self, Formatter};

use log::{error, warn};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

#[cfg(target_os = "macos")]
use winit::platform::macos::OptionAsAlt as WinitOptionAsAlt;
use winit::window::{Fullscreen, Theme as WinitTheme, WindowLevel as WinitWindowLevel};

use alacritty_config_derive::{ConfigDeserialize, SerdeReplace};

use crate::config::LOG_TARGET_CONFIG;
use crate::config::ui_config::{Delta, Percentage};

/// Default FerrumTerm name, used for window class identity.
pub const DEFAULT_NAME: &str = "FerrumTerm";

/// Default FerrumTerm window title, displayed next to the window icon.
pub fn default_window_title() -> String {
    format!("{DEFAULT_NAME} v{}", env!("CARGO_PKG_VERSION"))
}

#[derive(ConfigDeserialize, Serialize, Debug, Clone, PartialEq)]
pub struct WindowConfig {
    /// Initial position.
    pub position: Option<Delta<i32>>,

    /// Draw the window with title bar / borders.
    pub decorations: Decorations,

    /// Startup mode.
    pub startup_mode: StartupMode,

    /// XEmbed parent.
    #[config(skip)]
    #[serde(skip_serializing)]
    pub embed: Option<u32>,

    /// Spread out additional padding evenly.
    pub dynamic_padding: bool,

    /// Use dynamic title.
    pub dynamic_title: bool,

    /// Information to identify a particular window.
    #[config(flatten)]
    pub identity: Identity,

    /// Background opacity from 0.0 to 1.0.
    pub opacity: Percentage,

    /// Request blur behind the window.
    pub blur: bool,

    /// Windows 11 DWM system backdrop material.
    pub backdrop: WindowBackdrop,

    /// Controls which `Option` key should be treated as `Alt`.
    option_as_alt: OptionAsAlt,

    /// Resize increments.
    pub resize_increments: bool,

    /// Pixel padding.
    padding: Delta<u16>,

    /// Initial dimensions.
    dimensions: Dimensions,

    /// System decorations theme variant.
    decorations_theme_variant: Option<Theme>,

    /// Window level.
    pub level: WindowLevel,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            dynamic_title: false,
            blur: Default::default(),
            backdrop: Default::default(),
            embed: Default::default(),
            padding: Delta { x: 6, y: 4 },
            opacity: Default::default(),
            position: Default::default(),
            identity: Default::default(),
            dimensions: Default::default(),
            decorations: Default::default(),
            startup_mode: Default::default(),
            dynamic_padding: Default::default(),
            resize_increments: Default::default(),
            decorations_theme_variant: Default::default(),
            option_as_alt: Default::default(),
            level: Default::default(),
        }
    }
}

impl WindowConfig {
    #[inline]
    pub fn dimensions(&self) -> Option<Dimensions> {
        let (lines, columns) = (self.dimensions.lines, self.dimensions.columns);
        let (lines_is_non_zero, columns_is_non_zero) = (lines != 0, columns != 0);

        if lines_is_non_zero && columns_is_non_zero {
            // Return dimensions if both `lines` and `columns` are non-zero.
            Some(self.dimensions)
        } else if lines_is_non_zero || columns_is_non_zero {
            // Warn if either `columns` or `lines` is non-zero.

            let (zero_key, non_zero_key, non_zero_value) = if lines_is_non_zero {
                ("columns", "lines", lines)
            } else {
                ("lines", "columns", columns)
            };

            warn!(
                target: LOG_TARGET_CONFIG,
                "Both `lines` and `columns` must be non-zero for `window.dimensions` to take \
                 effect. Configured value of `{zero_key}` is 0 while that of `{non_zero_key}` is {non_zero_value}",
            );

            None
        } else {
            None
        }
    }

    #[inline]
    pub fn padding(&self, scale_factor: f32) -> (f32, f32) {
        let padding_x = (f32::from(self.padding.x) * scale_factor).floor();
        let padding_y = (f32::from(self.padding.y) * scale_factor).floor();
        (padding_x, padding_y)
    }

    #[inline]
    pub fn raw_padding(&self) -> (u16, u16) {
        (self.padding.x, self.padding.y)
    }

    #[inline]
    pub fn set_padding(&mut self, x: u16, y: u16) {
        self.padding = Delta { x, y };
    }

    #[inline]
    pub fn fullscreen(&self) -> Option<Fullscreen> {
        if self.startup_mode == StartupMode::Fullscreen {
            Some(Fullscreen::Borderless(None))
        } else {
            None
        }
    }

    #[inline]
    pub fn maximized(&self) -> bool {
        self.startup_mode == StartupMode::Maximized
    }

    #[cfg(target_os = "macos")]
    pub fn option_as_alt(&self) -> WinitOptionAsAlt {
        match self.option_as_alt {
            OptionAsAlt::OnlyLeft => WinitOptionAsAlt::OnlyLeft,
            OptionAsAlt::OnlyRight => WinitOptionAsAlt::OnlyRight,
            OptionAsAlt::Both => WinitOptionAsAlt::Both,
            OptionAsAlt::None => WinitOptionAsAlt::None,
        }
    }

    pub fn theme(&self) -> Option<WinitTheme> {
        self.decorations_theme_variant.map(WinitTheme::from)
    }
}

#[derive(ConfigDeserialize, Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// Window title.
    pub title: String,

    /// Window class.
    pub class: Class,
}

impl Default for Identity {
    fn default() -> Self {
        Self { title: default_window_title(), class: Default::default() }
    }
}

#[derive(ConfigDeserialize, Serialize, Default, Debug, Copy, Clone, PartialEq, Eq)]
pub enum StartupMode {
    #[default]
    Windowed,
    Maximized,
    Fullscreen,
    SimpleFullscreen,
}

#[derive(ConfigDeserialize, Serialize, Default, Debug, Copy, Clone, PartialEq, Eq)]
pub enum Decorations {
    #[default]
    Full,
    Transparent,
    Buttonless,
    None,
}

/// Window Dimensions.
///
/// Newtype to avoid passing values incorrectly.
#[derive(ConfigDeserialize, Serialize, Default, Debug, Copy, Clone, PartialEq, Eq)]
pub struct Dimensions {
    /// Window width in character columns.
    pub columns: usize,

    /// Window Height in character lines.
    pub lines: usize,
}

/// Window class hint.
#[derive(SerdeReplace, Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Class {
    pub general: String,
    pub instance: String,
}

impl Class {
    pub fn new(general: impl ToString, instance: impl ToString) -> Self {
        Self { general: general.to_string(), instance: instance.to_string() }
    }
}

impl Default for Class {
    fn default() -> Self {
        Self::new(DEFAULT_NAME, DEFAULT_NAME)
    }
}

impl<'de> Deserialize<'de> for Class {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ClassVisitor;
        impl<'a> Visitor<'a> for ClassVisitor {
            type Value = Class;

            fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
                f.write_str("a mapping")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(Self::Value { instance: value.into(), ..Self::Value::default() })
            }

            fn visit_map<M>(self, mut map: M) -> Result<Self::Value, M::Error>
            where
                M: MapAccess<'a>,
            {
                let mut class = Self::Value::default();

                while let Some((key, value)) = map.next_entry::<String, toml::Value>()? {
                    match key.as_str() {
                        "instance" => match String::deserialize(value) {
                            Ok(instance) => class.instance = instance,
                            Err(err) => {
                                error!(
                                    target: LOG_TARGET_CONFIG,
                                    "Config error: class.instance: {err}"
                                );
                            },
                        },
                        "general" => match String::deserialize(value) {
                            Ok(general) => class.general = general,
                            Err(err) => {
                                error!(
                                    target: LOG_TARGET_CONFIG,
                                    "Config error: class.instance: {err}"
                                );
                            },
                        },
                        key => warn!(target: LOG_TARGET_CONFIG, "Unrecognized class field: {key}"),
                    }
                }

                Ok(class)
            }
        }

        deserializer.deserialize_any(ClassVisitor)
    }
}

#[derive(ConfigDeserialize, Serialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionAsAlt {
    /// The left `Option` key is treated as `Alt`.
    OnlyLeft,

    /// The right `Option` key is treated as `Alt`.
    OnlyRight,

    /// Both `Option` keys are treated as `Alt`.
    Both,

    /// No special handling is applied for `Option` key.
    #[default]
    None,
}

/// System decorations theme variant.
#[derive(ConfigDeserialize, Serialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

impl From<Theme> for WinitTheme {
    fn from(theme: Theme) -> Self {
        match theme {
            Theme::Light => WinitTheme::Light,
            Theme::Dark => WinitTheme::Dark,
        }
    }
}

#[derive(ConfigDeserialize, Serialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowLevel {
    #[default]
    Normal,
    AlwaysOnTop,
}

impl From<WindowLevel> for WinitWindowLevel {
    fn from(level: WindowLevel) -> Self {
        match level {
            WindowLevel::Normal => WinitWindowLevel::Normal,
            WindowLevel::AlwaysOnTop => WinitWindowLevel::AlwaysOnTop,
        }
    }
}

/// Windows 11 DWM system backdrop material for the window.
#[derive(ConfigDeserialize, Serialize, Default, Debug, Copy, Clone, PartialEq, Eq)]
pub enum WindowBackdrop {
    #[default]
    Auto,
    None,
    Mica,
    Acrylic,
}

/// Returns `true` when `rgb` has dark perceived luminance (< 128 on 0..255 sRGB scale).
#[inline]
pub fn is_dark_background(rgb: crate::display::color::Rgb) -> bool {
    0.2126 * f32::from(rgb.r) + 0.7152 * f32::from(rgb.g) + 0.0722 * f32::from(rgb.b) < 128.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_identity_uses_ferrumterm_name() {
        assert_eq!(DEFAULT_NAME, "FerrumTerm");

        let identity = Identity::default();
        assert_eq!(identity.title, format!("FerrumTerm v{}", env!("CARGO_PKG_VERSION")));
        assert_eq!(identity.title, "FerrumTerm v1.2.0");
        assert_eq!(identity.class.general, "FerrumTerm");
        assert_eq!(identity.class.instance, "FerrumTerm");
    }

    #[test]
    fn default_window_config_disables_dynamic_title_and_uses_padding_6x4() {
        let mut cfg = WindowConfig::default();
        assert!(!cfg.dynamic_title);
        assert_eq!(cfg.raw_padding(), (6, 4));
        assert_eq!(cfg.padding(1.0), (6.0, 4.0));

        cfg.set_padding(12, 8);
        assert_eq!(cfg.raw_padding(), (12, 8));
        assert_eq!(cfg.padding(1.0), (12.0, 8.0));
    }

    #[test]
    fn window_backdrop_deserializes_all_variants() {
        use crate::config::UiConfig;

        assert_eq!(WindowConfig::default().backdrop, WindowBackdrop::Auto);
        let default_cfg: UiConfig = toml::from_str("").unwrap();
        assert_eq!(default_cfg.window.backdrop, WindowBackdrop::Auto);

        for (raw, expected) in [
            ("auto", WindowBackdrop::Auto),
            ("none", WindowBackdrop::None),
            ("mica", WindowBackdrop::Mica),
            ("acrylic", WindowBackdrop::Acrylic),
            ("Mica", WindowBackdrop::Mica),
            ("ACRYLIC", WindowBackdrop::Acrylic),
        ] {
            let cfg: UiConfig =
                toml::from_str(&format!("[window]\nbackdrop = \"{raw}\"\n")).unwrap();
            assert_eq!(cfg.window.backdrop, expected, "variant {raw:?}");
        }
    }

    #[test]
    fn is_dark_background_classifies_dark_and_light_colors() {
        use crate::display::color::Rgb;

        assert!(is_dark_background(Rgb::new(0x18, 0x18, 0x18)));
        assert!(!is_dark_background(Rgb::new(0xfd, 0xf6, 0xe3)));
        assert!(is_dark_background(Rgb::new(0x00, 0x00, 0x00)));
        assert!(!is_dark_background(Rgb::new(0xff, 0xff, 0xff)));
    }

    #[test]
    fn ui_config_prefers_dark_titlebar_and_transparency_rules() {
        use crate::config::UiConfig;
        use crate::display::color::Rgb;

        // Default dark theme without explicit decorations_theme_variant.
        let mut cfg = UiConfig::default();
        cfg.colors.primary.background = Rgb::new(0x18, 0x18, 0x18);
        assert!(cfg.prefers_dark_titlebar());
        assert!(!cfg.wants_window_transparency());

        // Light background switches titlebar to light when variant is None.
        cfg.colors.primary.background = Rgb::new(0xfd, 0xf6, 0xe3);
        assert!(!cfg.prefers_dark_titlebar());

        // Explicit decorations_theme_variant overrides background luminance.
        let forced_dark: UiConfig = toml::from_str(
            "[colors.primary]\nbackground = \"#fdf6e3\"\n[window]\ndecorations_theme_variant = \"Dark\"\n",
        )
        .unwrap();
        assert!(forced_dark.prefers_dark_titlebar());

        let forced_light: UiConfig = toml::from_str(
            "[colors.primary]\nbackground = \"#181818\"\n[window]\ndecorations_theme_variant = \"Light\"\n",
        )
        .unwrap();
        assert!(!forced_light.prefers_dark_titlebar());

        // Backdrop Mica/Acrylic enables transparency even at opacity 1.0.
        for (backdrop, expected) in [
            (WindowBackdrop::Auto, false),
            (WindowBackdrop::None, false),
            (WindowBackdrop::Mica, true),
            (WindowBackdrop::Acrylic, true),
        ] {
            cfg.window.backdrop = backdrop;
            assert_eq!(cfg.wants_window_transparency(), expected, "backdrop {backdrop:?}");
        }
    }
}
