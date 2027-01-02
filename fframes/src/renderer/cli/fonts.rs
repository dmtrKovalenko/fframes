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

impl Inventory {
    fn load(options: &RenderOptions<'_, '_>, verbose: bool) -> Self {
        let mut source = RendererFontSource::from_media(options.media);
        if options.load_system_fonts {
            // fontdb warnings can contain local paths. Show them only on request.
            if verbose {
                source.load_system_fonts();
            } else {
                let ((), warnings) = crate::diagnostics::collect(|| source.load_system_fonts());
                if !warnings.is_empty() {
                    crate::log::warn!(
                        target: "fontdb",
                        "System font scan reported warnings. Use -v for details, including local paths."
                    );
                }
            }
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
