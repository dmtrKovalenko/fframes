//! Opt-in development of `FFmpeg`'s linear `ProRes RAW` Bayer frames.

use std::{
    path::Path,
    sync::{Arc, LazyLock},
};

use ffmpeg_sys_fframes::*;

use super::{DecodeMode, FFmpegDecoder, FFmpegFrameBuf, PlaybackSpeed};
use crate::{FFramesMediaError, ImageData, Result, rendered_image};

pub(super) const SENSOR_FORMAT: AVPixelFormat = if cfg!(target_endian = "little") {
    AVPixelFormat::AV_PIX_FMT_BAYER_RGGB16LE
} else {
    AVPixelFormat::AV_PIX_FMT_BAYER_RGGB16BE
};

fn invalid(message: &str) -> FFramesMediaError {
    FFramesMediaError::LibAVVideoDecodingError((
        AVERROR_INVALIDDATA,
        format!("ProRes RAW: {message}"),
    ))
}

#[cfg(ffmpeg_9_0)]
fn require_decoder() -> Result<()> {
    if unsafe { avcodec_find_decoder(AVCodecID::AV_CODEC_ID_PRORES_RAW) }.is_null() {
        return Err(FFramesMediaError::LibAVVideoDecodingError((
            AVERROR_DECODER_NOT_FOUND,
            "This FFmpeg build has no ProRes RAW decoder".to_owned(),
        )));
    }
    Ok(())
}

#[cfg(not(ffmpeg_9_0))]
fn require_decoder() -> Result<()> {
    Err(invalid(
        "development requires FFmpeg 9 or newer with RAW color metadata",
    ))
}

/// As-shot color values for one `ProRes RAW` frame. These can change within a clip.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct ProResRawMetadata {
    /// Sensor black point, normalized to the 16-bit sample range.
    pub black_level: f32,
    /// Sensor white point in the same units as `black_level`.
    pub white_level: f32,
    /// Red, green (always 1) and blue multipliers before demosaicing.
    pub white_balance: [f32; 3],
    /// Informational color temperature in kelvin, when present.
    pub color_temperature: Option<u32>,
    /// Row-major linear camera RGB to CIE 1931 XYZ matrix, relative to D65.
    pub camera_to_xyz_d65: [[f32; 3]; 3],
    /// Linear scale after the camera matrix, including the encoded headroom.
    pub gain: f32,
}

#[cfg(ffmpeg_9_0)]
fn metadata(frame: &AVFrame) -> Result<ProResRawMetadata> {
    // SAFETY: frame is a retained reference to a decoded full-sensor frame.
    let side = unsafe {
        av_frame_get_side_data(frame, AVFrameSideDataType::AV_FRAME_DATA_RAW_COLOR_PARAMS).as_ref()
    }
    .ok_or_else(|| invalid("missing RAW color metadata"))?;
    if side.data.is_null() || side.size < size_of::<AVRawColorParams>() {
        return Err(invalid("truncated RAW color metadata"));
    }
    // SAFETY: libavutil owns this typed payload. Check the tag as an integer
    // before reading the bindgen enum, in case a newer library adds a variant.
    const { assert!(size_of::<AVRawColorParamsType>() == size_of::<u32>()) };
    let tag = unsafe {
        side.data
            .add(std::mem::offset_of!(AVRawColorParams, type_))
            .cast::<u32>()
            .read_unaligned()
    };
    if tag != AVRawColorParamsType::AV_RAW_COLOR_PARAMS_PRORES_RAW as u32 {
        return Err(invalid("unexpected RAW color metadata type"));
    }
    let raw = unsafe { side.data.cast::<AVRawColorParams>().read_unaligned() };
    let params = unsafe { raw.codec.prores_raw };
    let value = |r: AVRational| r.num as f32 / r.den as f32;
    let black_level = value(raw.black_level);
    let white_level = value(raw.white_level);
    let white_balance = [value(params.wb_red), 1., value(params.wb_blue)];
    let gain = value(params.gain);
    let camera_to_xyz_d65 = params.color_matrix.map(|row| row.map(value));
    let levels_ok = 0. <= black_level && black_level < white_level && white_level <= 1.;
    let gains_ok = white_balance
        .iter()
        .chain([&gain])
        .all(|&v| v.is_finite() && v > 0.);
    let matrix_ok = camera_to_xyz_d65.iter().flatten().all(|v| v.is_finite())
        && camera_to_xyz_d65.iter().flatten().any(|&v| v != 0.);
    if !levels_ok || !gains_ok || !matrix_ok {
        return Err(invalid(
            "invalid sensor levels, white balance, gain or camera matrix",
        ));
    }
    Ok(ProResRawMetadata {
        black_level,
        white_level,
        white_balance,
        color_temperature: (raw.wb_cct != 0).then_some(raw.wb_cct),
        camera_to_xyz_d65,
        gain,
    })
}

