use crate::config::color::Colors;
use crate::display::color::Rgb;

/// Curated color scheme preset for the FerrumTerm Settings Panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePreset {
    pub name: &'static str,
    pub background: Rgb,
    pub foreground: Rgb,
    /// ANSI colors 0..=7: black, red, green, yellow, blue, magenta, cyan, white.
    pub normal: [Rgb; 8],
    /// ANSI colors 8..=15: black, red, green, yellow, blue, magenta, cyan, white.
    pub bright: [Rgb; 8],
}

impl ThemePreset {
    /// Applies this preset's primary, normal, and bright colors onto `colors`.
    pub fn apply_to_colors(&self, colors: &mut Colors) {
        colors.primary.background = self.background;
        colors.primary.foreground = self.foreground;

        colors.normal.black = self.normal[0];
        colors.normal.red = self.normal[1];
        colors.normal.green = self.normal[2];
        colors.normal.yellow = self.normal[3];
        colors.normal.blue = self.normal[4];
        colors.normal.magenta = self.normal[5];
        colors.normal.cyan = self.normal[6];
        colors.normal.white = self.normal[7];

        colors.bright.black = self.bright[0];
        colors.bright.red = self.bright[1];
        colors.bright.green = self.bright[2];
        colors.bright.yellow = self.bright[3];
        colors.bright.blue = self.bright[4];
        colors.bright.magenta = self.bright[5];
        colors.bright.cyan = self.bright[6];
        colors.bright.white = self.bright[7];
    }
}

