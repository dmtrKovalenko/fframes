use crate::error::{FFramesError, Result};
use std::{fmt, iter::FromIterator};

#[derive(Default, Clone, Debug)]
pub struct Svgr<'a> {
    #[cfg(any(not(feature = "compile-time-svgtree"), target_arch = "wasm32"))]
    pub value: String,
    #[cfg(any(not(feature = "compile-time-svgtree"), target_arch = "wasm32"))]
    pub marker: std::marker::PhantomData<&'a str>,
    #[cfg(all(feature = "compile-time-svgtree", not(target_arch = "wasm32")))]
    pub svg_tree: usvgr::svgtree::NestedSvgDocument<'a, usvgr::svgtree::NestedNodeData<'a>>,
}

impl<'a> Svgr<'a> {
    /// Insert literal SVG text, including `<` and `&`, like a string in `svgr!` braces.
    /// Use this inside a `<text>` or `<tspan>` element.
    pub fn text(value: impl Into<std::borrow::Cow<'a, str>>) -> Self {
        match value.into() {
            std::borrow::Cow::Borrowed(s) => s.into(),
            std::borrow::Cow::Owned(s) => s.into(),
        }
    }

    #[cfg(all(feature = "compile-time-svgtree", not(target_arch = "wasm32")))]
    pub fn into_svg_tree(
        self,
        opt: &usvgr::Options,
        cache: &mut usvgr::Cache,
        fontdb: &usvgr::fontdb::Database,
    ) -> Result<usvgr::Tree> {
        usvgr::Tree::from_nested_svgtree_with_cache(&self.svg_tree, opt, cache, fontdb)
            .map_err(FFramesError::ParserError)
    }

    #[cfg(any(not(feature = "compile-time-svgtree"), target_arch = "wasm32"))]
    pub fn into_svg_tree(
        self,
        opt: &usvgr::Options,
        _cache: &mut usvgr::Cache,
        fontdb: &usvgr::fontdb::Database,
    ) -> Result<usvgr::Tree> {
        usvgr::Tree::from_str(&self.value, opt, fontdb).map_err(FFramesError::ParserError)
    }

    #[cfg(all(feature = "compile-time-svgtree", not(target_arch = "wasm32")))]
    pub fn as_subtree(self) -> Vec<Option<usvgr::svgtree::NestedNodeData<'a>>> {
        self.svg_tree.nodes
    }

    #[cfg(any(not(feature = "compile-time-svgtree"), target_arch = "wasm32"))]
    pub fn as_subtree(self) -> Vec<Option<usvgr::svgtree::NestedNodeData<'a>>> {
        unimplemented!(
            "Subtrees are not available when using runtime svg tree, if you see this message it means that feature flags are set incorrectly."
        )
    }

    /// Used by `svgr!` for the `{children}` of an element that a runtime value places, for
    /// example `<g transform={slide}>{card}</g>`.
    ///
    /// A static hash says that a node is drawn the same way in every frame. The macro that
    /// built `card` could not see the transform it ends up under, so its hashes are removed
    /// here, like the macro leaves them out for children written inline.
    #[doc(hidden)]
    #[cfg(all(feature = "compile-time-svgtree", not(target_arch = "wasm32")))]
    pub fn moving_subtree(
        mut nodes: Vec<Option<usvgr::svgtree::NestedNodeData<'a>>>,
    ) -> Vec<Option<usvgr::svgtree::NestedNodeData<'a>>> {
        fn remove_static_hashes(nodes: &mut [Option<usvgr::svgtree::NestedNodeData<'_>>]) {
            for node in nodes.iter_mut().flatten() {
                node.static_hash = None;
                remove_static_hashes(&mut node.children);
            }
        }

        remove_static_hashes(&mut nodes);
        nodes
    }

    #[doc(hidden)]
    #[cfg(any(not(feature = "compile-time-svgtree"), target_arch = "wasm32"))]
    pub fn moving_subtree(
        nodes: Vec<Option<usvgr::svgtree::NestedNodeData<'a>>>,
    ) -> Vec<Option<usvgr::svgtree::NestedNodeData<'a>>> {
        nodes
    }

    pub fn empty() -> Self {
        Self::default()
    }
}

/// Writes a value of `svgr!` as XML text or as a double quoted attribute. The compile-time
/// tree stores the same values without a round trip through markup.
#[doc(hidden)]
pub struct Escaped<T>(pub T);