#[cfg(not(ffmpeg_9_0))]
fn metadata(_frame: &AVFrame) -> Result<ProResRawMetadata> {
    Err(invalid(
        "development requires FFmpeg 9 or newer with RAW color metadata",
    ))
}

/// A retained, immutable `ProRes RAW` frame. The decoder can seek or advance independently.
#[derive(Debug)]
pub struct ProResRawFrame {
    source: Arc<FFmpegFrameBuf>,
    metadata: ProResRawMetadata,
}

impl FFmpegDecoder {
    /// Opens the software decoder with the entire `ProRes RAW` sensor area available.
    /// This path keeps no additional decoded frames for scrubbing.
    /// On indexed local MOV files, a short forward jump can read earlier
    /// independent packets without decoding their image data.
    ///
    /// # Safety
    /// Has the same libav initialization requirements as [`Self::new`].
    pub unsafe fn new_prores_raw(path: &Path, target_fps: usize) -> Result<Self> {
        if !(1..=(i32::MAX / PlaybackSpeed::SCALE) as usize).contains(&target_fps) {
            return Err(invalid("invalid target frame rate"));
        }
        require_decoder()?;
        let mut decoder =
            unsafe { Self::new_with_mode(path, target_fps, 1, DecodeMode::Software)? };
        if !decoder.video_stream_info.prores_raw {
            return Err(invalid(
                "expected a ProRes RAW or ProRes RAW HQ video stream",
            ));
        }
        // An eight-frame scrubbing history would pin eight full sensor planes.
        decoder.recent_capacity = 0;
        decoder.raw_movie_len = decoder.local_movie_len();
        Ok(decoder)
    }

    fn seekable_raw_mov(&self) -> Option<&AVFormatContext> {
        if !self.video_stream_info.prores_raw {
            return None;
        }
        // SAFETY: new_with_mode opened and owns the demuxer and its IO context.
        unsafe {
            let input = &*self.fmt_ctx;
            (input.iformat == av_find_input_format(c"mov".as_ptr())
                && input.ctx_flags & AVFMTCTX_UNSEEKABLE == 0
                && input.pb.as_ref()?.seekable & AVIO_SEEKABLE_NORMAL != 0)
                .then_some(input)
        }
    }

    // Only packet skipping requires a known size. Never probe remote inputs.
    fn local_movie_len(&self) -> Option<i64> {
        let input = self.seekable_raw_mov()?;
        // SAFETY: the decoder owns the open IO context and its URL.
        unsafe {
            if input.url.is_null() {
                return None;
            }
            let protocol = avio_find_protocol_name(input.url);
            if protocol.is_null() || std::ffi::CStr::from_ptr(protocol) != c"file" {
                return None;
            }
            let len = avio_size(input.pb);
            (len > 0).then_some(len)
        }
    }

