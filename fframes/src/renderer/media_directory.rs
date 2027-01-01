use super::renderer_error::FFramesRendererResult;
use crate::{
    DynamicMediaProvider, RawFontData,
    media::{CaptionError, DirectoryAudio, Subtitles, VideoMedia},
};
use rayon::prelude::*;
use serde::Serialize;
use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

/// An owned snapshot of a media directory used to prepare a media provider.
/// Subtitle JSON is parsed once during import and retained for preparation;
/// other media keeps its bytes or source path as required by its decoder.
pub struct MediaDirectory(Vec<(PathBuf, DirectoryMedia)>);

enum DirectoryMedia {
    Audio(DirectoryAudio),
    Video(DirectoryAudio),
    Font,
    Image(Vec<u8>),
    Vtt(Vec<u8>),
    // Keep subtitle errors until preparation, matching the other media decoders.
    // These become user errors with the file path, as with ordinary subtitle loading.
    Subtitles(Result<Subtitles, String>),
    #[cfg(feature = "lottie")]
    Lottie(Vec<u8>),
}

/// What the directory importer accepted or skipped, before decoding.
#[derive(Debug, Default, Serialize)]
pub struct MediaImportReport {
    pub accepted: Vec<PathBuf>,
    pub skipped: Vec<SkippedMediaFile>,
}

#[derive(Debug, Serialize)]
pub struct SkippedMediaFile {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Debug, Clone, Copy)]
pub struct MediaProcessingOptions {
    /// Decode audio from video containers as well as standalone audio files.
    pub decode_video_audio: bool,
}

impl Default for MediaProcessingOptions {
    fn default() -> Self {
        Self {
            decode_video_audio: true,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl MediaDirectory {
    pub fn read_folder(folder_path: impl AsRef<Path>) -> FFramesRendererResult<MediaDirectory> {
        let (directory, report) = Self::read_folder_with_report(folder_path)?;
        for skipped in report.skipped {
            crate::log::warn!(
                "skipped media file {}: {}",
                skipped.path.display(),
                skipped.reason
            );
        }
        Ok(directory)
    }

    /// Import without printing, returning every accepted and skipped path. File names keep
    /// their original case; only extension matching is case insensitive. I/O errors fail.
    pub fn read_folder_with_report(
        folder_path: impl AsRef<Path>,
    ) -> FFramesRendererResult<(Self, MediaImportReport)> {
        let mut files = fs::read_dir(folder_path)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?;
        files.sort();
        // Classify files, read byte-backed media, and parse subtitle JSON in parallel
        // while preserving sorted report order on collection.
        let entries = files
            .into_par_iter()
            .map(import_entry)
            .collect::<io::Result<Vec<_>>>()?;

        let mut folder_content = Vec::new();
        let mut report = MediaImportReport::default();
        for entry in entries {
            match entry {
                Ok((path, media)) => {
                    report.accepted.push(path.clone());
                    folder_content.push((path, media));
                }
                Err(skipped) => report.skipped.push(skipped),
            }
        }
        Ok((MediaDirectory(folder_content), report))
    }

    /// Decodes long audio into private temporary files to avoid keeping the
    /// whole recording on the heap. Providers borrow the read-only samples
    /// until the directory is dropped. If temporary storage is unavailable
    /// or the same entry is prepared again, decoding falls back to memory.
    pub fn process_media_source(&self) -> FFramesRendererResult<DynamicMediaProvider<'_>> {
        self.process_media_source_with_options(MediaProcessingOptions::default())
    }

    /// Prepare media, optionally skipping audio embedded in video containers.
    /// Explicit audio files are always decoded; subtitle metadata stays lazy.
    pub fn process_media_source_with_options(
        &self,
        options: MediaProcessingOptions,
    ) -> FFramesRendererResult<DynamicMediaProvider<'_>> {
        self.0
            .par_iter()
            .try_fold(
                DynamicMediaProvider::default,
                |mut provider, (path, media)| {
                    decode_into(&mut provider, path, media, options)?;
                    Ok(provider)
                },
            )
            .try_reduce(DynamicMediaProvider::default, |mut left, right| {
                left.audio.extend(right.audio);
                left.images.extend(right.images);
                left.subtitles.extend(right.subtitles);
                left.videos.extend(right.videos);
                left.fontdata.extend(right.fontdata);
                #[cfg(feature = "lottie")]
                left.lottie.extend(right.lottie);
                Ok(left)
            })
    }
}

fn import_entry(path: PathBuf) -> io::Result<Result<(PathBuf, DirectoryMedia), SkippedMediaFile>> {
    if !path.is_file() {
        return Ok(Err(SkippedMediaFile {
            path,
            reason: "not a file (directory import is not recursive)".to_owned(),
        }));
    }

    let extension = path
        .extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase);

