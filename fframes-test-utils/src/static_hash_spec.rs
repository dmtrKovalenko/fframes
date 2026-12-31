//! The `svgr!` macro assigns a `static_hash` to nodes whose rendering is fully
//! known at compile time.  Renderers cache by that hash, so a node must only
//! get one when nothing that influences its output can change between frames.

use fframes::{Svgr, usvgr};
use std::collections::HashMap;

fn hashes_by_id(svgr: Svgr) -> HashMap<String, Option<u64>> {
    let tree = svgr
        .into_svg_tree(
            &usvgr::Options::default(),
            &mut usvgr::Cache::default(),
            &usvgr::fontdb::Database::default(),
        )
        .unwrap();

    let mut out = HashMap::new();
    collect(tree.root(), &mut out);
    out
}

#[test]
fn static_nodes_get_a_hash_and_dynamic_nodes_do_not() {
    let width = 120;
    let hashes = hashes_by_id(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width="200" height="200">
            <rect id="static" x="10" y="10" width="50" height="50" fill="red" />
            <rect id="dynamic" x="10" y="10" width={width} height="50" fill="red" />
            <g id="static_group">
                <rect x="10" y="10" width="50" height="50" fill="red" />
                <circle cx="20" cy="20" r="5" fill="blue" />
            </g>
            <g id="group_with_dynamic_child">
                <rect x="10" y="10" width={width} height="50" fill="red" />
            </g>
        </svg>
    ));

    assert!(hashes["static"].is_some());
    assert!(hashes["dynamic"].is_none());
    assert!(hashes["static_group"].is_some());
    assert!(hashes["group_with_dynamic_child"].is_none());
}

#[test]
fn a_run_of_literal_leaves_between_expressions_keeps_order_and_placement() {
    let __fframes_nodes = "last";
    let first = fframes::svgr!(<circle id="first" r="1" />);
    let art = fframes::svgr!(
        <g id="art">
            {first}
            <path id="a" d="M0 0H5V5Z" />
            <circle id="b" r="2px" fill="#345678" transform="translate(0 0)" />
            <circle id="c" r="3" />
            <circle id="d" r="4" />
            <circle id="e" r="5" />
            <circle id="f" r="6" />
            <circle id="g" r="7" />
            <circle id="h" r="8" />
            <circle id="i" r="9" />
            <circle id="j" r="10" />
            <circle id="k" r="11" />
            <circle id="l" r="12" />
            <circle id="m" r="13" />
            <circle id="n" r="14" />
            <circle id="o" r="15" />
            <polygon id="p" points="1,1 3,2 2,4" style="fill:red" />
            <circle id={__fframes_nodes} r="17" />
        </g>
    );
    let svg = fframes::svgr!(<svg width="200" height="200">{art.clone()}</svg>);
    let tree = svg
        .into_svg_tree(
            &usvgr::Options::default(),
            &mut usvgr::Cache::default(),
            &usvgr::fontdb::Database::default(),
        )
        .unwrap();
    let usvgr::Node::Group(group) = tree.node_by_id("art").unwrap() else {
        panic!()
    };
    let ids: Vec<_> = group.children().iter().map(usvgr::Node::id).collect();
    assert_eq!(
        ids,
        [
            "first", "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o",
            "p", "last"
        ]
    );
    let mut hashes = HashMap::new();
    collect(group, &mut hashes);
    assert!(hashes["a"].is_some() && hashes["p"].is_some());
    let moved = hashes_by_id(fframes::svgr!(
        <svg width="200" height="200">
            <g transform={fframes::Transform::translate(10, 20)}>{art}</g>
        </svg>
    ));
    assert!(moved["a"].is_none() && moved["p"].is_none());
}

