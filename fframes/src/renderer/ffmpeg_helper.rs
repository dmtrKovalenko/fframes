use std::{ffi::CString, path::Path};

use super::renderer_error::{RenderEncodingError, RenderEncodingResult};
use crate::ffmpeg_sys_fframes::{
    AV_CH_LAYOUT_MONO, AVChannelLayout, AVChannelLayout__bindgen_ty_1, AVChannelOrder,
};

pub(super) fn display_output_path(path: &Path) -> std::borrow::Cow<'_, str> {
    match path.to_str() {
        Some(name) => name.into(),
        None => path
            .as_os_str()
            .as_encoded_bytes()
            .escape_ascii()
            .to_string()
            .into(),
    }
}

/// `FFmpeg` reopens these paths to read segments and move the final index.
/// Replacing invalid UTF-8 could open or truncate a different file.
pub(super) fn video_path(path: &Path) -> RenderEncodingResult<CString> {
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;

        let bytes = path.as_os_str().as_bytes();
        // Keep valid FFmpeg URLs intact. A native byte path such as "file:…"
        // must be interpreted as a relative filename, even with a colon.
        if path.is_relative() && path.to_str().is_none() {
            [b"./".as_slice(), bytes].concat()
        } else {
            bytes.to_vec()
        }
    };
    #[cfg(not(unix))]
    let bytes = path
        .to_str()
        .ok_or_else(|| RenderEncodingError::CantOpenFile(path.to_owned()))?;

    CString::new(bytes).map_err(RenderEncodingError::CStringError)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_paths_preserve_urls_and_reject_nuls() {
        let url = "file:clip-雪.mp4";
        assert_eq!(
            video_path(Path::new(url)).unwrap().to_bytes(),
            url.as_bytes()
        );
        assert!(matches!(
            video_path(Path::new("clip\0.mp4")),
            Err(RenderEncodingError::CStringError(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn relative_non_utf8_video_paths_are_local_files() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

        let path = Path::new(OsStr::from_bytes(b"file:clip-\xff.mp4"));
        assert_eq!(
            video_path(path).unwrap().to_bytes(),
            b"./file:clip-\xff.mp4"
        );
    }

    #[cfg(unix)]
    #[test]
    fn unknown_format_reports_the_original_output_name() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

        let path = Path::new(OsStr::from_bytes(b"clip-\x80.unknown"));
        let options = crate::EncoderOptions::default();
        let error = crate::VideoEncoderInfo::for_output(path, (40, 20, 10), &options)
            .err()
            .unwrap();
        assert!(matches!(error, RenderEncodingError::UnknownExtension(_)));
        assert!(error.to_string().contains(r"clip-\x80.unknown"));
    }

    #[cfg(windows)]
    #[test]
    fn video_paths_reject_unpaired_surrogates() {
        use std::{ffi::OsString, os::windows::ffi::OsStringExt};

        let path = OsString::from_wide(&[0xd800]);
        assert!(matches!(
            video_path(Path::new(&path)),
            Err(RenderEncodingError::CantOpenFile(_))
        ));
    }
}