    // The MOV index uses decode time. The key packet it finds can be
    // presented too late even though an earlier packet covers the request.
    pub(super) fn raw_seek_preroll(&self, target_pts: i64, seek_pts: i64) -> Option<i64> {
        self.seekable_raw_mov()?;
        // SAFETY: the decoder just read the first video packet after a seek.
        let packet = unsafe { &*self.pkt };
        if !(1..=seek_pts).contains(&packet.dts)
            || packet.pts <= target_pts
            || packet.flags & !AV_PKT_FLAG_DISPOSABLE != AV_PKT_FLAG_KEY
            || packet.side_data_elems != 0
        {
            return None;
        }
        // Move back by the observed overshoot. If the offset changes, at
        // least double the lookback each time. 0 < DTS <= seek <= target < PTS.
        let rewind = (packet.pts - target_pts).max(target_pts - seek_pts);
        Some((packet.dts - rewind).max(0))
    }

    // ProRes RAW stores each sensor image and calibration independently. For
    // short jumps, read through to an indexed sample without decoding earlier
    // images. The MOV index uses decode time, so keep checking actual packet
    // PTS and preserve side data, edits and the last frame before EOF.
    pub(super) fn can_skip_raw_packet(&self, target_pts: i64, len: i64) -> bool {
        // SAFETY: called with a live packet from this decoder's video stream.
        // The borrowed index entry is read before advancing the demuxer.
        unsafe {
            let packet = &*self.pkt;
            if packet.pts == AV_NOPTS_VALUE
                || packet.pts != packet.dts
                || packet.pts >= target_pts
                || packet.flags != AV_PKT_FLAG_KEY
                || packet.side_data_elems != 0
                || packet.pos < 0
                || packet.size <= 0
            {
                return false;
            }
            let stream = *(*self.fmt_ctx)
                .streams
                .add(self.video_stream_info.stream_index as usize);
            if (*stream).nb_frames != i64::from(avformat_index_get_entries_count(stream)) {
                return false;
            }
            avformat_index_get_entry_from_timestamp(
                stream,
                target_pts,
                AVSEEK_FLAG_BACKWARD | AVSEEK_FLAG_ANY,
            )
            .as_ref()
            .is_some_and(|entry| {
                entry.timestamp == target_pts
                    && entry.flags() == AVINDEX_KEYFRAME
                    && entry.pos >= packet.pos
                    && entry.pos - packet.pos >= i64::from(packet.size)
                    // A fast-start MOV can have a complete index but a truncated payload.
                    && entry.size() > 0
                    && entry.pos <= len - i64::from(entry.size())
            })
        }
    }

    /// Keeps the current frame and its camera metadata for [`ProResRawFrame::develop`].
    /// Requires a successfully decoded software frame, e.g. from [`Self::new_prores_raw`].
    pub fn retained_prores_raw_frame(&self) -> Result<ProResRawFrame> {
        if !self.video_stream_info.prores_raw || !self.has_decoded_frame {
            return Err(invalid("expected a decoded software ProRes RAW frame"));
        }
        let source = self.retained_frame()?;
        let frame = unsafe { &*source.latest_av_frame };
        if frame.format != SENSOR_FORMAT as i32 {
            return Err(invalid("expected a native 16-bit RGGB sensor plane"));
        }
        let metadata = metadata(frame)?;
        Ok(ProResRawFrame { source, metadata })
    }
}

impl ProResRawFrame {
    /// Color information read from this frame's header.
    pub fn metadata(&self) -> &ProResRawMetadata {
        &self.metadata
    }

