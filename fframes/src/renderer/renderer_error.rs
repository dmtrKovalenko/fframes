use crate::media::ffmpeg_sys_fframes::AVPixelFormat;
use colored::Colorize;
use std::{error::Error, fmt, path::PathBuf, str::Utf8Error, sync::PoisonError};

/// Thread or Chunk level error which can happen during parallelized rendering
pub enum RenderEncodingError {
    Aborted,
    MissingVideoStreamInFile(PathBuf),
    CantOpenFile(PathBuf),
    /// The file can not be created or opened for writing. Contains the reason libav gives.
    CantCreateFile(PathBuf, String),
    /// The check before the first frame found that the output file can not be written
    /// as requested.
    OutputNotUsable(Box<OutputProblem>),
    CantAllocate(String),
    CantWriteFrame(String),
    /// The encoder (`avcodec_send_frame`) rejected the frame. Contains the ffmpeg
    /// error description along with optional context about which frame failed.
    CantEncodeFrame {
        error: String,
        pts: Option<i64>,
    },
    UnknownExtension(PathBuf),
    FFmpegError(i32, String),
    InvalidPixFmt(AVPixelFormat),
    Internal(String),
    CannotLocateCodec,
    InvalidArgument(String),
    CoreError(crate::error::FFramesError),
    RenderError,
    CStringError(std::ffi::NulError),
    Utf8Error(Utf8Error),
    /// `Video::render_frame` panicked.
    FramePanicked(super::FramePanic),
}

impl fmt::Display for RenderEncodingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}",
            match self {
                Self::Aborted => "Aborted by the user".to_owned(),
                Self::MissingVideoStreamInFile(file) =>
                    format!("Missing video stream in file {}", file.to_string_lossy().as_ref().cyan()),
                Self::CantOpenFile(file) => format!("Can not open file {}", file.to_string_lossy().as_ref().cyan()),
                Self::CantCreateFile(file, reason) => format!(
                    "Can not create file {}: {reason}",
                    file.to_string_lossy().as_ref().cyan()
                ),
                Self::OutputNotUsable(problem) => problem.to_string(),
                Self::UnknownExtension(file) => format!(
                    "Can not deduce file format of output file {} from extension.",
                    file.to_string_lossy().as_ref().cyan().bold()
                ),
                Self::CantAllocate(what) => format!("Can not allocate {what}"),
                Self::FFmpegError(code, description) =>
                    format!("libav error {code}: {description}"),
                Self::CantWriteFrame(error) =>
                    format!("Can not write frame: {}", error.cyan()),
                Self::CantEncodeFrame { error, pts } => match pts {
                    Some(pts) => format!(
                        "Encoder rejected frame at PTS {}: {}",
                        pts.to_string().cyan(),
                        error.cyan()
                    ),
                    None => format!("Encoder rejected frame: {}", error.cyan()),
                },
                Self::Internal(message) => message.to_owned(),
                Self::CannotLocateCodec => "Couldn't locate audio or video codec neither from render_options nor from the output file extension. Make sure that extension is a valid video file and you have installed appropriate codecs for this specific container. E.g. in order to output the .webm extension you should have vp9 and opus codecs installed".to_owned(),
                Self::InvalidArgument(argument) => format!("Argument {argument} that was provided is not valid or not supported for the current codec."),
                Self::InvalidPixFmt(pix_fmt) => format!("Pixel format `{pix_fmt:?}` is not supported for current codec"),
                Self::CoreError(err) => format!("{err:?}"),
                Self::CStringError(err) => format!("Failed to convert string to c string: {err:?}"),
                Self::RenderError => "Rendering pipeline failed.".to_owned(),
                Self::Utf8Error(err) => format!("Failed to convert bytes to utf8 string: {err:?}"),
                Self::FramePanicked(panic) => panic.to_string(),
            }
        )
    }
}

impl fmt::Debug for RenderEncodingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

pub type RenderEncodingResult<T> = Result<T, RenderEncodingError>;

/// Why an output file can not be written, with what it was going to be written with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputProblem {
    /// The file the render was asked to write.
    pub output: PathBuf,
    /// What failed, with the reason libav gives.
    pub problem: String,
    /// The libav name of the container (`mp4`, `webm`, `matroska`), `unknown` when the
    /// extension names none.
    pub container: String,
    /// The libav name of the video encoder, e.g. `libx264`.
    pub video_encoder: String,
    /// The pixel format the video encoder is opened with, e.g. `yuv420p`.
    pub pixel_format: String,
    /// The libav name of the audio encoder, `None` when the container has none.
    pub audio_encoder: Option<String>,
}