/// Curated built-in theme presets shown in the FerrumTerm Settings Panel.
pub const THEME_PRESETS: &[ThemePreset] = &[
    ThemePreset {
        name: "FerrumTerm Dark",
        background: Rgb::new(0x1a, 0x1c, 0x20),
        foreground: Rgb::new(0xec, 0xee, 0xf2),
        normal: [
            Rgb::new(0x22, 0x25, 0x2a),
            Rgb::new(0xe0, 0x62, 0x62),
            Rgb::new(0x50, 0xbd, 0x83),
            Rgb::new(0xe5, 0xaa, 0x44),
            Rgb::new(0x5b, 0x94, 0xc8),
            Rgb::new(0xb3, 0x88, 0xeb),
            Rgb::new(0x4e, 0xcd, 0xc4),
            Rgb::new(0xd0, 0xd5, 0xdd),
        ],
        bright: [
            Rgb::new(0x5e, 0x66, 0x72),
            Rgb::new(0xf0, 0x80, 0x80),
            Rgb::new(0x6f, 0xd6, 0xa0),
            Rgb::new(0xf0, 0xc0, 0x66),
            Rgb::new(0x6b, 0xa8, 0xe5),
            Rgb::new(0xcb, 0xa6, 0xf7),
            Rgb::new(0x72, 0xe0, 0xd8),
            Rgb::new(0xf8, 0xfa, 0xfc),
        ],
    },
    ThemePreset {
        name: "FerrumTerm Light",
        background: Rgb::new(0xf3, 0xf4, 0xf6),
        foreground: Rgb::new(0x1d, 0x20, 0x25),
        normal: [
            Rgb::new(0x1d, 0x20, 0x25),
            Rgb::new(0xc2, 0x3a, 0x3a),
            Rgb::new(0x2e, 0x8b, 0x57),
            Rgb::new(0xbf, 0x7e, 0x1b),
            Rgb::new(0x3b, 0x6e, 0x9c),
            Rgb::new(0x7c, 0x4d, 0xff),
            Rgb::new(0x1d, 0x7a, 0x85),
            Rgb::new(0xdc, 0xe0, 0xe6),
        ],
        bright: [
            Rgb::new(0x5e, 0x66, 0x72),
            Rgb::new(0xd6, 0x50, 0x50),
            Rgb::new(0x3c, 0xa6, 0x6b),
            Rgb::new(0xd4, 0x94, 0x2a),
            Rgb::new(0x1d, 0x5f, 0xa7),
            Rgb::new(0x95, 0x75, 0xcd),
            Rgb::new(0x2b, 0x9a, 0xa8),
            Rgb::new(0xff, 0xff, 0xff),
        ],
    },
    ThemePreset {
        name: "Tokyo Night",
        background: Rgb::new(0x1a, 0x1b, 0x26),
        foreground: Rgb::new(0xc0, 0xca, 0xf5),
        normal: [
            Rgb::new(0x15, 0x16, 0x1e),
            Rgb::new(0xf7, 0x76, 0x8e),
            Rgb::new(0x9e, 0xce, 0x6a),
            Rgb::new(0xe0, 0xaf, 0x68),
            Rgb::new(0x7a, 0xa2, 0xf7),
            Rgb::new(0xbb, 0x9a, 0xf7),
            Rgb::new(0x7d, 0xcf, 0xff),
            Rgb::new(0xa9, 0xb1, 0xd6),
        ],
        bright: [
            Rgb::new(0x41, 0x48, 0x68),
            Rgb::new(0xf7, 0x76, 0x8e),
            Rgb::new(0x9e, 0xce, 0x6a),
            Rgb::new(0xe0, 0xaf, 0x68),
            Rgb::new(0x7a, 0xa2, 0xf7),
            Rgb::new(0xbb, 0x9a, 0xf7),
            Rgb::new(0x7d, 0xcf, 0xff),
            Rgb::new(0xc0, 0xca, 0xf5),
        ],
    },
    ThemePreset {
        name: "Catppuccin Mocha",
        background: Rgb::new(0x1e, 0x1e, 0x2e),
        foreground: Rgb::new(0xcd, 0xd6, 0xf4),
        normal: [
            Rgb::new(0x45, 0x47, 0x5a),
            Rgb::new(0xf3, 0x8b, 0xa8),
            Rgb::new(0xa6, 0xe3, 0xa1),
            Rgb::new(0xf9, 0xe2, 0xaf),
            Rgb::new(0x89, 0xb4, 0xfa),
            Rgb::new(0xf5, 0xc2, 0xe7),
            Rgb::new(0x94, 0xe2, 0xd5),
            Rgb::new(0xba, 0xc2, 0xde),
        ],
        bright: [
            Rgb::new(0x58, 0x5b, 0x70),
            Rgb::new(0xf3, 0x8b, 0xa8),
            Rgb::new(0xa6, 0xe3, 0xa1),
            Rgb::new(0xf9, 0xe2, 0xaf),
            Rgb::new(0x89, 0xb4, 0xfa),
            Rgb::new(0xf5, 0xc2, 0xe7),
            Rgb::new(0x94, 0xe2, 0xd5),
            Rgb::new(0xa6, 0xad, 0xc8),
        ],
    },
    ThemePreset {
        name: "Gruvbox Dark",
        background: Rgb::new(0x28, 0x28, 0x28),
        foreground: Rgb::new(0xeb, 0xdb, 0xb2),
        normal: [
            Rgb::new(0x28, 0x28, 0x28),
            Rgb::new(0xcc, 0x24, 0x1d),
            Rgb::new(0x98, 0x97, 0x1a),
            Rgb::new(0xd7, 0x99, 0x21),
            Rgb::new(0x45, 0x85, 0x88),
            Rgb::new(0xb1, 0x62, 0x86),
            Rgb::new(0x68, 0x9d, 0x6a),
            Rgb::new(0xa8, 0x99, 0x84),
        ],
        bright: [
            Rgb::new(0x92, 0x83, 0x74),
            Rgb::new(0xfb, 0x49, 0x34),
            Rgb::new(0xb8, 0xbb, 0x26),
            Rgb::new(0xfa, 0xbd, 0x2f),
            Rgb::new(0x83, 0xa5, 0x98),
            Rgb::new(0xd3, 0x86, 0x9b),
            Rgb::new(0x8e, 0xc0, 0x7c),
            Rgb::new(0xeb, 0xdb, 0xb2),
        ],
    },
    ThemePreset {
        name: "One Dark",
        background: Rgb::new(0x28, 0x2c, 0x34),
        foreground: Rgb::new(0xab, 0xb2, 0xbf),
        normal: [
            Rgb::new(0x28, 0x2c, 0x34),
            Rgb::new(0xe0, 0x6c, 0x75),
            Rgb::new(0x98, 0xc3, 0x79),
            Rgb::new(0xe5, 0xc0, 0x7b),
            Rgb::new(0x61, 0xaf, 0xef),
            Rgb::new(0xc6, 0x78, 0xdd),
            Rgb::new(0x56, 0xb6, 0xc2),
            Rgb::new(0xab, 0xb2, 0xbf),
        ],
        bright: [
            Rgb::new(0x5c, 0x63, 0x70),
            Rgb::new(0xe0, 0x6c, 0x75),
            Rgb::new(0x98, 0xc3, 0x79),
            Rgb::new(0xe5, 0xc0, 0x7b),
            Rgb::new(0x61, 0xaf, 0xef),
            Rgb::new(0xc6, 0x78, 0xdd),
            Rgb::new(0x56, 0xb6, 0xc2),
            Rgb::new(0xff, 0xff, 0xff),
        ],
    },
    ThemePreset {
        name: "Solarized Light",
        background: Rgb::new(0xfd, 0xf6, 0xe3),
        foreground: Rgb::new(0x65, 0x7b, 0x83),
        normal: [
            Rgb::new(0x07, 0x36, 0x42),
            Rgb::new(0xdc, 0x32, 0x2f),
            Rgb::new(0x85, 0x99, 0x00),
            Rgb::new(0xb5, 0x89, 0x00),
            Rgb::new(0x26, 0x8b, 0xd2),
            Rgb::new(0xd3, 0x36, 0x82),
            Rgb::new(0x2a, 0xa1, 0x98),
            Rgb::new(0xee, 0xe8, 0xd5),
        ],
        bright: [
            Rgb::new(0x00, 0x2b, 0x36),
            Rgb::new(0xcb, 0x4b, 0x16),
            Rgb::new(0x58, 0x6e, 0x75),
            Rgb::new(0x65, 0x7b, 0x83),
            Rgb::new(0x83, 0x94, 0x96),
            Rgb::new(0x6c, 0x71, 0xc4),
            Rgb::new(0x93, 0xa1, 0xa1),
            Rgb::new(0xfd, 0xf6, 0xe3),
        ],
    },
];

