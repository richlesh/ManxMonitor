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
pub const SCHEMES: [Scheme; 16] = [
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
    // Mono in one hue each (HSV, at Mono's brightness for every color; the
    // hot ends, white in Mono, are a pale tint of the hue): Red 0°,
    // Orange 30°, Yellow 60°, Lime 90°, Green 120°, Teal 160°, Cyan 180°,
    // Blue 210°, Purple 270°, Magenta 300°, Pink 330°.
    // Purple is a little less saturated, so each color is at least as bright
    // to the eye as pure red at that level (deep blue-violet on the dark
    // panels is too dim to read).
    Scheme {
        name: "Red",
        cpu: [0xe6, 0x00, 0x00],
        cpu_hot: [0xff, 0xa6, 0xa6],
        memory: [0xcf, 0x00, 0x00],
        gpu: [0xcf, 0x00, 0x00],
        swap: [0xb0, 0x00, 0x00],
        temp_hot: [0xff, 0xa6, 0xa6],
        temp: [0xf0, 0x00, 0x00],
        network: [0xd8, 0x00, 0x00],
        disk: [0xc4, 0x00, 0x00],
        led_text: [0xf2, 0x79, 0x79],
    },
    Scheme {
        name: "Orange",
        cpu: [0xe6, 0x73, 0x00],
        cpu_hot: [0xff, 0xd2, 0xa6],
        memory: [0xcf, 0x68, 0x00],
        gpu: [0xcf, 0x68, 0x00],
        swap: [0xb0, 0x58, 0x00],
        temp_hot: [0xff, 0xd2, 0xa6],
        temp: [0xf0, 0x78, 0x00],
        network: [0xd8, 0x6c, 0x00],
        disk: [0xc4, 0x62, 0x00],
        led_text: [0xf2, 0xb5, 0x79],
    },
    Scheme {
        name: "Yellow",
        cpu: [0xe6, 0xe6, 0x00],
        cpu_hot: [0xff, 0xff, 0xa6],
        memory: [0xcf, 0xcf, 0x00],
        gpu: [0xcf, 0xcf, 0x00],
        swap: [0xb0, 0xb0, 0x00],
        temp_hot: [0xff, 0xff, 0xa6],
        temp: [0xf0, 0xf0, 0x00],
        network: [0xd8, 0xd8, 0x00],
        disk: [0xc4, 0xc4, 0x00],
        led_text: [0xf2, 0xf2, 0x79],
    },
    Scheme {
        name: "Lime",
        cpu: [0x73, 0xe6, 0x00],
        cpu_hot: [0xd2, 0xff, 0xa6],
        memory: [0x68, 0xcf, 0x00],
        gpu: [0x68, 0xcf, 0x00],
        swap: [0x58, 0xb0, 0x00],
        temp_hot: [0xd2, 0xff, 0xa6],
        temp: [0x78, 0xf0, 0x00],
        network: [0x6c, 0xd8, 0x00],
        disk: [0x62, 0xc4, 0x00],
        led_text: [0xb5, 0xf2, 0x79],
    },
    Scheme {
        name: "Green",
        cpu: [0x00, 0xe6, 0x00],
        cpu_hot: [0xa6, 0xff, 0xa6],
        memory: [0x00, 0xcf, 0x00],
        gpu: [0x00, 0xcf, 0x00],
        swap: [0x00, 0xb0, 0x00],
        temp_hot: [0xa6, 0xff, 0xa6],
        temp: [0x00, 0xf0, 0x00],
        network: [0x00, 0xd8, 0x00],
        disk: [0x00, 0xc4, 0x00],
        led_text: [0x79, 0xf2, 0x79],
    },
    Scheme {
        name: "Teal",
        cpu: [0x00, 0xe6, 0x99],
        cpu_hot: [0xa6, 0xff, 0xe1],
        memory: [0x00, 0xcf, 0x8a],
        gpu: [0x00, 0xcf, 0x8a],
        swap: [0x00, 0xb0, 0x75],
        temp_hot: [0xa6, 0xff, 0xe1],
        temp: [0x00, 0xf0, 0xa0],
        network: [0x00, 0xd8, 0x90],
        disk: [0x00, 0xc4, 0x83],
        led_text: [0x79, 0xf2, 0xca],
    },
    Scheme {
        name: "Cyan",
        cpu: [0x00, 0xe6, 0xe6],
        cpu_hot: [0xa6, 0xff, 0xff],
        memory: [0x00, 0xcf, 0xcf],
        gpu: [0x00, 0xcf, 0xcf],
        swap: [0x00, 0xb0, 0xb0],
        temp_hot: [0xa6, 0xff, 0xff],
        temp: [0x00, 0xf0, 0xf0],
        network: [0x00, 0xd8, 0xd8],
        disk: [0x00, 0xc4, 0xc4],
        led_text: [0x79, 0xf2, 0xf2],
    },
    Scheme {
        name: "Blue",
        cpu: [0x00, 0x73, 0xe6],
        cpu_hot: [0xa6, 0xd2, 0xff],
        memory: [0x00, 0x68, 0xcf],
        gpu: [0x00, 0x68, 0xcf],
        swap: [0x00, 0x58, 0xb0],
        temp_hot: [0xa6, 0xd2, 0xff],
        temp: [0x00, 0x78, 0xf0],
        network: [0x00, 0x6c, 0xd8],
        disk: [0x00, 0x62, 0xc4],
        led_text: [0x79, 0xb5, 0xf2],
    },
    Scheme {
        name: "Purple",
        cpu: [0x97, 0x48, 0xe6],
        cpu_hot: [0xd6, 0xad, 0xff],
        memory: [0x88, 0x40, 0xcf],
        gpu: [0x88, 0x40, 0xcf],
        swap: [0x72, 0x35, 0xb0],
        temp_hot: [0xd6, 0xad, 0xff],
        temp: [0x9e, 0x4c, 0xf0],
        network: [0x8d, 0x43, 0xd8],
        disk: [0x80, 0x3c, 0xc4],
        led_text: [0xbc, 0x86, 0xf2],
    },
    Scheme {
        name: "Magenta",
        cpu: [0xe6, 0x00, 0xe6],
        cpu_hot: [0xff, 0xa6, 0xff],
        memory: [0xcf, 0x00, 0xcf],
        gpu: [0xcf, 0x00, 0xcf],
        swap: [0xb0, 0x00, 0xb0],
        temp_hot: [0xff, 0xa6, 0xff],
        temp: [0xf0, 0x00, 0xf0],
        network: [0xd8, 0x00, 0xd8],
        disk: [0xc4, 0x00, 0xc4],
        led_text: [0xf2, 0x79, 0xf2],
    },
    Scheme {
        name: "Pink",
        cpu: [0xe6, 0x00, 0x73],
        cpu_hot: [0xff, 0xa6, 0xd2],
        memory: [0xcf, 0x00, 0x68],
        gpu: [0xcf, 0x00, 0x68],
        swap: [0xb0, 0x00, 0x58],
        temp_hot: [0xff, 0xa6, 0xd2],
        temp: [0xf0, 0x00, 0x78],
        network: [0xd8, 0x00, 0x6c],
        disk: [0xc4, 0x00, 0x62],
        led_text: [0xf2, 0x79, 0xb5],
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
    fn the_hued_monos_follow_mono_in_their_own_hue() {
        let mono = &SCHEMES[index_of("Mono")];
        assert_eq!(index_of("Red"), index_of("Mono") + 1, "below Mono");
        for (name, hue) in [
            ("Red", 0.0),
            ("Orange", 30.0),
            ("Yellow", 60.0),
            ("Lime", 90.0),
            ("Green", 120.0),
            ("Teal", 160.0),
            ("Cyan", 180.0),
            ("Blue", 210.0),
            ("Purple", 270.0),
            ("Magenta", 300.0),
            ("Pink", 330.0),
        ] {
            let s = &SCHEMES[index_of(name)];
            assert_eq!(s.name, name);
            for (c, m) in [
                (s.cpu, mono.cpu),
                (s.memory, mono.memory),
                (s.disk, mono.disk),
            ] {
                // Full saturation at Mono's brightness: the brightest channel
                // is Mono's gray, and the hue is the scheme's.
                assert_eq!(*c.iter().max().unwrap(), m[0], "{name}");
                assert!((hue_of(c) - hue).abs() < 1.5, "{name}: {}", hue_of(c));
            }
        }
    }

    fn hue_of([r, g, b]: Rgb) -> f32 {
        let (r, g, b) = (r as f32, g as f32, b as f32);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let d = max - min;
        let h = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        h * 60.0
    }

    #[test]
    fn an_unknown_name_falls_back_to_the_default() {
        assert_eq!(index_of("Plaid"), 0);
        assert_eq!(index_of(""), 0);
    }
}
