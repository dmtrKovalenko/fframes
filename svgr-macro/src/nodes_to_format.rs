use std::fmt::Write as _;

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Expr, ExprLit, Lit};

use crate::node::{Node, NodeType};

pub(crate) fn prepare_svg_nodes_for_format_statement(
    nodes: Vec<Node>,
    fframes_crate_ident: &syn::Ident,
) -> (String, Vec<TokenStream>) {
    let mut out = String::new();
    let mut values = Vec::new();
    append(nodes, fframes_crate_ident, &mut out, &mut values, false);
    (out, values)
}

// Emit one format string and one argument list for the entire SVG. In
// particular, a large drawing doesn't need an argument per literal path.
fn append(
    nodes: Vec<Node>,
    fframes_crate_ident: &syn::Ident,
    out: &mut String,
    values: &mut Vec<TokenStream>,
    image: bool,
) {
    for node in nodes {
        match node.node_type {
            NodeType::Element => {
                let name = node.name_as_string().unwrap();
                let _ = write!(out, "<{name}");
                append(
                    node.attributes,
                    fframes_crate_ident,
                    out,
                    values,
                    name == "image",
                );
                if name == "text" {
                    // The compile-time tree draws the exact string. Browsers collapse
                    // repeated and trailing spaces without this attribute.
                    out.push_str(r#" xml:space="preserve""#);
                }
                out.push('>');
                append(node.children, fframes_crate_ident, out, values, false);
                let _ = write!(out, "</{name}>");
            }
            NodeType::Attribute => {
                let name = node.name_as_string().unwrap();
                let _ = write!(out, " {name}");
                if let Some(node_value) = node.value {
                    out.push_str("=\"");
                    if image
                        && matches!(name.as_str(), "href" | "xlink:href")
                        && !matches!(node_value, Expr::Lit(_))
                    {
                        out.push_str("{}");
                        values.push(quote! {{
                            #[cfg(not(target_arch = "wasm32"))]
                            {
                                #[allow(unused_imports)]
                                use #fframes_crate_ident::StringHref as _;
                                #fframes_crate_ident::Escaped(
                                    #fframes_crate_ident::ImageHref(&(#node_value)).resolve()
                                )
                            }
                            #[cfg(target_arch = "wasm32")]
                            {
                                #fframes_crate_ident::Escaped(&(#node_value))
                            }
                        }});
                    } else {
                        append_value(node_value, fframes_crate_ident, out, values);
                    }
                    out.push('"');
                }
            }
            NodeType::Text => {
                append_value(node.value.unwrap(), fframes_crate_ident, out, values);
            }
            NodeType::Block => {
                out.push_str("{}");
                let value = node.value.unwrap();
                values.push(quote! {
                    #fframes_crate_ident::Svgr::from(#value)
                });
            }
        }
    }
}

fn append_value(
    value: Expr,
    fframes_crate_ident: &syn::Ident,
    out: &mut String,
    values: &mut Vec<TokenStream>,
) {
    match value {
        Expr::Lit(ExprLit {
            lit: Lit::Str(s),
            attrs,
            ..
        }) if attrs.is_empty() && s.suffix().is_empty() => {
            for c in s.value().chars() {
                match c {
                    // Keep braces in text and CSS literal to format! (including
                    // apparent named placeholders such as {color}).
                    '{' => out.push_str("{{"),
                    '}' => out.push_str("}}"),
                    // The same escapes as `fframes::Escaped` writes for other values.
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '"' => out.push_str("&quot;"),
                    c => out.push(c),
                }
            }
        }
        value => {
            out.push_str("{}");
            values.push(quote! { #fframes_crate_ident::Escaped(&(#value)) });
        }
    }
}