/// Returns the index into `THEME_PRESETS` if `colors` exactly matches one of the presets.
pub fn match_preset(colors: &Colors) -> Option<usize> {
    let normal = [
        colors.normal.black,
        colors.normal.red,
        colors.normal.green,
        colors.normal.yellow,
        colors.normal.blue,
        colors.normal.magenta,
        colors.normal.cyan,
        colors.normal.white,
    ];
    let bright = [
        colors.bright.black,
        colors.bright.red,
        colors.bright.green,
        colors.bright.yellow,
        colors.bright.blue,
        colors.bright.magenta,
        colors.bright.cyan,
        colors.bright.white,
    ];

    THEME_PRESETS.iter().position(|preset| {
        preset.background == colors.primary.background
            && preset.foreground == colors.primary.foreground
            && preset.normal == normal
            && preset.bright == bright
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_roundtrips_through_apply_and_match() {
        assert_eq!(THEME_PRESETS.len(), 7);

        for (idx, preset) in THEME_PRESETS.iter().enumerate() {
            let mut colors = Colors::default();
            preset.apply_to_colors(&mut colors);
            assert_eq!(
                match_preset(&colors),
                Some(idx),
                "preset '{}' at index {idx} failed to roundtrip",
                preset.name,
            );
        }
    }

    #[test]
    fn custom_colors_return_none() {
        let mut colors = Colors::default();
        assert_eq!(match_preset(&colors), None);

        THEME_PRESETS[0].apply_to_colors(&mut colors);
        colors.primary.background = Rgb::new(0x12, 0x34, 0x56);
        assert_eq!(match_preset(&colors), None);
    }
}
