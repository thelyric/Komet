//! Choose installed Segoe families for Windows 10 and 11.

use std::sync::OnceLock;

use windows::Win32::Graphics::DirectWrite::{IDWriteFactory, IDWriteFontCollection};
use windows::core::{BOOL, PCWSTR, w};

const FLUENT: PCWSTR = w!("Segoe Fluent Icons");
const MDL2: PCWSTR = w!("Segoe MDL2 Assets");
const VARIABLE: PCWSTR = w!("Segoe UI Variable Text");
const SEGOE_UI: PCWSTR = w!("Segoe UI");

#[derive(Default)]
struct Installed {
    fluent: bool,
    variable: bool,
}

fn installed(factory: &IDWriteFactory) -> &'static Installed {
    static FONTS: OnceLock<Installed> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut collection = None;
        if unsafe { factory.GetSystemFontCollection(&mut collection, false) }.is_err() {
            return Installed::default();
        }
        let Some(collection) = collection else {
            return Installed::default();
        };
        Installed {
            fluent: has_family(&collection, FLUENT),
            variable: has_family(&collection, VARIABLE),
        }
    })
}

fn has_family(collection: &IDWriteFontCollection, name: PCWSTR) -> bool {
    let mut index = 0;
    let mut found = BOOL(0);
    unsafe { collection.FindFamilyName(name, &mut index, &mut found) }.is_ok() && found.as_bool()
}

pub fn text(factory: &IDWriteFactory) -> PCWSTR {
    if installed(factory).variable {
        VARIABLE
    } else {
        SEGOE_UI
    }
}

pub fn icons(factory: &IDWriteFactory) -> PCWSTR {
    if installed(factory).fluent {
        FLUENT
    } else {
        MDL2
    }
}

pub fn icon_glyph(factory: &IDWriteFactory, glyph: char) -> char {
    if installed(factory).fluent {
        return glyph;
    }
    match glyph {
        '\u{E733}' => '\u{E8F8}', // Clipboard: Blocked → BlockContact
        '\u{E7C2}' => '\u{E8B3}', // Shelf: Drag all → SelectAll
        _ => glyph,
    }
}
