//! Fonts and text layout (M1 plan §3).
//!
//! Primary family Inter for every language; glyphs Inter lacks fall back to vivo Sans, then
//! Microsoft YaHei, then the system fallback. Curly quotes are forced to the CJK or Latin family
//! by context (`mindoms_core::text`). Font files are not in the repository: the installer puts
//! them in `<install dir>\fonts\`; when they are missing, the system fonts are used.

use std::path::{Path, PathBuf};

use mindoms_core::text::{font_overrides, OverrideFamily};
use windows::core::{Interface, Result, HSTRING, PCWSTR};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteFactory3, IDWriteFactory7, IDWriteFontCollection1, IDWriteFontFallback,
    IDWriteTextLayout, IDWriteTextLayout2, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_UNICODE_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP,
};

/// The Latin family (bundled, OFL).
pub const LATIN_FAMILY: &str = "Inter";
/// CJK families in fallback order: vivo Sans (bundled by the installer), then Microsoft YaHei.
pub const CJK_FAMILIES: [&str; 2] = ["vivo Sans", "Microsoft YaHei UI"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Medium,
    Semibold,
    Bold,
}

impl Weight {
    fn dwrite(self) -> DWRITE_FONT_WEIGHT {
        match self {
            Weight::Regular => DWRITE_FONT_WEIGHT_REGULAR,
            Weight::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
            Weight::Semibold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            Weight::Bold => DWRITE_FONT_WEIGHT_BOLD,
        }
    }
}

/// Text size and weight, size in device-independent pixels (1 pt at 96 DPI).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: Weight,
}

/// The font collection and fallback chain for this process.
pub struct Fonts {
    factory: IDWriteFactory,
    collection: IDWriteFontCollection1,
    fallback: IDWriteFontFallback,
    latin: String,
    cjk: String,
    locale: String,
}

/// Font files shipped next to the executables.
pub fn bundled_font_dir() -> PathBuf {
    mindoms_common::win::exe_dir().join("fonts")
}

fn font_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"))
        })
        .collect()
}

fn has_family(collection: &IDWriteFontCollection1, name: &str) -> bool {
    let mut index = 0;
    let mut exists = windows::core::BOOL(0);
    let n = HSTRING::from(name);
    // SAFETY: out pointers valid.
    unsafe {
        collection
            .FindFamilyName(&n, &mut index, &mut exists)
            .is_ok()
            && exists.as_bool()
    }
}

fn range(first: u32, last: u32) -> DWRITE_UNICODE_RANGE {
    DWRITE_UNICODE_RANGE { first, last }
}

