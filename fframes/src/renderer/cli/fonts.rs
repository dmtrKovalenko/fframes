use std::fmt::Write as _;

use serde::Serialize;
use usvgr::fontdb;

use crate::renderer::renderer_font_source::RendererFontSource;
use crate::{FontStretch, RenderOptions};

#[derive(Serialize)]
struct Inventory {
    load_system_fonts: bool,
    fonts: Vec<Font>,
}

// Sort by every field so that discovery order never affects the output. Keep duplicate
// registrations, including faces available from both the project and the system.
#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord)]
struct Font {
    family: String,
    weight: u16,
    style: &'static str,
    stretch: String,
    source: &'static str,
    post_script_name: String,
    aliases: Vec<String>,
}

impl Font {
    fn from_face(face: &fontdb::FaceInfo) -> Option<Self> {
        // fontdb accepts every localized name in a family query.
        let ((family, _), others) = face.families.split_first()?;
        let mut aliases: Vec<_> = others
            .iter()
            .filter(|(name, _)| name != family)
            .map(|(name, _)| name.clone())
            .collect();
        aliases.sort_unstable();
        aliases.dedup();

        Some(Self {
            family: family.clone(),
            weight: face.weight.0,
            style: match face.style {
                fontdb::Style::Normal => "normal",
                fontdb::Style::Italic => "italic",
                fontdb::Style::Oblique => "oblique",
            },
            stretch: FontStretch::from(face.stretch).to_string(),
            // Both embedded and runtime media register bytes via FontSource::add_font.
            // Only the optional system scan loads files directly into this database.
            source: match face.source {
                fontdb::Source::Binary(_) => "media",
                fontdb::Source::File(_) | fontdb::Source::SharedFile(..) => "system",
            },
            post_script_name: face.post_script_name.clone(),
            aliases,
        })
    }
}

// fontdb includes local file paths in warnings about unreadable system fonts.
// Leave the original warnings and log filters intact when the user asks for details.
fn scan_system_fonts(verbose: bool, scan: impl FnOnce()) {
    if verbose {
        return scan();
    }
    let ((), warnings) = crate::diagnostics::collect(scan);
    if !warnings.is_empty() {
        crate::log::warn!(
            target: "fontdb",
            "System font scan reported warnings. Use -v for details, including local paths."
        );
    }
}

impl Inventory {
    fn load(options: &RenderOptions<'_, '_>, verbose: bool) -> Self {
        let mut source = RendererFontSource::from_media(options.media);
        if options.load_system_fonts {
            scan_system_fonts(verbose, || source.load_system_fonts());
        }
        let mut fonts: Vec<_> = source
            .as_db_ref()
            .faces()
            .filter_map(Font::from_face)
            .collect();
        fonts.sort_unstable();
        Self {
            load_system_fonts: options.load_system_fonts,
            fonts,
        }
    }

    fn text(&self) -> String {
        let title = if self.fonts.is_empty() {
            "No fonts loaded"
        } else {
            "Font faces"
        };
        let system = if self.load_system_fonts {
            "enabled"
        } else {
            "disabled"
        };
        let mut text = format!("{title} (system fonts {system})");
        for font in &self.fonts {
            let _ = write!(
                text,
                "\n{:<6}  {:?}  {} {}",
                font.source, font.family, font.weight, font.style
            );
            if font.stretch != "normal" {
                let _ = write!(text, " {}", font.stretch);
            }
            let _ = write!(text, "  ({})", font.post_script_name.escape_debug());
            if !font.aliases.is_empty() {
                let _ = write!(text, "  aliases {:?}", font.aliases);
            }
        }
        text
    }
}