#[test]
fn dynamic_inherited_attributes_poison_descendants() {
    let color = "#ff0000";
    let transform = fframes::Transform::translate(10, 10);
    let hashes = hashes_by_id(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width="200" height="200">
            <g fill={color}>
                <rect id="inherits_fill" x="10" y="10" width="50" height="50" />
                <g id="nested">
                    <rect x="10" y="10" width="50" height="50" />
                </g>
            </g>
            // a runtime transform moves the children: they are not static, see
            // `content_placed_by_a_runtime_value_is_not_static`
            <g transform={transform}>
                <rect id="under_transform" x="10" y="10" width="50" height="50" fill="red" />
            </g>
            // opacity is not inherited, the group applies it to what its children drew
            <g transform="translate(10, 10)">
                <rect id="under_static_transform" x="10" y="10" width="50" height="50" fill="red" />
            </g>
            <g opacity={0.5}>
                <rect id="under_opacity" x="10" y="10" width="50" height="50" fill="red" />
            </g>
        </svg>
    ));

    assert!(hashes["inherits_fill"].is_none());
    assert!(hashes["nested"].is_none());
    assert!(hashes["under_transform"].is_none());
    assert!(hashes["under_static_transform"].is_some());
    assert!(hashes["under_opacity"].is_some());
}

fn static_card<'a>() -> Svgr<'a> {
    fframes::svgr!(
        <g id="card">
            <rect id="card_rect" x="0" y="0" width="50" height="50" fill="red" />
        </g>
    )
}

#[test]
fn content_placed_by_a_runtime_value_is_not_static() {
    let slide = fframes::Transform::translate(10, 10);
    let x = 12;
    let view_box = "0 0 100 100";
    let hashes = hashes_by_id(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width="200" height="200">
            <g transform={slide}>
                <g id="inline_group">
                    <rect id="inline_rect" x="10" y="10" width="50" height="50" fill="red" />
                </g>
                // built by another invocation, which could not see the transform
                {static_card()}
            </g>
            <svg x={x} y="0" width="100" height="100">
                <g id="in_moving_viewport"><rect x="0" y="0" width="5" height="5" /></g>
            </svg>
            <svg x="0" y="0" width="100" height="100" viewBox={view_box}>
                <g id="in_dynamic_view_box"><rect x="0" y="0" width="5" height="5" /></g>
            </svg>
            <svg x="0" y="0" width="100" height="100" viewBox="0 0 50 50">
                <g id="in_static_viewport"><rect x="0" y="0" width="5" height="5" /></g>
            </svg>
        </svg>
    ));

    assert!(hashes["inline_group"].is_none());
    assert!(hashes["inline_rect"].is_none());
    assert!(hashes["card"].is_none());
    assert!(hashes["card_rect"].is_none());
    assert!(hashes["in_moving_viewport"].is_none());
    assert!(hashes["in_dynamic_view_box"].is_none());
    assert!(hashes["in_static_viewport"].is_some());
}

#[test]
fn a_child_keeps_its_hashes_where_nothing_moves_it() {
    let label = "dynamic sibling";
    let hashes = hashes_by_id(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width={200} height="200">
            <g transform="translate(10, 10)" opacity={0.5}>
                <text>{label}</text>
                {static_card()}
            </g>
        </svg>
    ));

    assert!(hashes["card"].is_some());
    assert!(hashes["card_rect"].is_some());
}

/// The first group a `<use>` with the given id instantiates.
fn used_group<'a>(group: &'a usvgr::Group, use_id: &str) -> Option<&'a usvgr::Group> {
    for node in group.children() {
        let usvgr::Node::Group(g) = node else {
            continue;
        };
        if g.id() == use_id {
            return g.children().iter().find_map(|child| match child {
                usvgr::Node::Group(used) => Some(&**used),
                _ => None,
            });
        }
        if let Some(found) = used_group(g, use_id) {
            return Some(found);
        }
    }
    None
}

#[test]
fn what_a_moving_use_draws_is_not_static() {
    let x = 12;
    let spin = fframes::Transform::rotate(30.0);
    let tree = fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width="200" height="200">
            <defs>
                <g id="moved"><rect x="0" y="0" width="5" height="5" /></g>
                <g id="spun"><rect x="0" y="0" width="5" height="5" /></g>
                <g id="still"><rect x="0" y="0" width="5" height="5" /></g>
            </defs>
            <use id="moved_use" href="#moved" x={x} y="0" />
            <g transform={spin}>
                <use id="spun_use" href="#spun" x="0" y="0" />
            </g>
            <g opacity={0.5}>
                <use id="still_use" href="#still" x="40" y="0" />
            </g>
        </svg>
    )
    .into_svg_tree(
        &usvgr::Options::default(),
        &mut usvgr::Cache::default(),
        &usvgr::fontdb::Database::default(),
    )
    .unwrap();

    let hash = |use_id| {
        used_group(tree.root(), use_id)
            .expect("the group the use draws")
            .static_hash()
    };
    assert!(hash("moved_use").is_none());
    assert!(hash("spun_use").is_none());
    assert!(hash("still_use").is_some());
}

