//! A small renderer for scenes full of light. It works in linear light from the first
//! lamp to the film curve, so that glow, reflections and haze add up the way they do in
//! front of a lens.

pub mod camera;
pub mod image;
pub mod ink;
pub mod mirror;
pub mod post;
pub mod scene;
pub mod sky;
pub mod stone;
pub mod store;
pub mod stroke;
pub mod text;
pub mod volume;
pub mod water;
pub mod weather;
