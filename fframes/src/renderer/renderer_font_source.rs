use crate::usvgr::fontdb::{self, Family, Query, Weight};
use crate::{FontFace, FontStretch, FontStyle};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// Advances of the 256 characters that share the upper byte of their code point.
type AdvancePage = [Option<u16>; 256];

struct LoadedFace {
    data: Arc<dyn AsRef<[u8]> + Sync + Send>,
    face_index: u32,
    monospaced: bool,
    units_per_em: u16,
    ascii_advance: [Option<u16>; 128],
    /// The rest of the Basic Multilingual Plane, one page per 256 code points. A page is
    /// filled the first time one of its characters is measured and read without a lock
    /// after that, so render threads measuring the same text do not contend.
    bmp_advance: [OnceLock<Box<AdvancePage>>; 256],
    /// Characters above U+FFFF (emoji, rare CJK).
    astral_advance: RwLock<HashMap<char, Option<u16>>>,
}

impl std::fmt::Debug for LoadedFace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedFace")
            .field("face_index", &self.face_index)
            .field("monospaced", &self.monospaced)
            .field("units_per_em", &self.units_per_em)
            .field("data_len", &self.data.as_ref().as_ref().len())
            .finish_non_exhaustive()
    }
}

impl LoadedFace {
    fn parse(data: Arc<dyn AsRef<[u8]> + Sync + Send>, face_index: u32) -> Option<Self> {
        let face = crate::ttf_parser::Face::parse(data.as_ref().as_ref(), face_index).ok()?;
        let ascii_advance =
            std::array::from_fn(|code| glyph_advance(&face, char::from(u8::try_from(code).ok()?)));

        Some(Self {
            monospaced: face.is_monospaced(),
            units_per_em: face.units_per_em(),
            ascii_advance,
            bmp_advance: [const { OnceLock::new() }; 256],
            astral_advance: RwLock::new(HashMap::new()),
            data,
            face_index,
        })
    }

    #[inline]
    fn advance(&self, ch: char) -> Option<u16> {
        match self.ascii_advance.get(ch as usize) {
            Some(&advance) => advance,
            None => self.non_ascii_advance(ch),
        }
    }

    // Out of line on purpose: inlined into `advance` it made ASCII text 0.4 ns per character
    // slower to measure.
    #[inline(never)]
    fn non_ascii_advance(&self, ch: char) -> Option<u16> {
        let code = ch as usize;
        if let Some(page) = self.bmp_advance.get(code >> 8) {
            let page = page.get_or_init(|| self.load_page(code >> 8));
            return page[code & 0xff];
        }
        if let Some(&cached) = self.astral_advance.read().get(&ch) {
            return cached;
        }
        let advance = self.parse_face().and_then(|face| glyph_advance(&face, ch));
        self.astral_advance.write().insert(ch, advance);
        advance
    }

    fn parse_face(&self) -> Option<crate::ttf_parser::Face<'_>> {
        crate::ttf_parser::Face::parse(self.data.as_ref().as_ref(), self.face_index).ok()
    }

    fn load_page(&self, page: usize) -> Box<AdvancePage> {
        let face = self.parse_face();
        Box::new(std::array::from_fn(|low| {
            // Surrogates are not characters and stay `None`.
            let ch = char::from_u32(u32::try_from((page << 8) | low).ok()?)?;
            glyph_advance(face.as_ref()?, ch)
        }))
    }
}

fn glyph_advance(face: &crate::ttf_parser::Face<'_>, ch: char) -> Option<u16> {
    face.tables().hmtx?.advance(face.glyph_index(ch)?)
}