    /// Develops a cropped, opaque sRGB image on the CPU.
    ///
    /// Applies as-shot white balance, bilinear demosaicing, the camera matrix and gain,
    /// then exposure in stops (0 for as-shot, +1 doubles linear light). Clips to SDR
    /// only at the final sRGB encoding. No tone mapping or camera look is applied.
    /// Returns an error for invalid exposure, dimensions or crop. The image uses
    /// one output pixel per visible sensel, without correcting pixel aspect ratio.
    pub fn develop(&self, exposure_stops: f32) -> Result<ImageData<'static>> {
        let [red, _, blue] = self.metadata.white_balance;
        self.develop_with_white_balance(exposure_stops, red, blue)
    }

    /// Like [`Self::develop`], replacing the as-shot red and blue multipliers
    /// for this image only. Gains are positive absolute camera-space values.
    /// Green stays at 1. The frame's metadata remains unchanged.
    /// Returns an error if the gains or exposure exceed the finite transform range.
    pub fn develop_with_white_balance(
        &self,
        exposure_stops: f32,
        red_gain: f32,
        blue_gain: f32,
    ) -> Result<ImageData<'static>> {
        let wb = [red_gain, 1., blue_gain];
        if !wb.iter().all(|v| v.is_finite() && *v > 0.) {
            return Err(invalid("white balance gains must be positive and finite"));
        }
        let gain = self.metadata.gain * exposure_stops.exp2();
        if !gain.is_finite() || gain <= 0. {
            return Err(invalid("exposure must give a finite, positive gain"));
        }

        // SAFETY: only retained_frame constructs source, so its data and side data
        // stay alive and cannot be overwritten by a later decode.
        let frame = unsafe { &*self.source.latest_av_frame };
        let (width, height) = (frame.width as usize, frame.height as usize);
        if frame.width < 2
            || frame.height < 2
            || frame.data[0].is_null()
            || frame.linesize[0] / 2 < frame.width
            || frame.crop_left >= width
            || frame.crop_right >= width - frame.crop_left
            || frame.crop_top >= height
            || frame.crop_bottom >= height - frame.crop_top
        {
            return Err(invalid("invalid dimensions, stride or crop"));
        }
        let cols = frame.crop_left..width - frame.crop_right;
        let rows = frame.crop_top..height - frame.crop_bottom;
        let matrix = self.metadata.to_srgb(gain);
        let range = self.metadata.white_level - self.metadata.black_level;
        let max_input = red_gain.max(blue_gain).max(1.) / range;
        // Four sensels contribute to each interpolated channel, three channels
        // to each output color. Allow for rounding when scaling the sensor
        // codes and keep the sums well below overflow even at extreme gains.
        let limit = f32::MAX / 8.;
        if max_input > limit || matrix.iter().flatten().any(|v| v.abs() > limit / max_input) {
            return Err(invalid(
                "exposure or white balance exceeds the color transform range",
            ));
        }
        let gains = wb.map(|v| v / (range * 65535.));
        let len = cols
            .len()
            .checked_mul(rows.len())
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| invalid("image dimensions overflow"))?;
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(len)
            .map_err(|_| FFramesMediaError::LibAVAllocationError("ProRes RAW image"))?;
        let mut above = Vec::new();
        let mut row = Vec::new();
        let mut below = Vec::new();
        if rows.start > 0 {
            self.read_row(rows.start - 1, gains, &mut above);
        }
        self.read_row(rows.start, gains, &mut row);
        let transfer = &*SRGB;
        // Interpolate in the original mosaic, even across an odd crop boundary.
        for y in rows.clone() {
            if y + 1 < height {
                self.read_row(y + 1, gains, &mut below);
            }
            let neighbors = [
                if y == 0 { &below[..] } else { &above[..] },
                &row[..],
                if y + 1 == height {
                    &above[..]
                } else {
                    &below[..]
                },
            ];
            for x in cols.clone() {
                let rgb = interpolate(neighbors, x, y, height);
                let [r, g, b] = matrix.map(|m| encode(transfer, dot(m, rgb)));
                pixels.extend_from_slice(&[r, g, b, 255]);
            }
            std::mem::swap(&mut above, &mut row);
            std::mem::swap(&mut row, &mut below);
        }
        Ok(rendered_image(cols.len() as u32, rows.len() as u32, pixels))
    }

    fn read_row(&self, y: usize, gains: [f32; 3], out: &mut Vec<f32>) {
        // SAFETY: the full sensor plane and positive stride are checked in develop.
        // Only read active samples, excluding any uninitialized row padding.
        let samples = unsafe {
            let frame = &*self.source.latest_av_frame;
            let ptr = frame.data[0].add(y * frame.linesize[0] as usize);
            std::slice::from_raw_parts(ptr.cast::<[u8; 2]>(), frame.width as usize)
        };
        let black = self.metadata.black_level * 65535.;
        let gains = [gains[y % 2], gains[y % 2 + 1]];
        out.clear();
        out.extend(
            samples
                .iter()
                .enumerate()
                .map(|(x, &bytes)| (f32::from(u16::from_ne_bytes(bytes)) - black) * gains[x % 2]),
        );
    }
}