impl Fonts {
    pub fn new(factory: &IDWriteFactory7) -> Result<Self> {
        // SAFETY: plain DirectWrite calls with valid arguments.
        unsafe {
            let builder = factory.CreateFontSetBuilder()?;
            for f in font_files(&bundled_font_dir()) {
                let p = HSTRING::from(f.as_os_str());
                if let Err(e) = builder.AddFontFile(&p) {
                    tracing::warn!("cannot load font {}: {e}", f.display());
                }
            }
            builder.AddFontSet(&factory.GetSystemFontSet(false)?)?;
            let set = builder.CreateFontSet()?;
            let f3: IDWriteFactory3 = factory.cast()?;
            let collection = f3.CreateFontCollectionFromFontSet(&set)?;

            let latin = if has_family(&collection, LATIN_FAMILY) {
                LATIN_FAMILY.to_owned()
            } else {
                tracing::warn!("{LATIN_FAMILY} not found; using Segoe UI Variable");
                "Segoe UI Variable Text".to_owned()
            };
            let cjk = CJK_FAMILIES
                .iter()
                .find(|f| has_family(&collection, f))
                .map_or("Microsoft YaHei UI", |v| v)
                .to_owned();
            if cjk != CJK_FAMILIES[0] {
                tracing::info!("{} not found; CJK text uses {cjk}", CJK_FAMILIES[0]);
            }

            let fb = factory.CreateFontFallbackBuilder()?;
            let cjk_ranges = [
                range(0x2E80, 0x2FDF), // CJK radicals
                range(0x3000, 0x303F), // CJK symbols and punctuation
                range(0x3040, 0x30FF), // kana
                range(0x3100, 0x312F), // bopomofo
                range(0x3190, 0x31FF),
                range(0x3200, 0x33FF), // enclosed / compatibility
                range(0x3400, 0x4DBF), // extension A
                range(0x4E00, 0x9FFF), // unified ideographs
                range(0xF900, 0xFAFF), // compatibility ideographs
                range(0xFE30, 0xFE4F), // vertical forms
                range(0xFF00, 0xFFEF), // full-width forms
                range(0x20000, 0x3FFFF),
            ];
            let cjk_names: Vec<HSTRING> = CJK_FAMILIES.iter().map(|s| HSTRING::from(*s)).collect();
            let cjk_ptrs: Vec<*const u16> = cjk_names.iter().map(|s| s.as_ptr()).collect();
            fb.AddMapping(
                &cjk_ranges,
                &cjk_ptrs,
                &collection,
                PCWSTR::null(),
                PCWSTR::null(),
                1.0,
            )?;
            // Everything else that the primary family lacks: Inter, then the Windows UI font.
            let latin_names = [
                HSTRING::from(LATIN_FAMILY),
                HSTRING::from("Segoe UI Variable Text"),
                HSTRING::from("Segoe UI"),
            ];
            let latin_ptrs: Vec<*const u16> = latin_names.iter().map(|s| s.as_ptr()).collect();
            fb.AddMapping(
                &[
                    range(0x0000, 0x024F),
                    range(0x0370, 0x04FF),
                    range(0x2000, 0x206F),
                ],
                &latin_ptrs,
                &collection,
                PCWSTR::null(),
                PCWSTR::null(),
                1.0,
            )?;
            fb.AddMappings(&factory.GetSystemFontFallback()?)?;
            let fallback = fb.CreateFontFallback()?;

            Ok(Self {
                factory: factory.cast()?,
                collection,
                fallback,
                latin,
                cjk,
                locale: "zh-CN".to_owned(),
            })
        }
    }

    /// Locale used for glyph selection (CJK variants differ by locale).
    pub fn set_locale(&mut self, tag: &str) {
        self.locale = tag.to_owned();
    }

    /// Lay out one line of text. `max_width` may be `f32::MAX`.
    pub fn layout(
        &self,
        text: &str,
        style: TextStyle,
        max_width: f32,
        height: f32,
    ) -> Result<IDWriteTextLayout> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let family = HSTRING::from(self.latin.as_str());
        let locale = HSTRING::from(self.locale.as_str());
        // SAFETY: plain DirectWrite calls; buffers outlive them.
        unsafe {
            let format = self.factory.CreateTextFormat(
                &family,
                &self.collection,
                style.weight.dwrite(),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                style.size,
                &locale,
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let layout = self
                .factory
                .CreateTextLayout(&wide, &format, max_width, height)?;
            let l2: IDWriteTextLayout2 = layout.cast()?;
            l2.SetFontFallback(&self.fallback)?;
            let latin = HSTRING::from(self.latin.as_str());
            let cjk = HSTRING::from(self.cjk.as_str());
            for o in font_overrides(text) {
                let name = match o.family {
                    OverrideFamily::Latin => &latin,
                    OverrideFamily::Cjk => &cjk,
                };
                layout.SetFontFamilyName(
                    name,
                    DWRITE_TEXT_RANGE {
                        startPosition: o.start,
                        length: o.len,
                    },
                )?;
            }
            Ok(layout)
        }
    }

    /// Width and height of a layout's text.
    pub fn measure(layout: &IDWriteTextLayout) -> (f32, f32) {
        let mut m = DWRITE_TEXT_METRICS::default();
        // SAFETY: valid out struct.
        unsafe {
            let _ = layout.GetMetrics(&mut m);
        }
        (m.widthIncludingTrailingWhitespace, m.height)
    }

    /// Width of `text` in DIPs.
    pub fn text_width(&self, text: &str, style: TextStyle) -> f32 {
        self.layout(text, style, f32::MAX, style.size * 2.0)
            .map(|l| Self::measure(&l).0)
            .unwrap_or(0.0)
    }
}