/// The bytes of a font file, shared by everything that reads the font.
///
/// On Unix the file is memory mapped: a font stays loaded for as long as its media directory
/// or font source lives, and a mapping costs only the pages that are read, which the system
/// shares with every other mapping of the file and takes back under memory pressure. Like
/// fontdb, which maps the same files to draw text, this expects a font file to be replaced
/// by a rename and not truncated while it is in use.
///
/// Other systems read the file: Windows does not let a mapped file be replaced or deleted.
pub(crate) fn font_file_data(path: &Path) -> std::io::Result<Arc<dyn AsRef<[u8]> + Sync + Send>> {
    #[cfg(unix)]
    {
        let file = std::fs::File::open(path)?;
        // An empty file cannot be mapped, it is read (and rejected by the font parser) below.
        if file.metadata()?.len() > 0 {
            // SAFETY: the mapping is read-only. The file must not be truncated while it is
            // mapped, see above.
            return Ok(Arc::new(unsafe { memmap2::Mmap::map(&file)? }));
        }
    }
    Ok(Arc::new(std::fs::read(path)?))
}

#[derive(Debug)]
pub(crate) struct RendererFont(Arc<LoadedFace>);

impl crate::FontFace<'_> for RendererFont {
    fn is_monospaced(&self) -> Option<bool> {
        Some(self.0.monospaced)
    }

    fn resolve_char_width(&self, font_size: usize, char: char) -> Option<usize> {
        let advance = self.0.advance(char)?;
        Some(font_size * usize::from(advance) / usize::from(self.0.units_per_em))
    }
}

#[derive(Debug)]
pub struct RendererFontSource {
    fontdb: fontdb::Database,
    faces: RwLock<HashMap<fontdb::ID, Arc<LoadedFace>>>,
}

impl RendererFontSource {
    pub(crate) fn new() -> Self {
        Self {
            fontdb: fontdb::Database::new(),
            faces: RwLock::new(HashMap::new()),
        }
    }

    pub fn as_db_ref(&self) -> &fontdb::Database {
        &self.fontdb
    }

    /// Read the fonts from the folder
    pub fn read_folder(&mut self, path: impl AsRef<Path>) {
        self.fontdb.load_fonts_dir(path);
    }

    /// Loads the fonts installed on the system (see `RenderOptions::load_system_fonts`).
    pub fn load_system_fonts(&mut self) {
        self.fontdb.load_system_fonts();
    }

    fn load_face(&self, font_id: fontdb::ID) -> Option<Arc<LoadedFace>> {
        if let Some(face) = self.faces.read().get(&font_id) {
            return Some(Arc::clone(face));
        }

        let face_info = self.fontdb.face(font_id)?;
        let data: Arc<dyn AsRef<[u8]> + Sync + Send> = match &face_info.source {
            fontdb::Source::Binary(data) | fontdb::Source::SharedFile(_, data) => Arc::clone(data),
            fontdb::Source::File(path) => font_file_data(path).ok()?,
        };
        let loaded = Arc::new(LoadedFace::parse(data, face_info.index)?);

        let mut faces = self.faces.write();
        let entry = faces.entry(font_id).or_insert(loaded);
        Some(Arc::clone(entry))
    }
}

impl<'a> crate::FontSource<'a> for RendererFontSource {
    fn resolve_font(
        &'a self,
        font_name: &str,
        font_weight: u16,
        font_style: FontStyle,
        font_stretch: FontStretch,
    ) -> Option<Box<dyn FontFace<'a> + 'a>> {
        let font_id = self.fontdb.query(&Query {
            families: &[Family::Name(font_name)],
            weight: Weight(font_weight),
            style: match font_style {
                FontStyle::Normal => fontdb::Style::Normal,
                FontStyle::Italic => fontdb::Style::Italic,
                FontStyle::Oblique => fontdb::Style::Oblique,
            },
            stretch: match font_stretch {
                FontStretch::ExtraCondensed => fontdb::Stretch::ExtraCondensed,
                FontStretch::UltraCondensed => fontdb::Stretch::UltraCondensed,
                FontStretch::Condensed => fontdb::Stretch::Condensed,
                FontStretch::SemiCondensed => fontdb::Stretch::SemiCondensed,
                FontStretch::Normal => fontdb::Stretch::Normal,
                FontStretch::SemiExpanded => fontdb::Stretch::SemiExpanded,
                FontStretch::Expanded => fontdb::Stretch::Expanded,
                FontStretch::ExtraExpanded => fontdb::Stretch::ExtraExpanded,
                FontStretch::UltraExpanded => fontdb::Stretch::UltraExpanded,
            },
        })?;

        Some(Box::new(RendererFont(self.load_face(font_id)?)))
    }

