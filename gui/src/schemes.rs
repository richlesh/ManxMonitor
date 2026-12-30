//! The color schemes in the Colors menu.
//!
//! A scheme is the set of neon accents the meters and charts are drawn in.
//! The surfaces (panels, chart backgrounds) follow the Light/Dark theme, so
//! every scheme works with both.

/// A color as red, green, blue.
pub type Rgb = [u8; 3];

/// One color scheme.
#[derive(Debug, Clone, Copy)]
pub struct Scheme {
    pub name: &'static str,
    /// CPU, at the bottom of its meter and on its chart.
    pub cpu: Rgb,
    /// CPU, at the top of its meter.
    pub cpu_hot: Rgb,
    pub memory: Rgb,
    pub gpu: Rgb,
    pub swap: Rgb,
    /// Temperature, at the top of its meter.
    pub temp_hot: Rgb,
    pub temp: Rgb,
    pub network: Rgb,
    pub disk: Rgb,
    /// The text of the LED headers.
    pub led_text: Rgb,
}

/// The built-in schemes. The first is the default.
pub const SCHEMES: [Scheme; 5] = [
    Scheme {
        name: "Neon",
        cpu: [0x7d, 0xff, 0x4f],
        cpu_hot: [0xff, 0xe6, 0x00],
        memory: [0xff, 0x2b, 0xd6],
        gpu: [0x2f, 0x8b, 0xff],
        swap: [0xb4, 0x4c, 0xff],
        temp_hot: [0xff, 0x3b, 0x30],
        temp: [0xff, 0xb0, 0x00],
        network: [0x2f, 0xa4, 0xff],
        disk: [0x3d, 0xdc, 0x6b],
        led_text: [0x7d, 0xff, 0xd9],
    },
    Scheme {
        name: "Ocean",
        cpu: [0x35, 0xe0, 0xff],
        cpu_hot: [0x7a, 0xff, 0xd0],
        memory: [0x3d, 0x7b, 0xff],
        gpu: [0x3d, 0x7b, 0xff],
        swap: [0x8a, 0x6b, 0xff],
        temp_hot: [0xff, 0x3b, 0x30],
        temp: [0xff, 0xd1, 0x66],
        network: [0x22, 0xd3, 0xee],
        disk: [0x2e, 0xe6, 0xa6],
        led_text: [0x8f, 0xf3, 0xff],
    },
    Scheme {
        name: "Amber",
        cpu: [0xff, 0xb0, 0x00],
        cpu_hot: [0xff, 0x6a, 0x00],
        memory: [0xff, 0xcc, 0x4d],
        gpu: [0xff, 0xcc, 0x4d],
        swap: [0xff, 0x8f, 0x3d],
        temp_hot: [0xff, 0x3b, 0x30],
        temp: [0xff, 0x5a, 0x36],
        network: [0xff, 0xd2, 0x7a],
        disk: [0xff, 0xa3, 0x1a],
        led_text: [0xff, 0xc2, 0x4d],
    },
    Scheme {
        name: "Sunset",
        cpu: [0xff, 0x7a, 0x45],
        cpu_hot: [0xff, 0xd2, 0x3f],
        memory: [0xff, 0x4f, 0xa3],
        gpu: [0xff, 0x4f, 0xa3],
        swap: [0xc0, 0x5c, 0xff],
        temp_hot: [0xff, 0x3b, 0x30],
        temp: [0xff, 0xa9, 0x4d],
        network: [0xff, 0x8f, 0xb1],
        disk: [0xff, 0xc0, 0x69],
        led_text: [0xff, 0xb3, 0xc1],
    },
    Scheme {
        name: "Mono",
        cpu: [0xe6, 0xe6, 0xe6],
        cpu_hot: [0xff, 0xff, 0xff],
        memory: [0xcf, 0xcf, 0xcf],
        gpu: [0xcf, 0xcf, 0xcf],
        swap: [0xb0, 0xb0, 0xb0],
        temp_hot: [0xff, 0xff, 0xff],
        temp: [0xf0, 0xf0, 0xf0],
        network: [0xd8, 0xd8, 0xd8],
        disk: [0xc4, 0xc4, 0xc4],
        led_text: [0xf2, 0xf2, 0xf2],
    },
];

/// The position of the scheme with this name (any case); 0 (the default)
/// when there is none, so a settings file from a newer version still works.
pub fn index_of(name: &str) -> usize {
    SCHEMES
        .iter()
        .position(|s| s.name.eq_ignore_ascii_case(name.trim()))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_found_in_any_case() {
        for (i, s) in SCHEMES.iter().enumerate() {
            assert_eq!(index_of(s.name), i);
            assert_eq!(index_of(&s.name.to_uppercase()), i);
            assert_eq!(SCHEMES.iter().filter(|o| o.name == s.name).count(), 1);
        }
    }

    #[test]
    fn an_unknown_name_falls_back_to_the_default() {
        assert_eq!(index_of("Plaid"), 0);
        assert_eq!(index_of(""), 0);
    }
}
