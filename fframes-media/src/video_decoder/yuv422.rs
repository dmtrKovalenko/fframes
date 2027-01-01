//! Preserve low luma bits through the BT.709 matrix for unscaled camera sources.
//! The default swscale path can reduce limited-range luma to 219 levels before
//! range expansion, leaving nominal white at 253.

use std::mem::MaybeUninit;

use super::*;

impl SwsScaler {
    // SAFETY: convert() provides a valid frame of the current format and a reserved
    // destination. For planes passing the pointer and stride checks, each active
    // row must be initialized, readable, immutable for this call and disjoint from dst.
    pub(super) unsafe fn convert_bt709_422(
        &self,
        frame: *const AVFrame,
        dst: &mut Vec<u8>,
    ) -> Result<bool> {
        use AVChromaLocation::{AVCHROMA_LOC_CENTER, AVCHROMA_LOC_UNSPECIFIED};
        let convert = match self.source_format {
            Some(AVPixelFormat::AV_PIX_FMT_YUV422P10LE) => converter::<10>(),
            Some(AVPixelFormat::AV_PIX_FMT_YUV422P12LE) => converter::<12>(),
            _ => return Ok(false),
        };
        let source = self.video_stream_info;
        // As in color_tags, avoid loading an enum with a reserved value from libav.
        const { assert!(size_of::<AVChromaLocation>() == size_of::<u32>()) };
        let location = unsafe {
            (&raw const (*frame).chroma_location)
                .cast::<u32>()
                .read_unaligned()
        };
        let (width, height) = unsafe { ((*frame).width, (*frame).height) };
        // One chroma sample per horizontal pair, as in the unscaled converter.
        // Leave other siting, range, matrix and scaling decisions to swscale.
        if self.source_color
            != Some((
                AVColorSpace::AVCOL_SPC_BT709,
                AVColorRange::AVCOL_RANGE_MPEG,
            ))
            || ![AVCHROMA_LOC_CENTER as u32, AVCHROMA_LOC_UNSPECIFIED as u32].contains(&location)
            || width <= 0
            || width % 2 != 0
            || height <= 0
            || (width, height) != (source.width, source.height)
            || (width, height) != (self.width, self.height)
        {
            return Ok(false);
        }
        let width = width as usize;
        if width
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            != Some(self.frame_data_len)
        {
            return Err(FFramesMediaError::LibAVVideoDecodingError((
                AVERROR_INVALIDDATA,
                "Invalid planar 4:2:2 dimensions".into(),
            )));
        }
        let (data, linesize) = unsafe { (&(*frame).data, &(*frame).linesize) };
        for (plane, bytes) in [2 * width, width, width].into_iter().enumerate() {
            if data[plane].is_null() || (linesize[plane].unsigned_abs() as usize) < bytes {
                return Err(FFramesMediaError::LibAVVideoDecodingError((
                    AVERROR_INVALIDDATA,
                    "Invalid planar 4:2:2 row".into(),
                )));
            }
        }
        dst.clear();
        let pairs = width / 2;
        let rows = dst.spare_capacity_mut()[..self.frame_data_len].chunks_exact_mut(width * 4);
        for (y, row) in rows.enumerate() {
            // SAFETY: decoded planes have one row per output row. Read only
            // active bytes and allow negative strides and unaligned input.
            let plane = |p: usize| unsafe { data[p].offset(y as isize * linesize[p] as isize) };
            let (luma, cb, cr) = unsafe {
                (
                    std::slice::from_raw_parts(plane(0).cast::<[u8; 4]>(), pairs),
                    std::slice::from_raw_parts(plane(1).cast::<[u8; 2]>(), pairs),
                    std::slice::from_raw_parts(plane(2).cast::<[u8; 2]>(), pairs),
                )
            };
            let out = row.as_chunks_mut::<8>().0;
            // SAFETY: converter selects only instructions available on this CPU.
            unsafe { convert(luma, cb, cr, out) };
        }
        // SAFETY: each pair wrote eight RGBA bytes, with no row or column tail.
        unsafe { dst.set_len(self.frame_data_len) };
        Ok(true)
    }
}

