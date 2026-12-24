//! Factorio-inspired warm industrial theme built on `rune_kit::Kit::from_palette`.

use std::sync::OnceLock;

use rune::color::hex;
use rune_kit::{Kit, PaletteFocus, PaletteSeed};

pub fn kit(dark: bool) -> &'static Kit {
    static DARK: OnceLock<Kit> = OnceLock::new();
    static LIGHT: OnceLock<Kit> = OnceLock::new();

    if dark {
        DARK.get_or_init(|| {
            Kit::from_palette(PaletteSeed {
                bg: hex("#141619").expect("valid hex"),
                fg: hex("#eceae4").expect("valid hex"),
                accent: hex("#e58e26").expect("valid hex"),
            })
        })
    } else {
        LIGHT.get_or_init(|| {
            Kit::from_palette_focus(
                PaletteSeed {
                    bg: hex("#f5f2eb").expect("valid hex"),
                    fg: hex("#1a1c20").expect("valid hex"),
                    accent: hex("#c96d12").expect("valid hex"),
                },
                PaletteFocus::Accent,
            )
        })
    }
}
