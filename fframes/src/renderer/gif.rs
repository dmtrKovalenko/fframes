//! Short, silent animations. GIF has one palette and one encoder for the whole render.
use std::{io, ops::Range, path::Path, sync::Arc};

use crate::ffmpeg_sys_fframes::{av_opt_set_int, av_write_trailer, avio_closep};
use crate::{AbortSignal, FFramesContext, Frame, SvgrImages, Video, VideoDecodersWorker, usvgr};

use super::{
    AVPixelFormat, Encoder, EncoderFrameRenderer, EncoderInput, EncoderOptions, EncoderOutput,
    FFramesLogger, FFramesRenderBackend, FFramesRendererError, FFramesRendererResult,
    RenderEncodingResult, RenderOptions, concatenator::AvPacketAutoFree, render_frame_guarded,
};

/// Maximum duration of a GIF selection, in seconds.
pub const GIF_MAX_SECONDS: usize = 10;
/// Maximum sampling rate for GIF export, in frames per second.
pub const GIF_MAX_FPS: usize = 30;

struct Timing {
    fps: u64,
    frames: u64,
    last_delay: u64,
}

impl Timing {
    fn new(length: usize, source_fps: usize) -> FFramesRendererResult<Self> {
        // The source rate was validated by RenderOptions::fps. Keep frame-based
        // durations and scene boundaries on that clock, including at an overridden rate.
        let (length, source_fps) = (length as u64, source_fps as u64);
        if length > source_fps * GIF_MAX_SECONDS as u64 {
            return Err(FFramesRendererError::Custom(format!(
                "GIF output is limited to {GIF_MAX_SECONDS} seconds. Selected {length} frames at {source_fps} FPS. Choose a shorter range."
            )));
        }

        // Match libav's rescaling of packet timestamps into GIF centiseconds.
        // The muxer infers each delay from the next timestamp except for the last.
        let ticks = |n, rate| (n * 100 + rate / 2) / rate;
        let end = ticks(length, source_fps).max(2);
        let fps = source_fps.min(GIF_MAX_FPS as u64);
        let mut frames = (length * fps).div_ceil(source_fps);
        // Many players replace a 0 or 1 cs delay with 10 cs. Hold the previous
        // picture through such a short tail instead. A single picture gets at least 2 cs.
        if frames > 1 && end - ticks(frames - 1, fps) < 2 {
            frames -= 1;
        }
        Ok(Self {
            fps,
            frames,
            last_delay: end - ticks(frames - 1, fps),
        })
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render<'a, V: Video>(
    output: &Path,
    video: &'a V,
    backend: &impl FFramesRenderBackend,
    logger: &Arc<dyn FFramesLogger>,
    options: &usvgr::Options,
    fonts: &usvgr::fontdb::Database,
    ctx: &FFramesContext<'a, '_>,
    range: Range<usize>,
) -> FFramesRendererResult<()> {
    let source_fps = ctx.time_base.fps;
    let timing = Timing::new(range.len(), source_fps)?;
    let size = &ctx.current_video_size;
    let valid = 1..=usize::from(u16::MAX);
    if !valid.contains(&size.width) || !valid.contains(&size.height) {
        return Err(FFramesRendererError::Custom(
            "GIF width and height must be between 1 and 65535 pixels".into(),
        ));
    }

    // Never pass a user-supplied path to avio_open, which truncates on open.
    // Publish beside the destination only after a successful trailer and close.
    let exists = || {
        FFramesRendererError::Custom(format!(
            "{} already exists. Choose a new filename for the GIF.",
            output.display()
        ))
    };
    match output.symlink_metadata() {
        Ok(_) => return Err(exists()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let destination = std::path::absolute(output)?;
    let mut builder = tempfile::Builder::new();
    builder.suffix(".gif");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // The final GIF keeps this file's permissions. Match ordinary FFmpeg
        // output and let the OS apply the caller's umask at creation time.
        builder.permissions(std::fs::Permissions::from_mode(0o666));
    }
    let file = builder
        .tempfile_in(
            destination
                .parent()
                .ok_or(FFramesRendererError::InvalidOutput)?,
        )?
        .into_temp_path();

    let encode_error = |err| FFramesRendererError::from_chunk(0, err);
    let render_options = RenderOptions {
        video_encoder_options: EncoderOptions {
            pixel_format: AVPixelFormat::AV_PIX_FMT_RGB8,
            ..Default::default()
        },
        ..Default::default()
    };
    let input = EncoderInput::for_options(&render_options.video_encoder_options);
    let encoder = unsafe {
        Encoder::new_with_input(
            EncoderOutput::Final { with_audio: false },
            size.width as i32,
            size.height as i32,
            timing.fps as i32,
            &file,
            &render_options,
            &input,
            logger,
        )
    }
    .map_err(encode_error)?;
    let mut renderer =
        backend.encoder_frame_renderer(&input, size.width as u32, size.height as u32)?;
    let images = SvgrImages::new(backend.svgr_rasterizer());
    let mut cache = usvgr::Cache::default();
    let decoders = VideoDecodersWorker::default();
    let mut packet = AvPacketAutoFree::new();

    // A single ordered stream keeps a slow first frame from queuing the whole
    // animation in the segment writer. Reuse the backend's surfaces and caches.
    logger.init_frames_rendering(timing.frames as usize)?;
    for i in 0..timing.frames {
        if ctx.abort_signal.is_some_and(AbortSignal::is_aborted) {
            return Err(FFramesRendererError::Aborted);
        }
        let index = range.start + (i * source_fps as u64 / timing.fps) as usize;
        let frame =
            Frame::__internal_make_for_renderer(index, index, source_fps, None, decoders.clone());
        let pixels = images.enter_frame(options, fonts, || {
            let svg = render_frame_guarded(video, frame, ctx)?;
            let tree = svg.into_svg_tree(options, &mut cache, fonts)?;
            renderer.render_tree(&tree, V::BACKGROUND_COLOR)
        })?;
        unsafe { encoder.send_video_frame(&pixels, i as i64, packet.get()) }
            .map_err(encode_error)?;
        logger.log_frame(i as usize, 0);
    }
    finish(encoder, timing.last_delay).map_err(encode_error)?;
    if ctx.abort_signal.is_some_and(AbortSignal::is_aborted) {
        return Err(FFramesRendererError::Aborted);
    }
    file.persist_noclobber(destination).map_err(|err| {
        if err.error.kind() == io::ErrorKind::AlreadyExists {
            exists()
        } else {
            err.error.into()
        }
    })?;
    logger.success(output, None);
    Ok(())
}

fn finish(mut encoder: Encoder, last_delay: u64) -> RenderEncodingResult<()> {
    unsafe {
        encoder.flush_stream(&encoder.video_stream)?;
        let oc = encoder.oc;
        crate::ffmpeg_loggable_action!(av_opt_set_int(
            (*oc).priv_data,
            c"final_delay".as_ptr(),
            last_delay as i64,
            0
        ));
        // The GIF muxer buffers the last picture until the trailer. Surface any
        // write errors here. Even a failed trailer consumes the muxer state.
        encoder.header_written = false;
        crate::ffmpeg_loggable_action!(av_write_trailer(oc));
        crate::ffmpeg_loggable_action!(avio_closep(&raw mut (*oc).pb));
    }
    Ok(())
}
