use std::fmt::Write as _;

use proc_macro2::TokenStream;
use quote::{quote, ToTokens};
use syn::{Expr, ExprLit, Lit};

use crate::node::{Node, NodeType};

pub(crate) fn prepare_svg_nodes_for_format_statement(
    nodes: Vec<Node>,
    fframes_crate_ident: &syn::Ident,
) -> (String, Vec<TokenStream>) {
    let mut out = String::new();
    let mut values = Vec::new();
    append(nodes, fframes_crate_ident, &mut out, &mut values);
    (out, values)
}

// Emit one format string and one argument list for the entire SVG. In
// particular, a large drawing doesn't need an argument per literal path.
fn append(
    nodes: Vec<Node>,
    fframes_crate_ident: &syn::Ident,
    out: &mut String,
    values: &mut Vec<TokenStream>,
) {
    for node in nodes {
        match node.node_type {
            NodeType::Element => {
                let name = node.name_as_string().unwrap();
                let _ = write!(out, "<{name}");
                append(node.attributes, fframes_crate_ident, out, values);
                out.push('>');
                append(node.children, fframes_crate_ident, out, values);
                let _ = write!(out, "</{name}>");
            }
            NodeType::Attribute => {
                let _ = write!(out, " {}", node.name_as_string().unwrap());
                if let Some(node_value) = node.value {
                    out.push_str("=\"");
                    append_value(node_value, out, values);
                    out.push('"');
                }
            }
            NodeType::Text => {
                append_value(node.value.unwrap(), out, values);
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

fn append_value(value: Expr, out: &mut String, values: &mut Vec<TokenStream>) {
    match value {
        Expr::Lit(ExprLit {
            lit: Lit::Str(s),
            attrs,
            ..
        }) if attrs.is_empty() && s.suffix().is_empty() => {
            // Keep braces in text and CSS literal to format! (including
            // apparent named placeholders such as {color}).
            let text = s.value();
            let mut start = 0;
            for (i, brace) in text.match_indices(['{', '}']) {
                let end = i + brace.len();
                out.push_str(&text[start..end]);
                out.push_str(brace);
                start = end;
            }
            out.push_str(&text[start..]);
        }
        value => {
            out.push_str("{}");
            values.push(value.into_token_stream());
        }
    }
}
