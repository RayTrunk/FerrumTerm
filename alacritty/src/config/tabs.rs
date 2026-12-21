use serde::Serialize;

use alacritty_config_derive::ConfigDeserialize;

/// Controls when the tab bar is displayed.
#[derive(ConfigDeserialize, Serialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabBarVisibility {
    /// Always show the tab bar, even with a single tab.
    #[default]
    Always,

    /// Show the tab bar only when two or more tabs are open.
    Auto,

    /// Never show the tab bar.
    Never,
}

/// Tab bar configuration (`[tabs]` in `ferrumterm.toml`).
#[derive(ConfigDeserialize, Serialize, Default, Debug, Clone, PartialEq, Eq)]
pub struct TabsConfig {
    /// Tab bar visibility mode.
    pub visibility: TabBarVisibility,
}

impl TabsConfig {
    /// Return whether the tab bar should be visible for the given number of open tabs.
    #[inline]
    pub fn is_bar_visible(&self, tab_count: usize) -> bool {
        match self.visibility {
            TabBarVisibility::Always => true,
            TabBarVisibility::Auto => tab_count > 1,
            TabBarVisibility::Never => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::UiConfig;

    #[test]
    fn default_tabs_config_is_always_visible() {
        let config = TabsConfig::default();
        assert_eq!(config.visibility, TabBarVisibility::Always);
        assert!(config.is_bar_visible(1));
        assert!(config.is_bar_visible(3));
    }

    #[test]
    fn visibility_modes_deserialize_from_toml() {
        let always: UiConfig = toml::from_str("[tabs]\nvisibility = \"always\"\n").unwrap();
        assert_eq!(always.tabs.visibility, TabBarVisibility::Always);
        assert!(always.tabs.is_bar_visible(1));

        let auto: UiConfig = toml::from_str("[tabs]\nvisibility = \"auto\"\n").unwrap();
        assert_eq!(auto.tabs.visibility, TabBarVisibility::Auto);
        assert!(!auto.tabs.is_bar_visible(1));
        assert!(auto.tabs.is_bar_visible(2));

        let never: UiConfig = toml::from_str("[tabs]\nvisibility = \"never\"\n").unwrap();
        assert_eq!(never.tabs.visibility, TabBarVisibility::Never);
        assert!(!never.tabs.is_bar_visible(1));
        assert!(!never.tabs.is_bar_visible(5));
    }
}