impl fmt::Display for OutputProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Can not write {}: {}\nContainer: {}, video encoder: {} ({}), audio encoder: {}",
            self.output.to_string_lossy().as_ref().cyan(),
            self.problem,
            self.container,
            self.video_encoder,
            self.pixel_format,
            self.audio_encoder.as_deref().unwrap_or("none"),
        )
    }
}

pub enum FFramesRendererError {
    RenderChunkError(usize, RenderEncodingError),
    ConcatChunkError(RenderEncodingError),
    /// The output file can not be written as requested. Found before the first frame is
    /// rendered.
    OutputError(RenderEncodingError),
    IOError(std::io::Error),
    MissingRequiredMedia(String),
    ImageError((String, image::ImageError)),
    ConcurrencyError,
    Internal(String),
    InvalidOutput,
    Utf8Error(Utf8Error),
    Aborted,
    // specific for fframes_skia_render_backend
    Skia(String),

    MediaError(crate::media::FFramesMediaError),
    CoreError(crate::error::FFramesError),

    /// Any custom rendering backend implementation-specific error
    Custom(String),

    /// `Video::render_frame` panicked. Carries the frame, second and scene it happened in.
    FramePanicked(super::FramePanic),
}

impl FFramesRendererError {
    /// Lifts errors that are about a specific frame out of the chunk that rendered it.
    pub fn from_chunk(chunk: usize, error: RenderEncodingError) -> Self {
        match error {
            RenderEncodingError::Aborted => Self::Aborted,
            RenderEncodingError::FramePanicked(panic) => Self::FramePanicked(panic),
            error => Self::RenderChunkError(chunk, error),
        }
    }
}

impl Error for FFramesRendererError {}

impl fmt::Display for FFramesRendererError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl fmt::Debug for FFramesRendererError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "\n{header}\n{error}",
            header = "Failure".red().bold(),
            error = match self {
                Self::RenderChunkError(chunk, error) => format!(
                    "Rendering chunk {chunk} failed.\nReason: {error}",
                    chunk = chunk.to_string().cyan().bold()
                ),
                Self::ConcatChunkError(error)=>  format!(
                    "Concatenation of rendered video chunks failed.\nReason: {error}",
                ),
                Self::OutputError(error) => error.to_string(),
                Self::IOError(err) => format!("{}\n{err}", "FS error:".bold()),
                Self::MissingRequiredMedia(required_media) => format!(
                    "Missing required media {}. Verify that you provided correct media_dir.",
                    required_media.magenta().bold()
                ),
                Self::CoreError(err) => format!("{err:?}"),
                Self::ImageError((file, err)) =>
                    format!("Can not decode image {file}. Error {err:?}"),
                Self::ConcurrencyError => "Something not correct happened while trying concurrently access one of the resources".to_owned(),
                Self::Internal(err) | Self::Custom(err) => err.to_owned(),
                Self::InvalidOutput => "Invalid output file. Path does not exist or does not the valid file".to_owned(),
                Self::Utf8Error(err) => format!("Failed to convert bytes to utf8 string: {err:?}"),
                Self::MediaError(err) => format!("Media processing error: {err:?}"),
                Self::Skia(err) => format!("Skia error: {err}"),
                Self::Aborted => "Aborted by the user".to_owned(),
                Self::FramePanicked(panic) => panic.to_string(),
            }
        )
    }
}

pub type FFramesRendererResult<T> = Result<T, FFramesRendererError>;

impl From<std::io::Error> for FFramesRendererError {
    fn from(io_error: std::io::Error) -> Self {
        Self::IOError(io_error)
    }
}

impl<T> From<PoisonError<T>> for FFramesRendererError {
    fn from(_: PoisonError<T>) -> Self {
        Self::ConcurrencyError
    }
}

// Duplicate implementation here because it is completely valid scenario to have core error during rendering/encoding phase and the preparation phase as well.
impl From<crate::error::FFramesError> for RenderEncodingError {
    fn from(err: crate::error::FFramesError) -> Self {
        Self::CoreError(err)
    }
}

impl From<crate::error::FFramesError> for FFramesRendererError {
    fn from(err: crate::error::FFramesError) -> Self {
        Self::CoreError(err)
    }
}

impl From<Utf8Error> for FFramesRendererError {
    fn from(err: Utf8Error) -> Self {
        Self::Utf8Error(err)
    }
}

impl From<crate::media::FFramesMediaError> for FFramesRendererError {
    fn from(err: crate::media::FFramesMediaError) -> Self {
        Self::MediaError(err)
    }
}

impl From<super::FramePanic> for FFramesRendererError {
    fn from(panic: super::FramePanic) -> Self {
        Self::FramePanicked(panic)
    }
}

impl From<super::FramePanic> for RenderEncodingError {
    fn from(panic: super::FramePanic) -> Self {
        Self::FramePanicked(panic)
    }
}