type ConvertRow = unsafe fn(&[[u8; 4]], &[[u8; 2]], &[[u8; 2]], &mut [[MaybeUninit<u8>; 8]]);

// Dispatch once per frame. Both targets use the same integer math.
fn converter<const DEPTH: u32>() -> ConvertRow {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        #[target_feature(enable = "avx2")]
        fn avx2<const D: u32>(
            y: &[[u8; 4]],
            cb: &[[u8; 2]],
            cr: &[[u8; 2]],
            dst: &mut [[MaybeUninit<u8>; 8]],
        ) {
            convert_row::<D>(y, cb, cr, dst);
        }
        return avx2::<DEPTH>;
    }
    convert_row::<DEPTH>
}

#[inline]
fn convert_row<const DEPTH: u32>(
    luma: &[[u8; 4]],
    cb: &[[u8; 2]],
    cr: &[[u8; 2]],
    dst: &mut [[MaybeUninit<u8>; 8]],
) {
    // Fixed-point BT.709 (Kr = 0.2126, Kb = 0.0722), 17 fractional bits.
    // Scale Y by 255/219 and centered Cb/Cr by 255/224 before the matrix.
    // Restrict malformed words to the encoded bit depth for i32 headroom,
    // keeping legal excursions through to the final RGB clamp.
    let scale = 1 << (DEPTH - 8);
    let shift = 17 + DEPTH - 8;
    let read = |bytes| i32::from(u16::from_le_bytes(bytes).min((1 << DEPTH) - 1));
    let channel = |v: i32| (v >> shift).clamp(0, 255) as u32;
    for (((pair, &[a, b, c, d]), &u), &v) in dst.iter_mut().zip(luma).zip(cb).zip(cr) {
        let u = read(u) - 128 * scale;
        let v = read(v) - 128 * scale;
        let r = 234_978 * v;
        let g = -27_951 * u - 69_849 * v;
        let b_delta = 276_877 * u;
        let pixel = |y| {
            // The luma coefficient rounds down by 6/73. Compensate for that
            // deficit at white (6/73 * 219 = 18) to round neutral ties up.
            let y = 152_618 * (read(y) - 16 * scale) + (1 << (shift - 1)) + 18 * scale;
            channel(y + r) | (channel(y + g) << 8) | (channel(y + b_delta) << 16) | 0xff00_0000
        };
        let packed = u64::from(pixel([a, b])) | (u64::from(pixel([c, d])) << 32);
        *pair = packed.to_le_bytes().map(MaybeUninit::new);
    }
}

#[test]
fn selected_converter_matches_portable_for_tail_and_malformed_words() {
    fn compare<const DEPTH: u32>() {
        let word = |i: u16| (i.wrapping_mul(3917) % (1 << DEPTH)).to_le_bytes();
        let mut y = [[0; 4]; 37];
        let mut u = [[0; 2]; 37];
        let mut v = [[0; 2]; 37];
        for i in 0..37 {
            let n = i as u16;
            y[i][..2].copy_from_slice(&word(n));
            y[i][2..].copy_from_slice(&word(n + 17));
            u[i] = word(n * 9);
            v[i] = word(n * 21);
        }
        y[0] = [255; 4];
        u[0] = [255; 2];
        v[0] = [255; 2];
        let mut portable = [[MaybeUninit::new(0); 8]; 37];
        let mut selected = [[MaybeUninit::new(1); 8]; 37];
        convert_row::<DEPTH>(&y, &u, &v, &mut portable);
        // SAFETY: dispatch checks the CPU and both arrays start fully initialized.
        unsafe {
            converter::<DEPTH>()(&y, &u, &v, &mut selected);
            assert_eq!(
                selected[0].map(|v| v.assume_init()),
                [255, 184, 255, 255, 255, 184, 255, 255]
            );
            for (p, q) in portable.iter().flatten().zip(selected.iter().flatten()) {
                assert_eq!(p.assume_init(), q.assume_init());
            }
        }
    }
    compare::<10>();
    compare::<12>();
}
