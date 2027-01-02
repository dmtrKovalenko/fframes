use ffmpeg_sys_fframes::{AVCodecParameters, AVPacketSideDataType, av_packet_side_data_get};

/// An orthogonal display matrix can transpose the axes, then flip either one.
/// Reading only its rotation angle would confuse a mirror with a half turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Orientation {
    pub(super) transpose: bool,
    flip_x: bool,
    flip_y: bool,
}

impl Orientation {
    /// `params` and its side data must be valid for the duration of this call.
    pub(super) unsafe fn from_stream(params: *const AVCodecParameters) -> Self {
        let side = unsafe {
            av_packet_side_data_get(
                (*params).coded_side_data,
                (*params).nb_coded_side_data,
                AVPacketSideDataType::AV_PKT_DATA_DISPLAYMATRIX,
            )
            .as_ref()
        };
        let Some(side) = side else {
            return Self::default();
        };
        if side.data.is_null() || side.size < size_of::<[i32; 9]>() {
            return Self::default();
        }
        // The demuxer owns the side data. Copy its nine native-endian entries.
        Self::from_matrix(unsafe { side.data.cast::<[i32; 9]>().read_unaligned() })
    }

    fn from_matrix(matrix: [i32; 9]) -> Self {
        // libavutil/display.h maps (x,y) to (a*x+c*y, b*x+d*y) plus a translation.
        // Rebase the picture at its own origin. Leave scaling, perspective and
        // arbitrary angles alone rather than rounding them to a quarter turn.
        const ONE: i32 = 1 << 30;
        let (transpose, x, y) = match matrix {
            [a, 0, 0, 0, d, 0, _, _, ONE] => (false, a, d),
            [0, b, 0, c, 0, 0, _, _, ONE] => (true, c, b),
            _ => return Self::default(),
        };
        if x.unsigned_abs() != 1 << 16 || y.unsigned_abs() != 1 << 16 {
            return Self::default();
        }
        Self {
            transpose,
            flip_x: x < 0,
            flip_y: y < 0,
        }
    }

    pub(super) fn dimensions(self, width: i32, height: i32) -> (i32, i32) {
        if self.transpose {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Transposed frames come from the scaler's scratch space. All other
    /// frames are already in the destination and can be flipped in place.
    pub(super) fn apply(self, pixels: &mut Vec<u8>, width: usize, scratch: &[u8]) {
        if self.transpose {
            pixels.resize(scratch.len(), 0);
            let source = scratch.as_chunks::<4>().0;
            let height = source.len() / width;
            for (y, row) in pixels
                .as_chunks_mut::<4>()
                .0
                .chunks_exact_mut(width)
                .enumerate()
            {
                let y = if self.flip_y { height - 1 - y } else { y };
                for (x, pixel) in row.iter_mut().enumerate() {
                    let x = if self.flip_x { width - 1 - x } else { x };
                    *pixel = source[x * height + y];
                }
            }
        } else {
            let pixels = pixels.as_chunks_mut::<4>().0;
            // Reversing the entire picture flips both axes.
            if self.flip_y {
                pixels.reverse();
            }
            if self.flip_x != self.flip_y {
                for row in pixels.chunks_exact_mut(width) {
                    row.reverse();
                }
            }
        }
    }
}