impl<T: fmt::Display> fmt::Display for Escaped<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        struct Writer<'a, 'b>(&'a mut fmt::Formatter<'b>);

        impl fmt::Write for Writer<'_, '_> {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                for part in text.split_inclusive(['&', '<', '>', '"']) {
                    let (plain, escape) = match part.as_bytes().last() {
                        Some(b'&') => (&part[..part.len() - 1], "&amp;"),
                        Some(b'<') => (&part[..part.len() - 1], "&lt;"),
                        Some(b'>') => (&part[..part.len() - 1], "&gt;"),
                        Some(b'"') => (&part[..part.len() - 1], "&quot;"),
                        _ => (part, ""),
                    };
                    self.0.write_str(plain)?;
                    self.0.write_str(escape)?;
                }
                Ok(())
            }
        }

        fmt::Write::write_fmt(&mut Writer(f), format_args!("{}", self.0))
    }
}

/// `None` is nothing, so `{clip.image(&frame, ctx).map(|image| svgr!(...))}` draws the
/// element only while there is an image.
impl<'a> From<Option<Svgr<'a>>> for Svgr<'a> {
    fn from(value: Option<Svgr<'a>>) -> Self {
        value.unwrap_or_default()
    }
}

#[cfg(any(not(feature = "compile-time-svgtree"), target_arch = "wasm32"))]
impl From<String> for Svgr<'_> {
    fn from(value: String) -> Self {
        Svgr {
            value: Escaped(value).to_string(),
            marker: std::marker::PhantomData,
        }
    }
}

#[cfg(all(feature = "compile-time-svgtree", not(target_arch = "wasm32")))]
impl From<String> for Svgr<'_> {
    fn from(val: String) -> Self {
        use usvgr::svgtree::{NestedNodeData, NestedSvgDocument};

        Svgr {
            svg_tree: NestedSvgDocument::from_nodes(vec![
                Some(NestedNodeData {
                    kind: usvgr::svgtree::NestedNodeKind::Text(
                        usvgr::svgtree::roxmltree::StringStorage::new_owned(val)
                    ),
                    attrs: Box::new([]),
                    children: vec![],
                    static_hash: None,
                });
                1
            ]),
        }
    }
}

#[cfg(any(not(feature = "compile-time-svgtree"), target_arch = "wasm32"))]
impl<'a> FromIterator<Svgr<'a>> for Svgr<'a> {
    fn from_iter<T: IntoIterator<Item = Svgr<'a>>>(iter: T) -> Self {
        Svgr {
            marker: std::marker::PhantomData,
            value: iter
                .into_iter()
                .fold(String::new(), |acc, s| acc + &s.value),
        }
    }
}

#[cfg(all(feature = "compile-time-svgtree", not(target_arch = "wasm32")))]
impl<'a> FromIterator<Svgr<'a>> for Svgr<'a> {
    fn from_iter<T: IntoIterator<Item = Svgr<'a>>>(iter: T) -> Self {
        let mut child_nodes = usvgr::svgtree::NestedSvgDocument::from_nodes(vec![]);

        for sub_tree in iter {
            let mut nested_tree = sub_tree.svg_tree;

            child_nodes.nodes.append(&mut nested_tree.nodes);
        }

        Svgr {
            svg_tree: child_nodes,
        }
    }
}

#[cfg(any(not(feature = "compile-time-svgtree"), target_arch = "wasm32"))]
impl<'a> From<&'a str> for Svgr<'a> {
    fn from(val: &'a str) -> Self {
        Svgr {
            value: Escaped(val).to_string(),
            marker: std::marker::PhantomData,
        }
    }
}

#[cfg(all(feature = "compile-time-svgtree", not(target_arch = "wasm32")))]
impl<'a> From<&'a str> for Svgr<'a> {
    fn from(val: &'a str) -> Self {
        use usvgr::svgtree::{NestedNodeData, NestedSvgDocument};

        Svgr {
            svg_tree: NestedSvgDocument::from_nodes(vec![
                Some(NestedNodeData {
                    kind: usvgr::svgtree::NestedNodeKind::Text(
                        usvgr::svgtree::roxmltree::StringStorage::Borrowed(val)
                    ),
                    attrs: Box::new([]),
                    children: vec![],
                    static_hash: None,
                });
                1
            ]),
        }
    }
}

impl<'a> From<Vec<Svgr<'a>>> for Svgr<'a> {
    fn from(val: Vec<Svgr<'a>>) -> Svgr<'a> {
        FromIterator::from_iter(val)
    }
}

#[cfg(all(feature = "compile-time-svgtree", not(target_arch = "wasm32")))]
impl fmt::Display for Svgr<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.svg_tree)
    }
}

#[cfg(any(not(feature = "compile-time-svgtree"), target_arch = "wasm32"))]
impl fmt::Display for Svgr<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::Escaped;

    #[test]
    fn escapes_markup_in_values() {
        assert_eq!(
            Escaped(r#"/a.png?x=1&y="2"<ß>"#).to_string(),
            "/a.png?x=1&amp;y=&quot;2&quot;&lt;ß&gt;"
        );
        assert_eq!(Escaped(1.5_f32).to_string(), "1.5");
    }
}