    fn fontdb(&self) -> Option<&fontdb::Database> {
        Some(&self.fontdb)
    }

    fn add_font(&mut self, _filename: String, font_data: Arc<dyn AsRef<[u8]> + Sync + Send>) {
        self.fontdb
            .load_font_source(fontdb::Source::Binary(font_data));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FontSource;

    const MEDIA_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/hello-world/media");
    const DM_SANS_PATH: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../examples/hello-world/media/DMSans-Medium.ttf"
    );
    const MONO_PATH: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../examples/hello-world/media/JetBrainsMono-Regular.ttf"
    );

    #[test]
    fn binary_and_file_fonts_measure_identically() {
        let bytes = std::fs::read(DM_SANS_PATH).expect("DM Sans test font exists");
        let mut binary_source = RendererFontSource::new();
        binary_source.add_font("DMSans-Medium.ttf".into(), Arc::new(bytes));

        let mut file_source = RendererFontSource::new();
        file_source.read_folder(MEDIA_DIR);

        let binary_face = binary_source
            .resolve_font("DM Sans", 500, FontStyle::Normal, FontStretch::Normal)
            .expect("binary DM Sans resolves");
        let file_face = file_source
            .resolve_font("DM Sans", 500, FontStyle::Normal, FontStretch::Normal)
            .expect("file-backed DM Sans resolves");

        assert_eq!(binary_face.is_monospaced(), Some(false));
        assert_eq!(file_face.is_monospaced(), Some(false));
        let raw_bytes = std::fs::read(DM_SANS_PATH).expect("DM Sans test font exists");
        let raw_face = crate::ttf_parser::Face::parse(&raw_bytes, 0).expect("raw DM Sans parses");
        let expected_width = |ch: char| -> Option<usize> {
            let glyph_id = raw_face.glyph_index(ch)?;
            Some(
                32 * usize::from(raw_face.tables().hmtx?.advance(glyph_id)?)
                    / usize::from(raw_face.units_per_em()),
            )
        };
        for ch in "Hello, fframes! 0123456789 café — … 🦀 Żółć Привіт ₴ 你好 \u{ffff} 𝄞".chars()
        {
            let expected = expected_width(ch);
            assert_eq!(
                binary_face.resolve_char_width(32, ch),
                expected,
                "binary mismatch for {ch:?}"
            );
            assert_eq!(
                file_face.resolve_char_width(32, ch),
                expected,
                "file mismatch for {ch:?}"
            );
        }
        // Repeated non-ASCII lookups (present and missing) stay consistent via the page and astral caches.
        assert_eq!(binary_face.resolve_char_width(32, 'é'), expected_width('é'));
        assert_eq!(binary_face.resolve_char_width(32, '🦀'), None);
        assert_eq!(file_face.resolve_char_width(32, 'ł'), expected_width('ł'));

        let mono_face = file_source
            .resolve_font(
                "JetBrains Mono",
                400,
                FontStyle::Normal,
                FontStretch::Normal,
            )
            .expect("file-backed JetBrains Mono resolves");
        assert_eq!(mono_face.is_monospaced(), Some(true));
        assert_eq!(
            mono_face.resolve_char_width(32, 'i'),
            mono_face.resolve_char_width(32, 'W')
        );
    }

    #[test]
    fn media_fonts_are_borrowed_from_the_provider_not_copied() {
        // What a media provider hands to `add_font`: bytes it owns for as long as it lives.
        let media_font: Arc<dyn AsRef<[u8]> + Sync + Send> =
            Arc::new(std::fs::read(DM_SANS_PATH).expect("DM Sans test font exists"));
        let media_bytes = media_font.as_ref().as_ref().as_ptr_range();

        let mut source = RendererFontSource::new();
        source.add_font("DMSans-Medium.ttf".into(), Arc::clone(&media_font));
        let font_id = source.fontdb.faces().next().expect("face is registered").id;

        let first = source.load_face(font_id).expect("face loads");
        let second = source
            .load_face(font_id)
            .expect("face loads from the cache");
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.data.as_ref().as_ref().as_ptr_range(), media_bytes);

        // The cache holds the provider's allocation and goes away with the font source.
        drop((first, second, source));
        assert_eq!(Arc::strong_count(&media_font), 1);
    }

    #[test]
    fn font_file_data_gives_the_bytes_of_the_file() {
        let data = font_file_data(Path::new(DM_SANS_PATH)).expect("DM Sans test font exists");
        let read = std::fs::read(DM_SANS_PATH).expect("DM Sans test font exists");
        assert!(data.as_ref().as_ref() == read.as_slice());

        // An empty file cannot be mapped. It is still not an error to open one.
        let empty = std::env::temp_dir().join(format!("fframes-empty-{}.ttf", std::process::id()));
        std::fs::write(&empty, b"").expect("write empty file");
        let data = font_file_data(&empty).expect("empty file opens");
        let bytes: &[u8] = data.as_ref().as_ref();
        assert_eq!(bytes, b"");
        let _ = std::fs::remove_file(&empty);

        assert!(font_file_data(Path::new("/no/such/font.ttf")).is_err());
    }

    #[test]
    fn resolve_font_caches_loaded_faces_across_calls_and_threads() {
        let temp_dir =
            std::env::temp_dir().join(format!("fframes-font-cache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).expect("create temp font dir");
        let temp_dm = temp_dir.join("DMSans-Medium.ttf");
        let temp_mono = temp_dir.join("JetBrainsMono-Regular.ttf");
        std::fs::copy(DM_SANS_PATH, &temp_dm).expect("copy DM Sans");
        std::fs::copy(MONO_PATH, &temp_mono).expect("copy JetBrains Mono");

        let mut source = RendererFontSource::new();
        source.read_folder(&temp_dir);

        // Concurrent initial lookups on shared and distinct file-backed fonts.
        let (dm_width, mono_width) = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|i| {
                    let source = &source;
                    scope.spawn(move || {
                        if i % 2 == 0 {
                            source
                                .resolve_font(
                                    "DM Sans",
                                    500,
                                    FontStyle::Normal,
                                    FontStretch::Normal,
                                )
                                .expect("DM Sans resolves")
                                .resolve_char_width(32, 'A')
                                .expect("DM Sans 'A' width")
                        } else {
                            source
                                .resolve_font(
                                    "JetBrains Mono",
                                    400,
                                    FontStyle::Normal,
                                    FontStretch::Normal,
                                )
                                .expect("JetBrains Mono resolves")
                                .resolve_char_width(32, 'A')
                                .expect("JetBrains Mono 'A' width")
                        }
                    })
                })
                .collect();
            let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
            for pair in results.as_chunks::<2>().0 {
                assert_eq!(pair[0], results[0]);
                assert_eq!(pair[1], results[1]);
            }
            (results[0], results[1])
        });

        // Remove the files from disk: subsequent public resolve_font calls must use the cache.
        std::fs::remove_dir_all(&temp_dir).expect("cleanup temp font dir");

        let cached_dm = source
            .resolve_font("DM Sans", 500, FontStyle::Normal, FontStretch::Normal)
            .expect("DM Sans stays resolvable after disk removal");
        let cached_mono = source
            .resolve_font(
                "JetBrains Mono",
                400,
                FontStyle::Normal,
                FontStretch::Normal,
            )
            .expect("JetBrains Mono stays resolvable after disk removal");
        assert_eq!(cached_dm.resolve_char_width(32, 'A'), Some(dm_width));
        assert!(cached_dm.resolve_char_width(32, 'é').is_some());
        assert_eq!(cached_mono.resolve_char_width(32, 'A'), Some(mono_width));
    }

    #[test]
    fn rescanned_folder_measures_the_replaced_font() {
        let temp_dir =
            std::env::temp_dir().join(format!("fframes-font-reload-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).expect("create temp font dir");
        let font_path = temp_dir.join("font.ttf");

        std::fs::copy(DM_SANS_PATH, &font_path).expect("copy DM Sans");
        let mut source = RendererFontSource::new();
        source.read_folder(&temp_dir);
        let first = source
            .resolve_font("DM Sans", 500, FontStyle::Normal, FontStretch::Normal)
            .expect("DM Sans resolves before reload");
        assert_eq!(first.is_monospaced(), Some(false));
        drop(first);

        // Replace the file at the same path and scan again. fontdb registers the new font
        // under a new id, so the face cached for the old id is not used for it.
        std::fs::copy(MONO_PATH, &font_path).expect("replace with JetBrains Mono");
        source.read_folder(&temp_dir);
        let reloaded = source
            .resolve_font(
                "JetBrains Mono",
                400,
                FontStyle::Normal,
                FontStretch::Normal,
            )
            .expect("JetBrains Mono resolves after reload");
        assert_eq!(reloaded.is_monospaced(), Some(true));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    use crate::text::{text_fit_impl, text_wrap_impl};
    use crate::{BreakLinesOpts, FontQuery, TextOverflow};

    const INTER: &[u8] = include_bytes!("../../../examples/arm/media/Inter_18pt-ExtraBold.ttf");
    const SOFIA: &[u8] = include_bytes!(
        "../../../examples/teej-podcast/dynamic_media/SofiaSansSemiCondensed-VariableFont_wght.ttf"
    );
    // Noto Sans Arabic (OFL) cut down to the glyphs of "سلام".
    const ARABIC: &[u8] =
        include_bytes!("../../../examples/text-width/media/NotoSansArabic-subset.ttf");

    fn fonts(files: &[&[u8]]) -> RendererFontSource {
        let mut source = RendererFontSource::new();
        for data in files {
            source.fontdb.load_font_data(data.to_vec());
        }
        source
    }

    impl RendererFontSource {
        fn measure_text(&self, font: &FontQuery, text: &str) -> Option<f32> {
            crate::text::shaped_text_width(&self.fontdb, font, text, None)
        }
    }

    fn font(family: &str, size: usize, weight: u16) -> FontQuery<'_> {
        FontQuery {
            family,
            size,
            weight,
            ..Default::default()
        }
    }

    fn assert_near(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.5,
            "measured {actual}, expected {expected}"
        );
    }

    #[test]
    fn text_fit_keeps_kerned_text_that_fits() {
        let fonts = fonts(&[INTER]);
        let text = "AVAVAVAV";
        assert_near(
            fonts
                .measure_text(&font("Inter 18pt", 100, 800), text)
                .unwrap(),
            546.0,
        );
        let fitted = text_fit_impl(
            font("Inter 18pt", 100, 800),
            text,
            550,
            TextOverflow::Ellipsis,
            &fonts,
            None,
        );
        assert_eq!(fitted.as_deref(), Some(text));
    }

    #[test]
    fn rendering_reuses_measured_shapes() {
        let fonts = fonts(&[INTER]);
        let text_cache = crate::TextCache::new(10).unwrap();
        let shapes = text_cache.shapes();
        let query = font("Inter 18pt", 100, 800);
        crate::text::shaped_text_width(&fonts.fontdb, &query, "AVAVAVAV", Some(&shapes)).unwrap();
        assert_eq!(shapes.len(), 1);

        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="200"><text y="100" font-family="Inter 18pt" font-size="100" font-weight="800">AVAVAVAV</text></svg>"#;
        let doc = usvgr::roxmltree::Document::parse(svg).unwrap();
        let mut converter_cache = crate::TextCache::converter_cache(Some(&text_cache), 10);
        usvgr::Tree::from_xmltree_with_cache(
            &doc,
            &usvgr::Options::default(),
            &mut converter_cache,
            &fonts.fontdb,
        )
        .unwrap();
        assert_eq!(shapes.len(), 1, "the renderer shaped measured text again");
    }

    #[test]
    fn tabs_and_line_breaks_measure_as_spaces() {
        let fonts = fonts(&[INTER]);
        let query = font("Inter 18pt", 46, 800);
        let spaced = fonts.measure_text(&query, "a b").unwrap();
        for text in ["a\tb", "a\nb", "a\r\nb"] {
            assert_eq!(
                fonts.measure_text(&query, text).unwrap(),
                spaced,
                "{text:?}"
            );
        }
    }

    #[test]
    fn text_fit_truncates_text_wider_than_its_box() {
        let fonts = fonts(&[INTER]);
        let query = font("Inter 18pt", 46, 800);
        let text = "The Byzantine Greeks call Eastern Rome";
        assert!(fonts.measure_text(&query, text).unwrap() > 885.0);
        let fitted = text_fit_impl(query, text, 885, TextOverflow::Ellipsis, &fonts, None).unwrap();
        assert!(fitted.ends_with('…'), "{fitted}");
        assert!(fonts.measure_text(&query, &fitted).unwrap() <= 885.0);
    }

    #[test]
    fn wrapped_lines_are_measured_joined() {
        let fonts = fonts(&[INTER]);
        let query = font("Inter 18pt", 16, 800);
        let wrapped = text_wrap_impl(
            0,
            "a a a a a a a a a a",
            &fonts,
            BreakLinesOpts::<usize, usize> {
                font: query,
                width: 117,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert!(wrapped.lines.len() > 1);
        for line in &wrapped.lines {
            let rendered = fonts.measure_text(&query, &line.words.join(" ")).unwrap();
            assert!(rendered <= 117.0, "{:?} renders {rendered} px", line.words);
            assert_eq!(line.width, rendered.round() as usize);
        }
    }

    #[test]
    fn wrapping_caches_only_the_finished_lines() {
        let fonts = fonts(&[INTER]);
        let text_cache = crate::TextCache::new(10).unwrap();
        let shapes = text_cache.shapes();
        let wrapped = text_wrap_impl(
            0,
            "one two three four five six seven eight nine ten",
            &fonts,
            BreakLinesOpts::<usize, usize> {
                font: font("Inter 18pt", 16, 800),
                width: 117,
                ..Default::default()
            },
            Some(&shapes),
        )
        .unwrap();
        assert!(wrapped.lines.len() > 1);
        assert_eq!(shapes.len(), wrapped.lines.len());
    }

    #[test]
    fn measuring_follows_the_weight_axis() {
        let fonts = fonts(&[SOFIA]);
        let family = "Sofia Sans Semi Condensed";
        assert_near(
            fonts
                .measure_text(&font(family, 40, 100), "Hamburgefonts")
                .unwrap(),
            247.9,
        );
        assert_near(
            fonts
                .measure_text(&font(family, 40, 900), "Hamburgefonts")
                .unwrap(),
            266.5,
        );
    }

    #[test]
    fn missing_glyphs_are_measured_in_the_fallback_font() {
        let fonts = fonts(&[INTER, ARABIC]);
        let fallback = fonts
            .measure_text(&font("Inter 18pt", 40, 800), "سلام")
            .unwrap();
        let direct = fonts
            .measure_text(&font("Noto Sans Arabic", 40, 400), "سلام")
            .unwrap();
        assert_near(fallback, direct);
    }

    #[test]
    fn marks_do_not_widen_text() {
        let fonts = fonts(&[ARABIC]);
        let arabic = font("Noto Sans Arabic", 40, 400);
        assert_near(
            fonts.measure_text(&arabic, "اَ").unwrap(),
            fonts.measure_text(&arabic, "ا").unwrap(),
        );
    }

    #[test]
    fn mixed_direction_text_is_measured_per_run() {
        let fonts = fonts(&[INTER, ARABIC]);
        let query = font("Inter 18pt", 40, 800);
        let latin = fonts.measure_text(&query, "AV ").unwrap();
        let arabic = fonts.measure_text(&query, "سلام").unwrap();
        assert_near(
            fonts.measure_text(&query, "AV سلام").unwrap(),
            latin + arabic,
        );
    }
}
