use std::{ffi::CString, path::Path};

use super::renderer_error::{RenderEncodingError, RenderEncodingResult};
use crate::ffmpeg_sys_fframes::{
    AV_CH_LAYOUT_MONO, AVChannelLayout, AVChannelLayout__bindgen_ty_1, AVChannelOrder,
};

/// The path for libav, with the exact bytes of a name that is not UTF-8: replaced
/// characters could name another existing file.
pub(super) fn c_path(path: &Path) -> RenderEncodingResult<CString> {
    CString::new(path.as_os_str().as_encoded_bytes()).map_err(RenderEncodingError::CStringError)
}

pub const STEREO_CH_LAYOUT: AVChannelLayout = AVChannelLayout {
    order: AVChannelOrder::AV_CHANNEL_ORDER_NATIVE,
    nb_channels: 2,
    u: AVChannelLayout__bindgen_ty_1 {
        mask: crate::ffmpeg_sys_fframes::AV_CH_LAYOUT_STEREO,
    },
    opaque: std::ptr::null_mut(),
};

#[allow(dead_code)]
pub const MONO_CH_LAYOUT: AVChannelLayout = AVChannelLayout {
    order: AVChannelOrder::AV_CHANNEL_ORDER_NATIVE,
    nb_channels: 1,
    u: AVChannelLayout__bindgen_ty_1 {
        mask: AV_CH_LAYOUT_MONO,
    },
    opaque: std::ptr::null_mut(),
};

#[macro_export]
macro_rules! ffmpeg_action {
    ($x:expr, $err:expr) => {
        let res = $x;

        if (res < 0) {
            return Err($err);
        }
    };
}

#[macro_export]
macro_rules! ffmpeg_loggable_action {
    ($x:expr) => {
        $crate::media::libav_log::clear_last_error();
        let res = $x;

        if (res < 0) {
            return Err($crate::renderer::encoder::ffmpeg_error_with_cause(res));
        }
    };
}
