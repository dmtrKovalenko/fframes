//! The parent folder ignores nested files, even when their names would fail validation.
//!
//! ```
//! use fframes::{MediaProvider, StaticMediaProvider, include_media_dir};
//!
//! include_media_dir!(struct Media, "media-dir-macro/tests/media");
//! let media = Media::prepare().unwrap();
//! assert_eq!(media.get_all_subtitle_data().len(), 2);
//! assert!(std::ptr::eq(&media._2_東京_vtt, media.resolve_subtitles("2-東京.VTT").unwrap()));
//! assert!(std::ptr::eq(&media.type_vtt, media.resolve_subtitles("Type.vtt").unwrap()));
//! ```
//!
//! ```compile_fail
//! fframes::include_media_dir!(struct Media, "media-dir-macro/tests/media/collision");
//! ```
//!
//! ```compile_fail
//! fframes::include_media_dir!(struct Media, "media-dir-macro/tests/media/invalid");
//! ```
