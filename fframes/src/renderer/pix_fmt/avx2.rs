//! Limited-range YUV420 with the same integer rounding and chroma siting as the
//! portable converter. Each block consumes 32 RGBA pixels without deinterleaving.

use std::arch::x86_64::*;

use super::{YuvMatrix, chroma, get_rgb, luma};

/// The caller supplies writable Y, Cb and Cr planes with their independent strides.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn convert(
    matrix: YuvMatrix,
    width: usize,
    height: usize,
    strides: [usize; 3],
    rgba: &[u8],
    planes: [*mut u8; 3],
) {
    let weights = matrix.weights();
    let [y, cb, cr] = weights.map(|[r, g, b]| i32::from_le_bytes([r as u8, g as u8, b as u8, 0]));
    let y_weights = _mm256_set1_epi32(y);
    let uv_weights = _mm256_setr_epi32(cb, cb, cb, cb, cr, cr, cr, cr);
    let sign = _mm256_set1_epi8(i8::MIN);

    // The green luma weight exceeds 127. Multiply unsigned weights by signed
    // pixels centered on 128. Every pair fits i16 since the weights sum to 220.
    // Undo the centering and add the limited-range offset and rounding bias.
    let y_bias = _mm256_set1_epi16(128 * 220 + 16 * 256 + 128);
    let y_order = _mm256_setr_epi32(0, 4, 1, 5, 2, 6, 3, 7);
    let even = _mm256_setr_epi32(0, 2, 4, 6, 0, 2, 4, 6);

    for row in 0..height {
        let pixels = &rgba[row * width * 4..][..width * 4];
        let (blocks, tail) = pixels.as_chunks::<128>();
        let has_chroma = row.is_multiple_of(2);
        // SAFETY: Only complete 32-pixel blocks use vector loads and stores.
        // Each contributes 32 luma bytes and, on even rows, 16 bytes per
        // chroma plane. The scalar tail also stops at the last active pixel.
        unsafe {
            let y = planes[0].add(row * strides[0]);
            let cb = planes[1].add(row / 2 * strides[1]);
            let cr = planes[2].add(row / 2 * strides[2]);
            for (i, block) in blocks.iter().enumerate() {
                let src = block.as_ptr();
                let rgba = [
                    _mm256_loadu_si256(src.cast()),
                    _mm256_loadu_si256(src.add(32).cast()),
                    _mm256_loadu_si256(src.add(64).cast()),
                    _mm256_loadu_si256(src.add(96).cast()),
                ];
                let [a, b, c, d] =
                    rgba.map(|p| _mm256_maddubs_epi16(y_weights, _mm256_xor_si256(p, sign)));
                let lo = _mm256_add_epi16(_mm256_hadd_epi16(a, b), y_bias);
                let hi = _mm256_add_epi16(_mm256_hadd_epi16(c, d), y_bias);
                let packed =
                    _mm256_packus_epi16(_mm256_srli_epi16(lo, 8), _mm256_srli_epi16(hi, 8));
                let ordered = _mm256_permutevar8x32_epi32(packed, y_order);
                _mm256_storeu_si256(y.add(i * 32).cast(), ordered);

                if has_chroma {
                    // Duplicate the four even pixels in each register. Its low
                    // lane computes Cb, the high lane Cr. Both dot products fit
                    // i16. Flipping the high byte's sign bit adds 128 modulo 256.
                    let [a, b, c, d] = rgba.map(|p| {
                        _mm256_maddubs_epi16(_mm256_permutevar8x32_epi32(p, even), uv_weights)
                    });
                    let lo = _mm256_srli_epi16(_mm256_hadd_epi16(a, b), 8);
                    let hi = _mm256_srli_epi16(_mm256_hadd_epi16(c, d), 8);
                    let uv = _mm256_xor_si256(_mm256_packus_epi16(lo, hi), sign);
                    _mm_storeu_si128(cb.add(i * 16).cast(), _mm256_castsi256_si128(uv));
                    _mm_storeu_si128(cr.add(i * 16).cast(), _mm256_extracti128_si256(uv, 1));
                }
            }

            for (i, pixel) in tail.as_chunks::<4>().0.iter().enumerate() {
                let x = blocks.len() * 32 + i;
                let rgb = get_rgb(pixel, 0);
                *y.add(x) = luma(&weights, rgb);
                if has_chroma && i.is_multiple_of(2) {
                    (*cb.add(x / 2), *cr.add(x / 2)) = chroma(&weights, rgb);
                }
            }
        }
    }
}
