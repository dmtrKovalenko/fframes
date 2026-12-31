//! In a string SVG, an image's Display implementation writes only its original ID.
//! Keep the actual images alive until usvgr has resolved the hrefs of this frame.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::with_scope;
use usvgr::{Options, PreloadedImageData, Tree, fontdb, roxmltree};

pub(super) type Images = RefCell<HashMap<String, Arc<PreloadedImageData>>>;
static NEXT: AtomicU64 = AtomicU64::new(0);

/// Used by `svgr!` for a dynamic image href. The inherent method handles image
/// handles, while the trait keeps the original formatting for any other Display.
#[doc(hidden)]
pub struct ImageHref<'a, T: ?Sized>(pub &'a T);

#[doc(hidden)]
pub trait StringHref {
    type Value: std::fmt::Display;
    fn resolve(self) -> Self::Value;
}

impl<'a, T: std::fmt::Display + ?Sized> StringHref for ImageHref<'a, T> {
    type Value = &'a T;
    fn resolve(self) -> Self::Value {
        self.0
    }
}

impl<'a, T: std::borrow::Borrow<Arc<PreloadedImageData>>> ImageHref<'a, T> {
    pub fn resolve(self) -> Cow<'a, str> {
        let image = self.0.borrow();
        with_scope(|scope| {
            let hrefs = scope.hrefs.as_ref()?;
            if scope
                .options
                .image_data
                .and_then(|map| map.get(&image.id))
                .is_some_and(|known| Arc::ptr_eq(known, image))
            {
                return None;
            }
            // Distinct sizes and sources can share an ID. The CPU picture cache
            // compares whole SVG strings across frames, so never recycle an alias.
            let alias = loop {
                let key = format!("fframes:frame-{}", NEXT.fetch_add(1, Ordering::Relaxed));
                if !scope
                    .options
                    .image_data
                    .is_some_and(|m| m.contains_key(&key))
                    && !scope
                        .options
                        .sub_svg_data
                        .is_some_and(|m| m.contains_key(&key))
                {
                    break key;
                }
            };
            hrefs.borrow_mut().insert(alias.clone(), Arc::clone(image));
            Some(Cow::Owned(alias))
        })
        .unwrap_or(Cow::Borrowed(&image.id))
    }
}

pub(crate) fn parse(
    svg: &str,
    opt: &Options,
    fonts: &fontdb::Database,
) -> Option<Result<Tree, usvgr::Error>> {
    with_scope(|scope| {
        let hrefs = scope.hrefs.as_ref()?;
        if !std::ptr::eq(scope.options, opt) || hrefs.borrow().is_empty() {
            return None;
        }
        Some(parse_images(svg, opt, fonts, hrefs))
    })
}

fn parse_images(
    svg: &str,
    opt: &Options,
    fonts: &fontdb::Database,
    hrefs: &Images,
) -> Result<Tree, usvgr::Error> {
    // Parse once, as Tree::from_str does. Copy only the referenced entries,
    // even when the media directory holds thousands of images.
    let xml = roxmltree::Document::parse_with_options(
        svg,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(usvgr::Error::ParsingFailed)?;
    let mut images = HashMap::new();
    for attr in xml
        .descendants()
        .flat_map(|node| node.attributes())
        .filter(|a| a.name() == "href")
    {
        let key = attr.value();
        if let Some(image) = hrefs.borrow().get(key).or_else(|| opt.image_data?.get(key)) {
            images.insert(key.to_owned(), Arc::clone(image));
        }
    }
    // Options owns its font callbacks. Forward them to the originals on this
    // thread for the duration of usvgr's synchronous conversion.
    let options = Options {
        image_data: Some(&images),
        sub_svg_data: opt.sub_svg_data,
        resources_dir: opt.resources_dir.clone(),
        dpi: opt.dpi,
        font_family: opt.font_family.clone(),
        font_size: opt.font_size,
        languages: opt.languages.clone(),
        shape_rendering: opt.shape_rendering,
        fast_shapes: opt.fast_shapes,
        text_rendering: opt.text_rendering,
        image_rendering: opt.image_rendering,
        default_size: opt.default_size,
        style_sheet: opt.style_sheet.clone(),
        font_resolver: usvgr::FontResolver {
            select_font: Box::new(|font, db| {
                with_scope(|s| (s.options.font_resolver.select_font)(font, db))
            }),
            select_fallback: Box::new(|ch, used, db| {
                with_scope(|s| (s.options.font_resolver.select_fallback)(ch, used, db))
            }),
        },
    };
    Tree::from_xmltree(&xml, &options, fonts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SvgrImages;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::AtomicBool;

    #[test]
    fn nested_frame_scopes_release_images_and_preserve_font_resolution() {
        let called = Arc::new(AtomicBool::new(false));
        let selected = called.clone();
        let options = Options {
            font_resolver: usvgr::FontResolver {
                select_font: Box::new(move |_, _| {
                    selected.store(true, Ordering::Relaxed);
                    None
                }),
                ..Default::default()
            },
            ..Default::default()
        };
        let fonts = fontdb::Database::new();
        let renderer = SvgrImages::new(None);
        let image = Arc::new(PreloadedImageData::new(
            "red".into(),
            1,
            1,
            &[255, 0, 0, 255],
        ));
        let tree = renderer.enter_frame(&options, &fonts, || {
            let svg = crate::svgr!(
                <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="4" height="4">
                    <image xlink:href={&image} />
                    <text>{"abc"}</text>
                </svg>
            );
            assert_eq!(Arc::strong_count(&image), 2);
            let panic = catch_unwind(AssertUnwindSafe(|| {
                renderer.enter_frame(&options, &fonts, || {
                    let _ = crate::svgr!(<image href={image.clone()} />);
                    assert_eq!(Arc::strong_count(&image), 3);
                    panic!("inner frame");
                });
            }));
            assert_eq!(panic.unwrap_err().downcast_ref::<&str>(), Some(&"inner frame"));
            assert_eq!(Arc::strong_count(&image), 2);
            svg.into_svg_tree(&options, &mut usvgr::Cache::default(), &fonts)
                .unwrap()
        });
        assert!(called.load(Ordering::Relaxed));
        assert_eq!(Arc::strong_count(&image), 2); // the caller and the converted tree
        drop(tree);
        assert_eq!(Arc::strong_count(&image), 1);
    }

    #[test]
    fn preloaded_images_and_strings_keep_their_escaped_names() {
        let image = Arc::new(PreloadedImageData::new("a<&".into(), 1, 1, &[0; 4]));
        let provider = HashMap::from([(image.id.clone(), image.clone())]);
        let options = Options {
            image_data: Some(&provider),
            ..Default::default()
        };
        let fonts = fontdb::Database::new();
        SvgrImages::new(None).enter_frame(&options, &fonts, || {
            let other = crate::rendered_image(1, 1, vec![0; 4]);
            let svg = crate::svgr!(
                <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="4" height="4">
                    <image href={image.clone()} />
                    <image xlink:href={format!("{}<&", "a")} />
                    <image href={other.href()} />
                </svg>
            );
            assert_eq!(svg.value.matches("href=\"a&lt;&amp;\"").count(), 2);
            assert_eq!(Arc::strong_count(&image), 2);
            let tree = svg.into_svg_tree(&options, &mut usvgr::Cache::default(), &fonts).unwrap();
            assert_eq!(tree.root().children().len(), 3);
            assert_eq!(Arc::strong_count(&image), 4);
        });
    }
}
