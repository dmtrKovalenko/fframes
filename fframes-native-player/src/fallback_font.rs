use std::{cell::RefCell, collections::HashMap};

use fframes_skia_renderer::skia_safe::{Canvas, Font, FontMgr, FontStyle, Paint, Point};
use unicode_segmentation::UnicodeSegmentation;

/// System font fallback for the review UI's simple text layout.
pub(crate) struct FallbackFont {
    pub(crate) base: Font,
    manager: FontMgr,
    family: String,
    style: FontStyle,
    fallback: RefCell<HashMap<char, Option<Font>>>,
}

impl FallbackFont {
    pub(crate) fn new(base: Font, manager: FontMgr) -> Self {
        let face = base.typeface();
        Self {
            base,
            manager,
            family: face.family_name(),
            style: face.font_style(),
            fallback: RefCell::default(),
        }
    }

    fn char_font<'a>(&'a self, cache: &'a mut HashMap<char, Option<Font>>, ch: char) -> &'a Font {
        cache
            .entry(ch)
            .or_insert_with(|| {
                let codepoint = ch as i32;
                if self.base.unichar_to_glyph(codepoint) != 0 {
                    return None;
                }
                let face = self.manager.match_family_style_character(
                    &self.family,
                    self.style,
                    &[],
                    codepoint,
                )?;
                let mut font = self.base.clone();
                font.set_typeface(face);
                Some(font)
            })
            .as_ref()
            .unwrap_or(&self.base)
    }

    fn cluster_font(&self, cluster: &str, cache: &mut HashMap<char, Option<Font>>) -> Option<Font> {
        let chars = cluster.chars().filter(|ch| {
            !matches!(ch, '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
        });
        let covers = |font: &Font| {
            chars
                .clone()
                .all(|ch| font.unichar_to_glyph(ch as i32) != 0)
        };
        if covers(&self.base) {
            return Some(self.base.clone());
        }
        chars.clone().find_map(|ch| {
            let font = self.char_font(cache, ch);
            covers(font).then(|| font.clone())
        })
    }

    fn runs(&self, text: &str, mut visit: impl FnMut(&str, &Font, bool)) {
        let mut cache = self.fallback.borrow_mut();
        let mut start = 0;
        let mut current = self.base.clone();
        let mut push = |end, font: &Font| {
            if *font != current {
                if start < end {
                    visit(&text[start..end], &current, true);
                }
                start = end;
                current = font.clone();
            }
        };
        for (offset, cluster) in text.grapheme_indices(true) {
            // Prefer one font for a combining sequence when it covers the whole cluster.
            if cluster.chars().nth(1).is_some()
                && let Some(font) = self.cluster_font(cluster, &mut cache)
            {
                push(offset, &font);
            } else {
                for (index, ch) in cluster.char_indices() {
                    push(offset + index, self.char_font(&mut cache, ch));
                }
            }
        }
        if start < text.len() {
            visit(&text[start..], &current, false);
        }
    }

    pub(crate) fn width(&self, text: &str) -> f32 {
        let mut width = 0.;
        self.runs(text, |run, font, _| width += font.measure_str(run, None).0);
        width
    }

    pub(crate) fn draw(
        &self,
        canvas: &Canvas,
        text: &str,
        origin: impl Into<Point>,
        paint: &Paint,
    ) {
        let mut origin = origin.into();
        self.runs(text, |run, font, more| {
            canvas.draw_str(run, origin, font, paint);
            if more {
                origin.x += font.measure_str(run, None).0;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fframes_skia_renderer::skia_safe::surfaces;

    #[test]
    fn measures_and_draws_japanese_between_latin_runs() {
        let manager = FontMgr::new();
        let style = FontStyle::normal();
        let family = if cfg!(windows) { "Segoe UI" } else { "Arial" };
        let ch = 'こ' as i32;
        let fonts = manager.match_family_style(family, style).and_then(|latin| {
            let japanese =
                manager.match_family_style_character(latin.family_name(), style, &[], ch)?;
            Some((latin, japanese))
        });
        if cfg!(target_os = "macos") {
            assert!(
                fonts.is_some(),
                "Arial and Japanese fallback should be installed"
            );
        }
        let Some((latin, japanese)) = fonts else {
            return;
        };
        assert_eq!(latin.unichar_to_glyph(ch), 0);
        assert_ne!(japanese.unichar_to_glyph(ch), 0);
        let base = Font::from_typeface(latin, 14.);
        let fallback = Font::from_typeface(japanese, 14.);
        let font = FallbackFont::new(base.clone(), manager);
        let paint = Paint::default();
        let origin = (5., 20.);
        for japanese in ["こ", "こ\u{3099}"] {
            if japanese
                .chars()
                .any(|ch| fallback.unichar_to_glyph(ch as i32) == 0)
            {
                continue;
            }
            let text = format!("A{japanese}B");
            let mut actual = surfaces::raster_n32_premul((60, 30)).unwrap();
            let mut expected = surfaces::raster_n32_premul((60, 30)).unwrap();
            font.draw(actual.canvas(), &text, origin, &paint);
            let mut x = origin.0;
            for (run, face) in [("A", &base), (japanese, &fallback), ("B", &base)] {
                expected.canvas().draw_str(run, (x, origin.1), face, &paint);
                x += face.measure_str(run, None).0;
            }
            assert!((font.width(&text) - (x - origin.0)).abs() < 0.001);
            assert_eq!(
                actual.peek_pixels().unwrap().bytes(),
                expected.peek_pixels().unwrap().bytes()
            );
        }
    }
}