pub(super) fn print(json: bool, verbose: bool, options: &RenderOptions<'_, '_>) {
    let inventory = Inventory::load(options, verbose);
    super::print(json, &inventory, || inventory.text());
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::Arc};

    use serde_json::json;

    use super::*;
    use crate::{DynamicMediaProvider, RawFontData};

    const DM_SANS: &str = "hello-world/media/DMSans-Medium.ttf";

    fn fixture(path: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../examples")
            .join(path)
    }

    #[test]
    fn media_faces_use_registered_names_and_sort_by_family_and_weight() {
        let font = |path: &str| RawFontData {
            file_name: "/private/project/renamed.ttf".into(),
            data: Arc::new(std::fs::read(fixture(path)).unwrap()),
        };
        let medium = font(DM_SANS);
        let media = DynamicMediaProvider::default()
            .with_font(font("fframes-intro/media/InstrumentSerif-Italic.ttf"))
            .with_font(medium.clone())
            .with_font(RawFontData {
                file_name: "unregistered.ttf".into(),
                data: Arc::new(Vec::<u8>::new()),
            })
            .with_font(medium)
            .with_font(font("beta/media/DMSans-Regular.ttf"));
        let inventory = Inventory::load(
            &RenderOptions {
                media: Some(&media),
                load_system_fonts: false,
                ..Default::default()
            },
            false,
        );
        let face = |family: &str, weight: u16, style: &str, name: &str| {
            json!({
                "family": family, "weight": weight, "style": style, "stretch": "normal",
                "source": "media", "post_script_name": name, "aliases": []
            })
        };
        assert_eq!(
            serde_json::to_value(&inventory).unwrap(),
            json!({
                "load_system_fonts": false,
                "fonts": [
                    face("DM Sans", 400, "normal", "DMSans-Regular"),
                    face("DM Sans", 500, "normal", "DMSans-Medium"),
                    face("DM Sans", 500, "normal", "DMSans-Medium"),
                    face("Instrument Serif", 400, "italic", "InstrumentSerif-Italic")
                ]
            })
        );
        let text = inventory.text();
        assert!(text.contains("\"DM Sans\"  500 normal"));
        assert!(!text.contains("/private"));
    }

    #[test]
    fn system_face_lists_distinct_localized_names_without_the_path() {
        let mut db = fontdb::Database::new();
        db.load_font_file(fixture(DM_SANS)).unwrap();
        let mut face = db.faces().next().unwrap().clone();
        let language = face.families[0].1;
        face.families[0].0 = "明朝".into();
        // fontdb matches exact spellings, including both Unicode forms of É.
        for name in ["Zulu", "École", "Alpha", "E\u{301}cole", "Alpha", "明朝"] {
            face.families.push((name.into(), language));
        }
        let font = Font::from_face(&face).unwrap();
        assert_eq!(font.source, "system");
        let inventory = Inventory {
            load_system_fonts: true,
            fonts: vec![font],
        };
        let report = serde_json::to_value(&inventory).unwrap();
        assert_eq!(report["fonts"][0]["family"], "明朝");
        assert_eq!(
            report["fonts"][0]["aliases"],
            json!(["Alpha", "E\u{301}cole", "Zulu", "École"])
        );
        assert!(!report.to_string().contains(".ttf"));
        let text = inventory.text();
        assert!(text.contains("明朝") && text.contains("École"));
    }

    #[cfg(not(feature = "tracing"))]
    #[test]
    fn system_scan_keeps_file_paths_out_of_default_warnings() {
        crate::log::init(crate::log::Options::default());
        let warning = |verbose| {
            let ((), warnings) = crate::diagnostics::collect(|| {
                scan_system_fonts(verbose, || {
                    // Trigger a fontdb warning without changing the host font configuration.
                    fontdb::Database::new()
                        .load_font_file(fixture("hello-world/media/subtitles.vtt"))
                        .unwrap();
                });
            });
            assert_eq!(warnings.len(), 1);
            warnings[0].to_string()
        };
        let message = warning(false);
        assert!(message.contains("-v"));
        assert!(!message.contains("subtitles.vtt"));
        assert!(warning(true).contains("subtitles.vtt"));
    }

    #[test]
    fn empty_database_is_an_empty_inventory() {
        let inventory = Inventory::load(&RenderOptions::default(), false);
        assert_eq!(
            serde_json::to_value(&inventory).unwrap(),
            json!({"load_system_fonts": false, "fonts": []})
        );
        assert_eq!(inventory.text(), "No fonts loaded (system fonts disabled)");
    }
}
