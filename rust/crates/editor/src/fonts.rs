use std::{borrow::Cow, sync::Arc};

use gpui::{Font, FontFallbacks, FontWeight, Pixels, TextSystem, font, px};

use crate::HeadingAppearance;

pub(crate) const SF_PRO: &str = "SF Pro";
pub(crate) const SF_ARMENIAN: &str = "SF Armenian";
pub(crate) const MONTSERRAT_ARMENIAN: &str = "Montserrat arm";

macro_rules! bundled_font {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../Packages/NoietsKit/Sources/RenderKit/Resources/Fonts/",
            $name
        ))
    };
}

const LIBRON: [&[u8]; 4] = [
    bundled_font!("Libron-Regular.ttf"),
    bundled_font!("Libron-Bold.ttf"),
    bundled_font!("Libron-Italic.ttf"),
    bundled_font!("Libron-BoldItalic.ttf"),
];
const MONTSERRAT: [&[u8]; 4] = [
    bundled_font!("Montserratarm-Regular.otf"),
    bundled_font!("Montserratarm-Medium.otf"),
    bundled_font!("Montserratarm-SemiBold.otf"),
    bundled_font!("Montserratarm-Bold.otf"),
];

pub(crate) fn bundled_fonts() -> impl Iterator<Item = &'static [u8]> {
    LIBRON.into_iter().chain(MONTSERRAT)
}

pub(crate) fn register(text_system: &TextSystem) {
    #[cfg(target_os = "macos")]
    macos::register_cascade_fonts();
    text_system
        .add_fonts(bundled_fonts().map(Cow::Borrowed).collect())
        .expect("could not load the bundled editor fonts");
}

#[derive(Clone, Debug, PartialEq)]
pub struct FontRole {
    pub font: Font,
    pub size: Pixels,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeadingRole {
    pub font: FontRole,
    pub spacing_before: Pixels,
    pub spacing_after: Pixels,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EditorFonts {
    pub body: FontRole,
    pub headings: [HeadingRole; 6],
    pub quote: FontRole,
    pub code: FontRole,
    pub ordered_list_number: FontRole,
    pub unordered_marker: FontRole,
}

impl EditorFonts {
    pub(crate) fn standard(text_system: &TextSystem) -> Self {
        let names = text_system.all_font_names();
        let has_family = |family: &str| names.iter().any(|name| name == family);
        let body_family = if has_family(SF_PRO) {
            SF_PRO
        } else {
            ".SystemUIFont"
        };
        let mut cascade = Vec::new();
        if has_family(SF_ARMENIAN) {
            cascade.push(SF_ARMENIAN.into());
        }
        cascade.push(MONTSERRAT_ARMENIAN.into());
        let fallbacks = FontFallbacks(Arc::new(cascade));

        let prose = |family, size, weight| FontRole {
            font: Font {
                weight,
                fallbacks: Some(fallbacks.clone()),
                ..font(family)
            },
            size: px(size),
        };
        let base = 15.;
        Self {
            body: prose(body_family, base, FontWeight::NORMAL),
            headings: HeadingAppearance::LEVEL_DEFAULTS.map(|appearance| HeadingRole {
                font: prose(body_family, appearance.size.as_f32(), appearance.weight),
                spacing_before: appearance.spacing_before,
                spacing_after: appearance.spacing_after,
            }),
            quote: prose("Libron", base, FontWeight::NORMAL),
            code: FontRole {
                font: font(if cfg!(target_os = "macos") {
                    ".AppleSystemUIFontMonospaced"
                } else {
                    "monospace"
                }),
                size: px(base - 1.5),
            },
            ordered_list_number: prose(body_family, base, FontWeight::MEDIUM),
            unordered_marker: prose(body_family, base, FontWeight::BOLD),
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{ffi::c_void, ptr, sync::Once};

    use super::MONTSERRAT;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGDataProviderCreateWithData(
            info: *mut c_void,
            bytes: *const u8,
            size: usize,
            release_data: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize)>,
        ) -> *const c_void;
        fn CGDataProviderRelease(provider: *const c_void);
        fn CGFontCreateWithDataProvider(provider: *const c_void) -> *const c_void;
        fn CGFontRelease(font: *const c_void);
    }

    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        fn CTFontManagerRegisterGraphicsFont(
            font: *const c_void,
            error: *mut *const c_void,
        ) -> bool;
    }

    pub(super) fn register_cascade_fonts() {
        static REGISTER: Once = Once::new();
        REGISTER.call_once(|| {
            for data in MONTSERRAT {
                unsafe {
                    let provider = CGDataProviderCreateWithData(
                        ptr::null_mut(),
                        data.as_ptr(),
                        data.len(),
                        None,
                    );
                    assert!(
                        !provider.is_null(),
                        "could not open embedded Armenian font data"
                    );
                    let font = CGFontCreateWithDataProvider(provider);
                    CGDataProviderRelease(provider);
                    assert!(!font.is_null(), "could not load an embedded Armenian font");
                    CTFontManagerRegisterGraphicsFont(font, ptr::null_mut());
                    CGFontRelease(font);
                }
            }
        });
    }
}