    // Audio, video, and fonts are decoded or read by path during preparation, avoiding
    // unused byte buffers on commands that only inspect the directory.
    let media = match extension.as_deref() {
        Some("mp3" | "wav" | "flac" | "aac" | "pcm" | "ogg" | "mp2" | "m4a") => {
            DirectoryMedia::Audio(DirectoryAudio::default())
        }
        Some("mp4" | "webm" | "mkv" | "avi" | "mov" | "mxf" | "flv" | "wmv" | "m4v") => {
            DirectoryMedia::Video(DirectoryAudio::default())
        }
        Some("ttf" | "ttc" | "otf" | "otc") => DirectoryMedia::Font,
        Some("jpg" | "jpeg" | "png") => DirectoryMedia::Image(fs::read(&path)?),
        Some("vtt") => DirectoryMedia::Vtt(fs::read(&path)?),
        Some("json") => {
            let bytes = fs::read(&path)?;
            match parse_subtitle_json_document(&path, &bytes) {
                Some(subtitles) => DirectoryMedia::Subtitles(subtitles),
                None => {
                    #[cfg(feature = "lottie")]
                    {
                        DirectoryMedia::Lottie(bytes)
                    }
                    #[cfg(not(feature = "lottie"))]
                    {
                        return Ok(Err(SkippedMediaFile {
                            path,
                            reason: "JSON is not recognized as subtitles; animations require the lottie feature".to_owned(),
                        }));
                    }
                }
            }
        }
        _ => {
            return Ok(Err(SkippedMediaFile {
                path,
                reason: "unsupported media extension".to_owned(),
            }));
        }
    };

    Ok(Ok((path, media)))
}

fn decode_into<'a>(
    provider: &mut DynamicMediaProvider<'a>,
    path: &'a PathBuf,
    media: &'a DirectoryMedia,
    options: MediaProcessingOptions,
) -> FFramesRendererResult<()> {
    let Some(filename) = path.file_name().and_then(OsStr::to_str) else {
        return Ok(());
    };

    match media {
        DirectoryMedia::Subtitles(subtitles) => {
            let subtitles = subtitles
                .as_ref()
                .map_err(|error| {
                    crate::error::FFramesError::UserError(format!("{}: {error}", path.display()))
                })?
                .clone();
            provider.subtitles.insert(filename.to_owned(), subtitles);
        }
        DirectoryMedia::Audio(storage) => {
            let audio_data = storage.decode(path)?;
            provider
                .audio
                .insert(filename.to_owned(), crate::AudioData::Preloaded(audio_data));
        }
        DirectoryMedia::Vtt(bytes) => {
            let subtitles = parse_subtitles(path, bytes)?;
            provider.subtitles.insert(filename.to_owned(), subtitles);
        }
        #[cfg(feature = "lottie")]
        DirectoryMedia::Lottie(bytes) => {
            let lottie = crate::Lottie::parse(bytes).map_err(crate::error::FFramesError::from)?;
            provider.lottie.insert(filename.to_owned(), lottie);
        }
        DirectoryMedia::Font => {
            provider.fontdata.push(RawFontData {
                file_name: filename.to_owned(),
                data: super::renderer_font_source::font_file_data(path)?,
            });
        }
        DirectoryMedia::Image(bytes) => {
            let image = crate::media::ImageData::new_from_bytes(filename, bytes)?;
            provider.images.insert(filename.to_owned(), image);
        }
        DirectoryMedia::Video(storage) => {
            provider.videos.insert(
                filename.to_owned(),
                VideoMedia {
                    path: path.to_owned(),
                    metadata: None,
                },
            );
            if options.decode_video_audio
                && let Ok(audio_data) = storage.decode(path)
            {
                provider
                    .audio
                    .insert(filename.to_owned(), crate::AudioData::Preloaded(audio_data));
            }
        }
    }

    Ok(())
}

