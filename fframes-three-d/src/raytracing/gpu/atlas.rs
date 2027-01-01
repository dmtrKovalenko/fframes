//! The mip data is immutable. A camera move, morph, moving light or change of
//! UV transform needs new descriptors but can reuse the same buffer of texels.

use std::sync::{Arc, PoisonError, Weak};

use crate::color::srgb_to_linear;
use crate::render::post::Image;
use crate::texture::Levels;
use crate::{EnvironmentMap, LightMap, Texture, TraceError};

use super::Engine;

// Only retain the last atlas on each device, with room for three 4K textures
// (85 MiB each with their mipmaps) and a panorama. Larger buffers are owned solely
// by the prepared scenes that use them, and every scene packs and uploads its own.
const CACHE_BYTES: u64 = 288 * 1024 * 1024;

pub(super) struct Cached {
    order: Vec<Key>,
    buffer: wgpu::Buffer,
}

// Weak keys prevent address reuse without keeping CPU pixels, layer handles
// or their underlying devices alive.
enum Key {
    Rgba(Weak<Levels>),
    Bake(Weak<[Image]>),
    Sky(Weak<EnvironmentMap>),
}

pub(super) enum Source {
    Rgba(Arc<Texture>),
    Bake(LightMap),
    Sky(Arc<EnvironmentMap>),
}

impl Source {
    fn key(&self) -> Key {
        match self {
            Self::Rgba(t) => Key::Rgba(Arc::downgrade(t.shared_levels())),
            Self::Bake(b) => Key::Bake(Arc::downgrade(&b.levels)),
            Self::Sky(s) => Key::Sky(Arc::downgrade(s)),
        }
    }

    fn matches(&self, key: &Key) -> bool {
        match (self, key) {
            (Self::Rgba(t), Key::Rgba(w)) => w.as_ptr() == Arc::as_ptr(t.shared_levels()),
            (Self::Bake(b), Key::Bake(w)) => std::ptr::eq(w.as_ptr(), Arc::as_ptr(&b.levels)),
            (Self::Sky(s), Key::Sky(w)) => w.as_ptr() == Arc::as_ptr(s),
            _ => false,
        }
    }

    fn append(&self, words: &mut Vec<u32>) {
        match self {
            Self::Rgba(t) => {
                for (_, _, rgba) in t.levels() {
                    words.extend(rgba.iter().map(|c| u32::from_le_bytes(*c)));
                }
            }
            Self::Bake(b) => {
                for level in b.levels.iter() {
                    words.extend(
                        level
                            .data
                            .iter()
                            .flat_map(|c| c.truncate().to_array().map(f32::to_bits)),
                    );
                }
            }
            Self::Sky(s) => {
                for (_, _, rgb) in s.levels() {
                    words.extend(rgb.iter().flat_map(|c| c.to_array().map(f32::to_bits)));
                }
            }
        }
    }
}

pub(super) struct Texels {
    pub sources: Vec<Source>,
    pub len: usize,
}

impl Texels {
    pub fn new() -> Self {
        Self {
            sources: Vec::new(),
            len: 256,
        }
    }

    pub fn upload(&self, engine: &Engine) -> Result<wgpu::Buffer, TraceError> {
        let bytes = self.len.saturating_mul(4) as u64;
        let limits = engine.device.limits();
        if bytes
            > limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size)
        {
            return Err(TraceError::Limit(format!(
                "texture atlas requires {bytes} bytes"
            )));
        }
        let mut slot = engine.atlas.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(last) = slot.as_ref()
            && last.order.len() == self.sources.len()
            && self
                .sources
                .iter()
                .zip(&last.order)
                .all(|(s, k)| s.matches(k))
        {
            return Ok(last.buffer.clone());
        }
        // Release the cache's old reference before allocating the new buffer.
        *slot = None;
        let mut words = Vec::with_capacity(self.len);
        // The first 256 words decode sRGB before interpolation.
        words.extend((0..256).map(|i| srgb_to_linear(i as f32 / 255.).to_bits()));
        for source in &self.sources {
            source.append(&mut words);
        }
        debug_assert_eq!(words.len(), self.len);
        let buffer = engine.storage("texels", &words)?;
        if bytes <= CACHE_BYTES {
            *slot = Some(Cached {
                order: self.sources.iter().map(Source::key).collect(),
                buffer: buffer.clone(),
            });
        }
        Ok(buffer)
    }
}