#[test]
fn the_same_content_under_different_static_transforms_hashes_differently() {
    let label = "dynamic sibling";
    let hashes = hashes_by_id(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width="200" height="200">
            <g transform="scale(2)">
                <text>{label}</text>
                <g id="doubled"><rect x="0" y="0" width="5" height="5" /></g>
            </g>
            <g transform="scale(0.5)">
                <text>{label}</text>
                <g id="halved"><rect x="0" y="0" width="5" height="5" /></g>
            </g>
        </svg>
    ));

    assert!(hashes["doubled"].is_some());
    assert!(hashes["halved"].is_some());
    assert_ne!(hashes["doubled"], hashes["halved"]);
}

#[test]
fn percentage_lengths_under_a_dynamic_viewport_are_not_static() {
    let width = 400;
    let hashes = hashes_by_id(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width={width} height="200">
            <rect id="percent" x="0" y="0" width="50%" height="10" fill="red" />
            <rect id="absolute" x="0" y="0" width="50" height="10" fill="red" />
        </svg>
    ));

    assert!(hashes["percent"].is_none());
    assert!(hashes["absolute"].is_some());
}

#[test]
fn references_are_resolved_within_the_invocation() {
    let color = "#ff0000";
    let hashes = hashes_by_id(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width="200" height="200">
            <defs>
                <linearGradient id="static_gradient">
                    <stop offset="0" stop-color="red" />
                    <stop offset="1" stop-color="blue" />
                </linearGradient>
                <linearGradient id="dynamic_gradient">
                    <stop offset="0" stop-color={color} />
                    <stop offset="1" stop-color="blue" />
                </linearGradient>
                <rect id="symbol" x="0" y="0" width="20" height="20" fill="green" />
                <clipPath id="clip">
                    <rect x="0" y="0" width="20" height="20" />
                </clipPath>
            </defs>
            <rect id="static_ref" x="0" y="0" width="50" height="50" fill="url(#static_gradient)" />
            <rect id="dynamic_ref" x="0" y="0" width="50" height="50" fill="url(#dynamic_gradient)" />
            <rect id="unknown_ref" x="0" y="0" width="50" height="50" fill="url(#defined_elsewhere)" stroke="black" />
            <g id="clipped" clip-path="url(#clip)">
                <rect x="0" y="0" width="50" height="50" fill="red" />
            </g>
            <use id="static_use" href="#symbol" x="10" y="10" />
        </svg>
    ));

    assert!(hashes["static_ref"].is_some());
    assert!(hashes["dynamic_ref"].is_none());
    assert!(hashes["unknown_ref"].is_none());
    assert!(hashes["clipped"].is_some());
    assert!(hashes["static_use"].is_some());
}

#[test]
fn identical_nodes_referencing_different_definitions_hash_differently() {
    let first = hashes_by_id(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width="200" height="200">
            <defs>
                <linearGradient id="g">
                    <stop offset="0" stop-color="red" />
                </linearGradient>
            </defs>
            <rect id="r" x="0" y="0" width="50" height="50" fill="url(#g)" />
        </svg>
    ));
    let second = hashes_by_id(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width="200" height="200">
            <defs>
                <linearGradient id="g">
                    <stop offset="0" stop-color="blue" />
                </linearGradient>
            </defs>
            <rect id="r" x="0" y="0" width="50" height="50" fill="url(#g)" />
        </svg>
    ));

    assert!(first["r"].is_some());
    assert!(second["r"].is_some());
    assert_ne!(first["r"], second["r"]);
}

fn collect(group: &usvgr::Group, out: &mut HashMap<String, Option<u64>>) {
    for node in group.children() {
        match node {
            usvgr::Node::Group(g) => {
                if !g.id().is_empty() {
                    out.insert(g.id().to_owned(), g.static_hash());
                }
                collect(g, out);
            }
            usvgr::Node::Path(p) if !p.id().is_empty() => {
                out.insert(p.id().to_owned(), p.static_hash());
            }
            usvgr::Node::FastShape(e) if !e.path().id().is_empty() => {
                out.insert(e.path().id().to_owned(), e.path().static_hash());
            }
            _ => {}
        }
    }
}