// Missing colors are averages of the available same-color neighbors. At a
// sensor edge repeat the opposite neighbor, weighting green by actual counts.
// develop bounds the sum of four samples. f32::midpoint would widen each
// pair to f64 in the inner loop for overflow protection we already have.
#[allow(clippy::manual_midpoint)]
fn interpolate([above, row, below]: [&[f32]; 3], x: usize, y: usize, height: usize) -> [f32; 3] {
    let left = if x > 0 { x - 1 } else { 1 };
    let right = if x + 1 < row.len() { x + 1 } else { x - 1 };
    let horizontal = (row[left] + row[right]) * 0.5;
    let vertical = (above[x] + below[x]) * 0.5;
    if x % 2 != y % 2 {
        return if y.is_multiple_of(2) {
            [horizontal, row[x], vertical]
        } else {
            [vertical, row[x], horizontal]
        };
    }
    let green = match (left == right, y == 0 || y + 1 == height) {
        (true, false) => (horizontal + 2. * vertical) / 3.,
        (false, true) => (2. * horizontal + vertical) / 3.,
        _ => (horizontal + vertical) * 0.5,
    };
    let diagonal = (above[left] + above[right] + below[left] + below[right]) * 0.25;
    if y.is_multiple_of(2) {
        [row[x], green, diagonal]
    } else {
        [diagonal, green, row[x]]
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl ProResRawMetadata {
    fn to_srgb(self, gain: f32) -> [[f32; 3]; 3] {
        // XYZ D65 to linear sRGB, CSS Color 4 §18. Fold both matrices once per frame.
        let xyz_to_srgb = [
            [3.240_97, -1.537_383_2, -0.498_610_76],
            [-0.969_243_65, 1.875_967_5, 0.041_555_06],
            [0.055_630_08, -0.203_976_96, 1.056_971_5],
        ];
        xyz_to_srgb
            .map(|row| [0, 1, 2].map(|c| dot(row, self.camera_to_xyz_d65.map(|r| r[c])) * gain))
    }
}

fn srgb(linear: f32) -> u8 {
    let encoded = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1. / 2.4) - 0.055
    };
    (encoded * 255. + 0.5) as u8
}

// The maximum slope in byte units is 12.92 * 255 < 4096. Each interval spans
// at most one rounding threshold. Find it once instead of evaluating three
// powers per pixel, preserving the exact final rounding of the transfer curve.
static SRGB: LazyLock<[(u8, f32); 4096]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let start = i as f32 / 4096.;
        let end = (i + 1) as f32 / 4096.;
        let base = srgb(start);
        if srgb(end) == base {
            return (base, 2.);
        }
        let (mut lo, mut hi) = (start.to_bits(), end.to_bits());
        while hi - lo > 1 {
            let mid = lo.midpoint(hi);
            if srgb(f32::from_bits(mid)) == base {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (base, f32::from_bits(hi))
    })
});

fn encode(table: &[(u8, f32); 4096], linear: f32) -> u8 {
    let (base, threshold) = table[usize::from((linear * 4096.) as u16).min(4095)];
    base.saturating_add(u8::from(linear >= threshold))
}

#[test]
fn transfer_has_the_same_rounding_at_every_interval_and_threshold() {
    for (index, &(_, threshold)) in SRGB.iter().enumerate() {
        let start = index as f32 / 4096.;
        for value in [
            start.next_down(),
            start,
            start.next_up(),
            threshold.next_down(),
            threshold,
            threshold.next_up(),
        ] {
            assert_eq!(encode(&SRGB, value), srgb(value));
        }
    }
}