fn parse_subtitle_json_document(path: &Path, bytes: &[u8]) -> Option<Result<Subtitles, String>> {
    let named = path
        .file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| {
            let lower = name.to_ascii_lowercase();
            lower == "subtitles.json"
                || lower == "captions.json"
                || lower.ends_with(".subtitles.json")
                || lower.ends_with(".captions.json")
        });
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => return named.then(|| Err(error.to_string())),
    };
    // Explicit subtitle names have always used the content-detecting parser,
    // including a WebVTT document saved with a .json suffix.
    if named
        && text
            .trim_start()
            .trim_start_matches('\u{feff}')
            .trim_start()
            .starts_with("WEBVTT")
    {
        return Some(Subtitles::parse(text).map_err(|error| error.to_string()));
    }
    match Subtitles::parse_json_document(text) {
        Ok(Some(subtitles)) => Some(Ok(subtitles)),
        Ok(None) => named.then(|| {
            Err("expected a JSON object with a cues array for named subtitle media".into())
        }),
        Err(CaptionError::Json(error)) if error.is_syntax() || error.is_eof() => {
            named.then(|| Err(CaptionError::Json(error).to_string()))
        }
        // Shape and timing errors mean a cues array was recognized. Keep these
        // in the subtitle path instead of accidentally treating them as Lottie.
        Err(error) => Some(Err(error.to_string())),
    }
}