#[test]
#[cfg(ffmpeg_9_0)]
fn rejects_missing_truncated_or_invalid_color_data() {
    // SAFETY: the frame and its side data belong exclusively to this test.
    unsafe {
        let frame = super::HostFrame(av_frame_alloc());
        assert!(!frame.0.is_null());
        let read = || metadata(&*frame.0);
        assert!(read().is_err());
        let params = av_raw_color_params_create_side_data(frame.0);
        assert!(!params.is_null());
        assert!(read().is_err()); // AV_RAW_COLOR_PARAMS_NONE

        let zero = AVRational { num: 0, den: 1 };
        let one = AVRational { num: 1, den: 1 };
        (*params).type_ = AVRawColorParamsType::AV_RAW_COLOR_PARAMS_PRORES_RAW;
        (*params).black_level = zero;
        (*params).white_level = one;
        let camera = AVProResRawColorParams {
            wb_red: one,
            wb_blue: one,
            gain: one,
            color_matrix: [[one, zero, zero], [zero, one, zero], [zero, zero, one]],
        };
        (*params).codec.prores_raw = camera;
        assert!(read().is_ok());
        (*params).white_level = zero;
        assert!(read().is_err());
        (*params).white_level = one;
        (*params).codec.prores_raw.gain.den = 0;
        assert!(read().is_err());
        (*params).codec.prores_raw.gain = one;
        (*params).codec.prores_raw.color_matrix = [[zero; 3]; 3];
        assert!(read().is_err());
        (*params).codec.prores_raw = camera;
        assert!(read().is_ok());
        let side =
            av_frame_get_side_data(frame.0, AVFrameSideDataType::AV_FRAME_DATA_RAW_COLOR_PARAMS);
        (*side).size = size_of::<AVRawColorParams>() - 1;
        assert!(read().is_err());
    }
}

#[test]
#[cfg(ffmpeg_9_0)]
fn short_jumps_skip_only_complete_indexed_sensor_frames() {
    if require_decoder().is_err() {
        return;
    }
    let source = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/prores_raw/prores_raw.mov"
    ));
    let open = || unsafe { FFmpegDecoder::new_prores_raw(source, 50).unwrap() };
    let sample = |decoder: &mut FFmpegDecoder, offset| {
        assert!(unsafe { decoder.decode_up_to(offset).unwrap() });
        decoder
            .retained_prores_raw_frame()
            .unwrap()
            .develop(0.)
            .unwrap()
    };
    // FFmpeg increments frame_num for each frame it returns to the caller.
    let decoded = |decoder: &FFmpegDecoder| unsafe { (*decoder.codec_ctx).frame_num };
    let mut ordinary =
        unsafe { FFmpegDecoder::new_with_mode(source, 50, 1, DecodeMode::Software).unwrap() };
    let last = sample(&mut ordinary, 8);
    assert_eq!(decoded(&ordinary), 5);

    let mut decoder = open();
    sample(&mut decoder, 0);
    for offset in [8, 8, 9] {
        assert_eq!(sample(&mut decoder, offset).image.data, last.image.data);
    }
    assert!(!unsafe { decoder.decode_up_to(10).unwrap() });
    assert_eq!(decoded(&decoder), 2);
    assert_eq!(decoder.seeks(), 0);

    // No exact indexed time at 7/50 s. Keep decoding available samples if
    // the index advertises a frame beyond the end of the file as well.
    let mut off_grid = open();
    assert_eq!(sample(&mut off_grid, 7).image.data, last.image.data);
    assert_eq!(decoded(&off_grid), 5);
    let mut short_file = open();
    short_file.raw_movie_len = Some(32);
    assert_eq!(sample(&mut short_file, 8).image.data, last.image.data);
    assert_eq!(decoded(&short_file), 5);
}