fn parse_subtitles(path: &Path, bytes: &[u8]) -> FFramesRendererResult<Subtitles> {
    let text = std::str::from_utf8(bytes).map_err(|error| {
        crate::error::FFramesError::UserError(format!("{}: {error}", path.display()))
    })?;
    Subtitles::parse(text).map_err(|error| {
        crate::error::FFramesError::UserError(format!("{}: {error}", path.display())).into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MediaProvider;

    #[test]
    fn long_audio_keeps_its_samples_after_replacement_and_provider_clone() {
        use std::{borrow::Cow, process::Command};

        use crate::{AudioData, media::PreloadedAudioData};

        let dir = std::env::temp_dir().join(format!("fframes-audio-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let generate = |path: &Path, args: &[&[&str]]| {
            let output = Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-y"])
                .args(args.iter().copied().flatten())
                .arg(path)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };

        // The second MP3's header interrupts decoding in the middle of the
        // file. Keep the same prefix as the ordinary decoder, including trims.
        let path = dir.join("clicks.mp3");
        generate(
            &path,
            &[
                &["-f", "lavfi", "-i"],
                &[r"aevalsrc=eq(mod(n\,131)\,0)*0.25|eq(mod(n\,137)\,0)*-0.5:s=48000:d=31.125"],
                &["-c:a", "libmp3lame", "-b:a", "128k"],
            ],
        );
        let bytes = fs::read(&path).unwrap();
        fs::write(&path, bytes.repeat(2)).unwrap();
        let clicks = PreloadedAudioData::decode_raw_file_stereo(None, &path).unwrap();
        assert!(clicks.samples.len() < 40 * 48_000);
        assert!(clicks.is_stereo());

        // Leading silence alone crosses the threshold before the first click.
        let video = dir.join("late.mov");
        generate(
            &video,
            &[
                &["-f", "lavfi", "-i", "color=size=16x16:r=2:d=26"],
                &["-itsoffset", "25", "-f", "lavfi", "-i"],
                &[r"aevalsrc=eq(mod(n\,113)\,0)*0.2:s=48000:d=1"],
                &["-c:v", "libx264", "-c:a", "pcm_s16le"],
            ],
        );
        let late = PreloadedAudioData::decode_raw_file_stereo(None, &video).unwrap();
        assert_eq!(
            late.samples.iter().position(|&sample| sample != 0.),
            Some(25 * 48_000)
        );
        assert!(!late.is_stereo());

        let directory = MediaDirectory::read_folder(&dir).unwrap();
        let first = directory.process_media_source().unwrap();
        let clone = first.clone();

        // A fresh preparation must see the new mono file, while both earlier
        // providers retain their original samples even after removal.
        generate(
            &path,
            &[
                &["-f", "lavfi", "-i", "anullsrc=r=8000:cl=mono:d=1"],
                &["-c:a", "libmp3lame"],
            ],
        );
        let next = directory
            .process_media_source_with_options(MediaProcessingOptions {
                decode_video_audio: false,
            })
            .unwrap();
        assert_eq!(next.audio["clicks.mp3"].sample_rate(), 8_000);
        assert!(next.resolve_video("late.mov").is_some());
        assert!(next.resolve_audio("late.mov").is_none());
        fs::remove_dir_all(dir).unwrap();
        assert!(directory.process_media_source().is_err());

        for provider in [&first, &clone] {
            assert_eq!(provider.get_all_audio_data().len(), 2);
            for (name, expected) in [("clicks.mp3", &clicks), ("late.mov", &late)] {
                let AudioData::Preloaded(data) = &provider.audio[name] else {
                    panic!("directory audio must still provide direct sample access");
                };
                assert!(matches!(data.samples, Cow::Borrowed(_)));
                assert!(matches!(data.right, None | Some(Cow::Borrowed(_))));
                assert_eq!(data.sample_rate, expected.sample_rate);
                assert_eq!(data.is_stereo(), expected.is_stereo());
                let (left, right) = data.channels();
                let (expected_left, expected_right) = expected.channels();
                assert_eq!(left.len(), expected_left.len());
                assert_eq!(right.len(), expected_right.len());
                let mismatch = left
                    .iter()
                    .chain(right)
                    .zip(expected_left.iter().chain(expected_right))
                    .position(|(a, b)| a.to_bits() != b.to_bits());
                assert_eq!(mismatch, None, "first mismatched sample in {name}");
                let audio = provider.resolve_audio(name).unwrap();
                assert_eq!(audio.duration_in_samples(), expected.samples.len());
            }
        }
    }

    #[test]
    fn imports_and_decodes_mixed_media_in_deterministic_order() {
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../examples/tiktok/media/files"
        );
        let (directory, report) = MediaDirectory::read_folder_with_report(dir).unwrap();
        let accepted: Vec<_> = report
            .accepted
            .iter()
            .map(|p| p.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(
            accepted,
            vec![
                "DMSans-Regular.ttf",
                "JetBrainsMono-Regular.ttf",
                "goose2.png",
                "thought.mp3",
                "thought.vtt",
            ]
        );
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(report.skipped[0].path.file_name().unwrap(), "test");
        assert_eq!(report.skipped[0].reason, "unsupported media extension");

        let provider = directory.process_media_source().unwrap();
        assert!(provider.resolve_image("goose2.png").is_some());
        assert!(provider.resolve_audio("thought.mp3").is_some());
        assert!(provider.resolve_subtitles("thought.vtt").is_some());
        let font_names: Vec<_> = provider
            .fontdata
            .iter()
            .map(|f| f.file_name.as_str())
            .collect();
        assert_eq!(
            font_names,
            vec!["DMSans-Regular.ttf", "JetBrainsMono-Regular.ttf"]
        );
    }

    #[test]
    fn mxf_files_are_imported_as_video() {
        let dir = std::env::temp_dir().join(format!("fframes-mxf-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Camera.MXF"), b"").unwrap();
        let directory = MediaDirectory::read_folder(&dir).unwrap();
        let provider = directory.process_media_source().unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(provider.resolve_video("Camera.MXF").is_some());
    }

    #[test]
    fn lottie_json_respects_feature_gate() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/lottie/media");
        let (directory, report) = MediaDirectory::read_folder_with_report(dir).unwrap();
        let provider = directory.process_media_source().unwrap();

        #[cfg(feature = "lottie")]
        {
            assert!(report.skipped.is_empty());
            assert_eq!(provider.lottie.len(), 16);
            assert!(provider.resolve_lottie("tiger.json").is_some());
        }
        #[cfg(not(feature = "lottie"))]
        {
            assert_eq!(report.skipped.len(), 16);
            assert!(report.skipped.iter().all(|s| {
                s.reason
                    == "JSON is not recognized as subtitles; animations require the lottie feature"
            }));
            assert_eq!(provider.fontdata.len(), 4);
        }
    }
}
