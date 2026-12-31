mod cache;
mod parser;
use crate::cache::{IncludePath, MediaCache};
use crate::parser::IncludeMediaDirInput;
use proc_macro::TokenStream;
use proc_macro2::{Literal, Span};
use quote::{ToTokens, quote};
use std::{
    collections::HashMap,
    error::Error,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};
use syn::{Ident, parse_macro_input};

/// Embed the contents of a directory in your crate.
///
/// ```ignore
/// include_media_dir!(pub struct Media, "examples/my-video/media");
/// // Keep both channels of stereo audio files (twice the embedded size):
/// include_media_dir!(pub struct Media, "examples/my-video/media", stereo);
/// ```
///
/// Each file directly in the directory gets a field. For example, `Title-Card.png`
/// becomes `title_card_png`. Rename files that produce the same field or an invalid
/// Rust identifier. Lookups by name still use the original filename.
///
/// Fonts are embedded as they are. Images and audio are decoded at compile time.
/// Subtitles are parsed once when preparing media.
/// A file is decoded once: the pixels and samples are kept in the build directory
/// (`OUT_DIR`, or the directory rustc writes the crate to) and embedded with
/// `include_bytes!`, so a rebuild decodes only the files that changed.
/// Audio is mixed down to mono unless the
/// `stereo` option is given; mono files stay mono either way.
/// Subtitles can be `WebVTT` or JSON cues; both use the same owned subtitle type.
#[proc_macro]
pub fn include_media_dir(input: TokenStream) -> TokenStream {
    let fframes_crate_ident = resolve_fframes_crate_ident();

    let IncludeMediaDirInput {
        visibility,
        ident,
        path,
        path_span,
        stereo,
    } = parse_macro_input!(input as parser::IncludeMediaDirInput);

    let media_files = match read_media_files_dir(&path, stereo) {
        Ok(files) => files,
        Err(message) => {
            return syn::Error::new(path_span, message)
                .into_compile_error()
                .into();
        }
    };
    let fields = media_files
        .iter()
        .map(|field| MediaFile::to_type_tokens(field, &fframes_crate_ident));

    let ident_name = ident.to_string();
    let cache = MediaCache::locate(&identifier_stem(&ident_name), &(&path, &ident_name, stereo));
    let prepared = prepare_media_files(&media_files, cache.as_ref());
    if let Some(cache) = &cache {
        cache.prune();
    }

    let instantiate_fields = media_files
        .iter()
        .zip(&prepared)
        .map(|(field, prepared)| field.to_instantiate_tokens(prepared, &fframes_crate_ident))
        .collect::<Vec<_>>();

    let audio_handle_tokens = media_files
        .iter()
        .filter_map(|file| {
            file.to_manual_selection_match_variant(MediaVariant::Audio, &fframes_crate_ident)
        })
        .collect::<Vec<_>>();
    let images_handle_tokens = media_files
        .iter()
        .filter_map(|file| {
            file.to_manual_selection_match_variant(MediaVariant::Image, &fframes_crate_ident)
        })
        .collect::<Vec<_>>();
    let subtitles_handle_tokens = media_files
        .iter()
        .filter_map(|file| {
            file.to_manual_selection_match_variant(MediaVariant::Subtitles, &fframes_crate_ident)
        })
        .collect::<Vec<_>>();
    // The method and the `Lottie` type exist only with the `lottie` feature.
    let resolve_lottie = cfg!(feature = "lottie").then(|| {
        let lottie_handle_tokens = media_files.iter().filter_map(|file| {
            file.to_manual_selection_match_variant(MediaVariant::Lottie, &fframes_crate_ident)
        });
        let lottie_identifiers = media_files
            .iter()
            .filter(|file| file.variant == MediaVariant::Lottie)
            .map(
                |MediaFile {
                     ident, filename, ..
                 }| quote! { (&self.#ident, #filename) },
            );
        quote! {
            fn get_all_lottie_data(&self) -> Vec<(&#fframes_crate_ident::Lottie, &str)> {
                vec![#(#lottie_identifiers),*]
            }

            fn resolve_lottie(&self, name: &str) -> Option<&#fframes_crate_ident::Lottie> {
                match name {
                    #(#lottie_handle_tokens)*
                    _ => None
                }
            }
        }
    });
    let subtitle_identifiers = media_files
        .iter()
        .filter(|file| file.variant == MediaVariant::Subtitles)
        .map(
            |MediaFile {
                 ident, filename, ..
             }| quote! { (&self.#ident, #filename) },
        );

    // These are the values we give to the renderer/editor to access all of the media dynamically.
    let populate_fonts_expressions = media_files
        .iter()
        .filter_map(
            |MediaFile {
                 variant,
                 ident,
                 filename,
                 ..
             }| {
                matches!(variant, MediaVariant::Font).then_some(quote! {
                    font_source.add_font(String::from(#filename), std::sync::Arc::new(self.#ident));
                })
            },
        )
        .collect::<Vec<_>>();
    let populate_images_expressions = media_files
        .iter()
        .filter_map(|MediaFile { variant, ident, filename, .. }| {
            matches!(variant, MediaVariant::Image).then_some(quote! {
                image_data.insert(String::from(#filename), std::sync::Arc::clone(&self.#ident.href()));
            })
        })
        .collect::<Vec<_>>();

    // Cargo rebuilds a crate when a file it pulled in with `include_bytes!` changes. Fonts are
    // embedded that way; images, audio and subtitles are decoded here instead, so they are
    // registered in a dead function. A `const` would keep the bytes in the crate metadata
    // (about 4x the file size in the .rlib); a function body only costs reading the file.
    let dependency_paths = media_files
        .iter()
        .filter(|file| !matches!(file.variant, MediaVariant::Font))
        .filter_map(|file| Some(file.path.canonicalize().ok()?.to_str()?.to_owned()))
        .collect::<Vec<_>>();
    let dependency_count = dependency_paths.len();
    let rebuild_triggers = quote! {
        const _: () = {
            #[allow(dead_code)]
            fn media_dependencies() -> [usize; #dependency_count] {
                [#(include_bytes!(#dependency_paths).len()),*]
            }
        };
    };

    // These are used mainly for editor and provides direct access to all the static media as
    // 'static borrow which significantly simplifies wasm code
    let mut audio_identifiers = Vec::new();
    let mut font_identifiers = Vec::new();
    let mut image_identifiers = Vec::new();

    for MediaFile {
        filename,
        ident,
        variant,
        ..
    } in &media_files
    {
        match variant {
            MediaVariant::Audio => {
                audio_identifiers.push(quote! { ( &self.#ident, #filename )});
            }
            MediaVariant::Image => {
                image_identifiers.push(quote! { ( &self.#ident, #filename )});
            }
            MediaVariant::Font => {
                font_identifiers.push(quote! { ( &self.#ident, #filename )});
            }
            MediaVariant::Subtitles | MediaVariant::Lottie => {}
        }
    }

    let doc = format!(
        "This struct is generated automatically from the flat content of the `{}` directory.\nEvery individual field represents a statically inlined media file from the folder ready to use with fframes.\nFile name encoding is the following: `file.mp3` -> `file_mp3`",
        path.display()
    );

    quote! {
        #rebuild_triggers

        // Forces the alignment of embedded bytes, see `Embedded::aligned_bytes_tokens`.

        #[repr(C)]
        struct FFramesForceAlignTo<Align, Bytes: ?Sized> {
            pub _align: [Align; 0],
            pub bytes: Bytes
        }

        #[derive(Debug)]
        #[doc = #doc]
        #visibility struct #ident {
            #(#fields)*
        }

        impl #ident {
            // we have this only to avoid the requirement of importing the trait
            pub fn new() -> #fframes_crate_ident::error::Result<Self> {
                Ok(Self {
                    #(#instantiate_fields)*
                })
            }
        }

        impl #fframes_crate_ident::StaticMediaProvider<'_> for #ident {
            fn prepare() -> #fframes_crate_ident::error::Result<Self> {
                Self::new()
            }
        }

        impl #fframes_crate_ident::MediaProvider<'_> for #ident {
            fn resolve_video(&self, _name: &str) -> Option<&#fframes_crate_ident::media::VideoMedia> {
                None
            }

            fn resolve_audio(&self, name: &str) -> Option<&#fframes_crate_ident::AudioData> {
                match name {
                    #(#audio_handle_tokens)*
                    _ => None
                }
            }

            fn resolve_image(&self, name: &str) -> Option<&#fframes_crate_ident::media::ImageData> {
                match name {
                    #(#images_handle_tokens)*
                    _ => None
                }
            }

            fn resolve_subtitles(&self, name: &str) -> Option<&#fframes_crate_ident::media::Subtitles> {
                match name {
                    #(#subtitles_handle_tokens)*
                    _ => None
                }
            }

            #resolve_lottie

            fn get_all_subtitle_data(&self) -> Vec<(&#fframes_crate_ident::media::Subtitles, &str)> {
                vec![#(#subtitle_identifiers),*]
            }

            fn populate_font_source(&self, font_source: &mut dyn #fframes_crate_ident::FontSource) {
               #(#populate_fonts_expressions);*
            }

            #[cfg(not(target_arch = "wasm32"))]
            fn populate_image_source(&self, image_data: &mut std::collections::HashMap<String, std::sync::Arc<#fframes_crate_ident::media::PreloadedImageData>>) {
               #(#populate_images_expressions);*
            }

            fn get_all_audio_data(&self) -> Vec<(&#fframes_crate_ident::AudioData, &str)> {
                vec![#(#audio_identifiers),*]
            }

            fn get_all_font_data(&self) -> Vec<(&[u8], &str)> {
                vec![#(#font_identifiers),*]
            }

            fn get_all_image_data(&self) -> Vec<(&#fframes_crate_ident::media::ImageData, &str)> {
                vec![#(#image_identifiers),*]
            }

        }
    }
    .into()
}

fn resolve_fframes_crate_ident() -> Ident {
    match proc_macro_crate::crate_name("fframes")
        .expect("fframes crate must be present in Cargo.toml")
    {
        proc_macro_crate::FoundCrate::Itself => Ident::new("crate", Span::call_site()),
        proc_macro_crate::FoundCrate::Name(name) => Ident::new(&name, Span::call_site()),
    }
}

#[derive(Debug, PartialEq)]
enum MediaVariant {
    Audio,
    Image,
    Font,
    Subtitles,
    Lottie,
}

impl MediaVariant {
    fn from_extension(file_name: &str, path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            // Decoded to samples at compile time (mono unless `stereo`), every format ffmpeg
            // reads works.
            "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" => Some(MediaVariant::Audio),
            "ttf" | "ttc" | "otf" | "otc" => Some(MediaVariant::Font),
            "jpeg" | "png" | "jpg" => Some(MediaVariant::Image),
            "vtt" => Some(MediaVariant::Subtitles),
            "json" if is_subtitle_json(file_name, path) => Some(MediaVariant::Subtitles),
            "json" if cfg!(feature = "lottie") => Some(MediaVariant::Lottie),
            "json" => panic!(
                "{}: JSON must contain subtitle cues, or enable the `lottie` feature of fframes to embed an animation.",
                path.display()
            ),
            _ if file_name.starts_with('.') => None,
            _ => panic!(
                "Can not parse the media file {}. File type is not supported, please remove all the unsupported files from the static media folder",
                path.display()
            ),
        }
    }
}

fn is_subtitle_json(file_name: &str, path: &Path) -> bool {
    let lower = file_name.to_ascii_lowercase();
    if matches!(lower.as_str(), "subtitles.json" | "captions.json")
        || lower.ends_with(".subtitles.json")
        || lower.ends_with(".captions.json")
    {
        return true;
    }
    std::fs::read_to_string(path).is_ok_and(|content| fframes_media::Subtitles::is_json(&content))
}

#[derive(Debug)]
struct MediaFile {
    path: PathBuf,
    filename: String,
    ident: syn::Ident,
    variant: MediaVariant,
    /// Audio only: keep the right channel of stereo files.
    stereo: bool,
}

/// Decoded bytes for the generated code.
#[derive(Debug)]
enum Embedded {
    /// A file of the cache, embedded with `include_bytes!`.
    File(IncludePath),
    /// Without a cache the bytes go into the token stream.
    Inline(Vec<u8>),
}

impl Embedded {
    fn file(cache: &MediaCache, name: &str) -> Self {
        Embedded::File(cache.include_path(name))
    }

    fn include_path_tokens(path: &IncludePath) -> proc_macro2::TokenStream {
        match path {
            IncludePath::OutDir(suffix) => quote! { concat!(env!("OUT_DIR"), #suffix) },
            IncludePath::Absolute(path) => quote! { #path },
        }
    }

    /// A `&'static [u8]` expression for the bytes, aligned like `align`.
    ///
    /// `include_bytes!` and byte literals have the alignment of `u8`. The wrapper forces
    /// the alignment of pixels (`u32`) and samples (`f32`), see
    /// <https://jack.wrenn.fyi/blog/include-transmute/>.
    fn aligned_bytes_tokens(&self, align: &proc_macro2::TokenStream) -> proc_macro2::TokenStream {
        let bytes = match self {
            Embedded::File(path) => {
                let path = Self::include_path_tokens(path);
                quote! { include_bytes!(#path) }
            }
            Embedded::Inline(bytes) => Literal::byte_string(bytes).to_token_stream(),
        };
        quote! {
            {
                static ALIGNED: &FFramesForceAlignTo<#align, [u8]> = &FFramesForceAlignTo {
                    _align: [],
                    bytes: *#bytes
                };
                let bytes: &'static [u8] = &ALIGNED.bytes;
                bytes
            }
        }
    }
}

/// What the generated code needs of a media file. It is made on worker threads, so it
/// holds no tokens.
#[derive(Debug)]
enum Prepared {
    Image {
        width: u32,
        height: u32,
        /// RGBA with premultiplied alpha.
        pixels: Embedded,
    },
    Audio {
        sample_rate: u32,
        /// Planar samples: the entire left channel followed by the right, if present.
        samples: Embedded,
        stereo: bool,
    },
    /// Fonts, subtitles and Lottie files are embedded as they are.
    Source,
}

/// Decodes the files that are not in the cache. Decoders run on several threads.
fn prepare_media_files(media_files: &[MediaFile], cache: Option<&MediaCache>) -> Vec<Prepared> {
    // Identifiers belong to the thread of the macro, the workers get the rest.
    let jobs = media_files
        .iter()
        .map(|file| (&file.variant, file.path.as_path(), file.stereo))
        .collect::<Vec<_>>();
    let results = jobs.iter().map(|_| OnceLock::new()).collect::<Vec<_>>();
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(jobs.len());

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some((variant, path, stereo)) = jobs.get(index) else {
                        break;
                    };
                    let prepared = match variant {
                        MediaVariant::Image => prepare_image(path, cache),
                        MediaVariant::Audio => prepare_audio(path, *stereo, cache),
                        MediaVariant::Font | MediaVariant::Subtitles | MediaVariant::Lottie => {
                            Ok(Prepared::Source)
                        }
                    };
                    let _ = results[index].set(prepared);
                }
            });
        }
    });

    results
        .into_iter()
        .map(|prepared| {
            prepared
                .into_inner()
                .expect("a worker took every file")
                // A panic of this thread is the compile error the user sees.
                .unwrap_or_else(|message: String| panic!("{message}"))
        })
        .collect()
}

/// The cache and the key of a source file in it.
fn cache_entry<'a>(
    cache: Option<&'a MediaCache>,
    path: &Path,
    kind: &str,
    options: &impl std::hash::Hash,
    source: &[u8],
) -> Option<(&'a MediaCache, String)> {
    let stem = identifier_stem(&path.file_name()?.to_string_lossy());
    cache.map(|cache| (cache, cache.key(&stem, kind, options, source)))
}

fn read_source(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|err| format!("Unable to read \"{}\": {err}", path.display()))
}

/// Cache native pixels as `<key>.<width>x<height>.rgba`. WASM embeds the original file.
fn prepare_image(path: &Path, cache: Option<&MediaCache>) -> Result<Prepared, String> {
    let file_name = path
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or_default();
    let file_bytes = read_source(path)?;
    let entry = cache_entry(cache, path, "image", &(), &file_bytes);
    let image = |cache: &MediaCache, key: &str, width: u32, height: u32| Prepared::Image {
        width,
        height,
        pixels: Embedded::file(cache, &format!("{key}.{width}x{height}.rgba")),
    };

    if let Some((cache, key)) = &entry
        && let Some((size, bytes)) = cache.find(key, ".rgba")
        && let Some((width, height)) = size.split_once('x')
        && let (Ok(width), Ok(height)) = (width.parse::<u32>(), height.parse::<u32>())
        && bytes == u64::from(width) * u64::from(height) * 4
    {
        return Ok(image(cache, key, width, height));
    }

    let decoded = fframes_media::decode_image(file_name, &file_bytes)
        .map_err(|err| format!("Unable to decode the image {}: {err:?}", path.display()))?;
    let (width, height) = (decoded.width, decoded.height);

    if let Some((cache, key)) = &entry {
        let modified = cache::modified(path);
        let pixels = format!("{key}.{width}x{height}.rgba");
        if cache.write(&pixels, &decoded.data, modified).is_ok() {
            return Ok(image(cache, key, width, height));
        }
    }

    Ok(Prepared::Image {
        width,
        height,
        pixels: Embedded::Inline(decoded.data.into_owned()),
    })
}

/// One atomic file per source: `<key>.<rate>x<frames>x<channels>.f32`.
fn cached_audio(cache: &MediaCache, key: &str, keep_stereo: bool) -> Option<Prepared> {
    let (layout, bytes) = cache.find(key, ".f32")?;
    let (rate, dimensions) = layout.split_once('x')?;
    let (frames, channels) = dimensions.split_once('x')?;
    let sample_rate = rate.parse::<u32>().ok()?;
    let frames = frames.parse::<u64>().ok()?;
    let channels = channels.parse::<u64>().ok()?;
    let stereo = match channels {
        1 => false,
        2 if keep_stereo => true,
        _ => return None,
    };
    let frame_bytes = channels * size_of::<f32>() as u64;
    if sample_rate == 0 || frames.checked_mul(frame_bytes)? != bytes {
        return None;
    }
    Some(Prepared::Audio {
        sample_rate,
        samples: Embedded::file(cache, &format!("{key}.{layout}.f32")),
        stereo,
    })
}

fn prepare_audio(
    path: &Path,
    stereo: bool,
    cache: Option<&MediaCache>,
) -> Result<Prepared, String> {
    // The decoder reads the file itself. Only the cache needs the content.
    let entry = match cache {
        Some(_) => cache_entry(cache, path, "audio-planar", &stereo, &read_source(path)?),
        None => None,
    };
    if let Some((cache, key)) = &entry
        && let Some(audio) = cached_audio(cache, key, stereo)
    {
        return Ok(audio);
    }

    let path_buf = path.to_path_buf();
    let decoded = if stereo {
        fframes_media::PreloadedAudioData::decode_raw_file_stereo(None, &path_buf)
    } else {
        fframes_media::PreloadedAudioData::decode_raw_file(None, &path_buf)
    };
    let fframes_media::PreloadedAudioData {
        samples,
        sample_rate,
        right,
    } = decoded.map_err(|err| {
        format!(
            "Unable to decode the audio file {}: {err:?}",
            path.display()
        )
    })?;
    if right.as_ref().is_some_and(|r| r.len() != samples.len()) {
        return Err(format!(
            "Unequal audio channel lengths in {}",
            path.display()
        ));
    }
    // Write both planes sequentially without allocating another copy of the audio.
    let stereo = right.is_some();
    let left = bytemuck::cast_slice::<f32, u8>(&samples);
    let right = bytemuck::cast_slice::<f32, u8>(right.as_deref().unwrap_or_default());
    let planes = [left, right];
    if let Some((cache, key)) = &entry {
        let channels = if stereo { 2 } else { 1 };
        let name = format!("{key}.{sample_rate}x{}x{channels}.f32", samples.len());
        if cache
            .write_parts(&name, &planes, cache::modified(path))
            .is_ok()
        {
            return Ok(Prepared::Audio {
                sample_rate,
                samples: Embedded::file(cache, &name),
                stereo,
            });
        }
    }
    Ok(Prepared::Audio {
        sample_rate,
        samples: Embedded::Inline(planes.concat()),
        stereo,
    })
}

impl MediaFile {
    fn to_type_tokens(&self, fframes_crate_ident: &syn::Ident) -> proc_macro2::TokenStream {
        let ident = &self.ident;
        let type_identifier = match self.variant {
            MediaVariant::Audio => quote! { #fframes_crate_ident::AudioData<'static> },
            MediaVariant::Image => quote! { #fframes_crate_ident::media::ImageData<'static> },
            MediaVariant::Subtitles => quote! { #fframes_crate_ident::media::Subtitles },
            MediaVariant::Lottie => quote! { #fframes_crate_ident::Lottie },
            MediaVariant::Font => {
                quote! { &'static [u8] }
            }
        };

        quote! {
            pub #ident: #type_identifier,
        }
    }

    fn to_instantiate_tokens(
        &self,
        prepared: &Prepared,
        fframes_crate_ident: &syn::Ident,
    ) -> proc_macro2::TokenStream {
        let ident = &self.ident;
        let bytes_tokens = &self.inline_file(prepared, fframes_crate_ident);

        quote! {
            #ident: #bytes_tokens,
        }
    }

    fn inline_file(
        &self,
        prepared: &Prepared,
        fframes_crate_ident: &syn::Ident,
    ) -> proc_macro2::TokenStream {
        match prepared {
            Prepared::Audio {
                sample_rate,
                samples,
                stereo,
            } => {
                let bytes = samples.aligned_bytes_tokens(&quote! { f32 });
                return quote! {{
                    let samples = #fframes_crate_ident::bytemuck::cast_slice::<u8, f32>(#bytes);
                    let (samples, right) = if #stereo {
                        let (left, right) = samples.split_at(samples.len() / 2);
                        (left, Some(std::borrow::Cow::Borrowed(right)))
                    } else {
                        (samples, None)
                    };
                    #fframes_crate_ident::AudioData::Preloaded(
                        #fframes_crate_ident::media::PreloadedAudioData {
                            samples: std::borrow::Cow::Borrowed(samples),
                            sample_rate: #sample_rate,
                            right,
                        }
                    )
                }};
            }
            Prepared::Image {
                width,
                height,
                pixels,
            } => {
                let native = create_image_identifier_for_platform(
                    fframes_crate_ident,
                    &self.filename,
                    *width,
                    *height,
                    pixels,
                );
                let wasm = create_image_identifier_for_platform_wasm(
                    fframes_crate_ident,
                    &self.filename,
                    *width,
                    *height,
                    &self.path,
                );

                return quote! {
                    {
                        #[cfg(not(target_arch = "wasm32"))]
                        #native
                        #[cfg(target_arch = "wasm32")]
                        #wasm
                    }
                };
            }
            Prepared::Source => {}
        }

        match self.variant {
            MediaVariant::Audio | MediaVariant::Image => {
                unreachable!("{} is decoded before the tokens are made", self.filename)
            }
            // the font file is basically and adhoc byte stream that is parsed on read at runtime
            MediaVariant::Font => read_file_bytes_as_tokens(&self.path),
            MediaVariant::Subtitles => {
                // Embed the complete document so application metadata survives the
                // same parser used by runtime loading, without a second cue schema.
                let file_str = std::fs::read_to_string(&self.path).unwrap();
                let file_str_literal = Literal::string(&file_str);

                quote! {
                    #fframes_crate_ident::media::Subtitles::parse(
                        #file_str_literal
                    ).map_err(#fframes_crate_ident::media::FFramesMediaError::from)?
                }
            }
            // `prepare()` parses the file. An invalid file makes `prepare()` fail.
            MediaVariant::Lottie => {
                let json = Literal::string(&std::fs::read_to_string(&self.path).unwrap());
                quote! { #fframes_crate_ident::Lottie::parse(#json)? }
            }
        }
    }

    pub fn to_manual_selection_match_variant(
        &self,
        target_variant: MediaVariant,
        fframes_crate_ident: &syn::Ident,
    ) -> Option<impl ToTokens> {
        let MediaFile {
            variant,
            ident,
            filename,
            ..
        } = self;

        if variant == &target_variant && target_variant == MediaVariant::Font {
            return Some(quote! {
                #filename => Some(Box::new(self.#ident) as Box<dyn #fframes_crate_ident::FontFace>),
            });
        }

        (variant == &target_variant).then_some(quote! {
             #filename => Some(&self.#ident),
        })
    }
}

fn create_image_identifier_for_platform(
    fframes_crate_ident: &syn::Ident,
    file_name: &str,
    width: u32,
    height: u32,
    pixels: &Embedded,
) -> impl ToTokens {
    // This is basically the u32 rgba images under the hood so we must align them correctly
    // they will be again casted via bytemuch to the u32
    let pixels = pixels.aligned_bytes_tokens(&quote! { u32 });

    quote! {
        {
            let image_data = std::sync::Arc::new(
                #fframes_crate_ident::usvgr::PreloadedImageData {
                    id: String::from(#file_name),
                    data: std::borrow::Cow::Borrowed(#pixels),
                    width: #width,
                    height: #height,
                }
            );

            #fframes_crate_ident::media::ImageData::new_from_raw_data(
                image_data,
                String::from(#file_name),
                #fframes_crate_ident::media::ImageMetadata {
                    width: #width,
                    height: #height,
                }
            )
        }
    }
}

fn create_image_identifier_for_platform_wasm(
    fframes_crate_ident: &syn::Ident,
    file_name: &str,
    width: u32,
    height: u32,
    path: &Path,
) -> impl ToTokens {
    let source = read_file_bytes_as_tokens(path);
    quote! {
        #fframes_crate_ident::media::ImageData::from_embedded_web_image(
            #source,
            String::from(#file_name),
            #fframes_crate_ident::media::ImageMetadata {
                width: #width,
                height: #height,
            }
        )
    }
}

fn read_media_files_dir(path: &Path, stereo: bool) -> Result<Vec<MediaFile>, String> {
    let children = read_dir(path).map_err(|err| {
        format!(
            "Unable to read the entries in \"{}\": {err}",
            path.display()
        )
    })?;
    let mut media_files: Vec<MediaFile> = Vec::new();
    let mut fields = HashMap::new();

    for child in children {
        // Nested folders can be separate providers for individual scenes.
        if !child.is_file() {
            continue;
        }
        let name = child.file_name().unwrap_or_default();
        let file_name = name.to_str().ok_or_else(|| {
            format!(
                "Media filename must be valid UTF-8. Rename \"{}\".",
                name.as_encoded_bytes().escape_ascii()
            )
        })?;
        let Some(variant) = MediaVariant::from_extension(file_name, &child) else {
            continue;
        };

        let ident = media_field_ident(file_name)?;
        // Use the identifier as normalized by rustc. read_dir sorts paths, so the
        // first conflict is independent of the filesystem's directory order.
        if let Some(previous) = fields.insert(ident.clone(), media_files.len()) {
            return Err(format!(
                "Media files {:?} and {file_name:?} both generate the field `{ident}`. Rename one of the files.",
                media_files[previous].filename
            ));
        }
        media_files.push(MediaFile {
            ident,
            variant,
            filename: file_name.to_owned(),
            path: child,
            stereo,
        });
    }

    Ok(media_files)
}

fn media_field_ident(file_name: &str) -> Result<Ident, String> {
    let field = identifier_stem(file_name);
    // Alphanumeric characters such as ² can survive the mapping but panic in Ident::new.
    // The extension is part of the field, so it cannot be a bare keyword or underscore.
    for (index, ch) in field.char_indices() {
        let valid = if index == 0 {
            ch == '_' || unicode_ident::is_xid_start(ch)
        } else {
            unicode_ident::is_xid_continue(ch)
        };
        if !valid {
            return Err(format!(
                "Media file {file_name:?} generates an invalid Rust field {field:?}. Rename the file to replace {ch:?}."
            ));
        }
    }
    Ok(Ident::new(&field, Span::call_site()))
}

fn identifier_stem(input: &str) -> String {
    // Remove invalid characters
    let cleaned = input
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();

    // Ensure the identifier starts with a letter or underscore
    let mut result = cleaned;
    if let Some(first_char) = result.chars().next()
        && !first_char.is_alphabetic()
        && first_char != '_'
    {
        result.insert(0, '_');
    }

    result
}

fn read_file_bytes_as_tokens(path: &Path) -> proc_macro2::TokenStream {
    let abs = path
        .canonicalize()
        .unwrap_or_else(|e| panic!("failed to resolve \"{}\": {}", path.display(), e));

    if let Some(abs) = abs.to_str() {
        quote!(include_bytes!(#abs))
    } else {
        let contents = read_file(path);
        let literal = Literal::byte_string(&contents);
        quote!(#literal)
    }
}

fn read_dir(dir: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    track_path(dir);

    let mut paths = Vec::new();

    for entry in dir.read_dir()? {
        let entry = entry?;
        paths.push(entry.path());
    }

    paths.sort();

    Ok(paths)
}

fn read_file(path: &Path) -> Vec<u8> {
    track_path(path);
    std::fs::read(path).unwrap_or_else(|e| panic!("Unable to read \"{}\": {}", path.display(), e))
}

#[test]
fn verify_correct_algiment_of_the_file() {
    use bytemuck::cast_slice;

    let initial_slize: &[f32] = &fframes_media::PreloadedAudioData::decode_raw_file(
        Some(44100),
        &PathBuf::from("../examples/marketing/media/marketing.mp3"),
    )
    .unwrap()
    .samples;

    let u8_slice: &[u8] = cast_slice::<f32, u8>(initial_slize);
    let f32_slice: &[f32] = cast_slice::<u8, f32>(u8_slice);

    assert_eq!(initial_slize, f32_slice);
}

fn track_path(_path: &Path) {
    #[cfg(feature = "nightly")]
    proc_macro::tracked_path::path(_path.to_string_lossy());
}

#[cfg(test)]
mod field_tests {
    use super::*;

    // The compile-fail examples in fframes-test-utils also exercise these directories.
    #[test]
    fn collision_names_both_files_in_sorted_order() {
        assert_eq!(
            read_media_files_dir(Path::new("tests/media/collision"), false).unwrap_err(),
            "Media files \"A-b.vtt\" and \"a_b.VTT\" both generate the field `a_b_vtt`. Rename one of the files."
        );
    }

    #[test]
    fn invalid_field_identifies_the_offending_character() {
        assert_eq!(
            read_media_files_dir(Path::new("tests/media/invalid"), false).unwrap_err(),
            "Media file \"clip².vtt\" generates an invalid Rust field \"clip²_vtt\". Rename the file to replace '²'."
        );
        // A combining mark may be allowed *within* an identifier, but not as its first letter.
        assert!(media_field_ident("\u{345}clip.vtt").is_err());
    }

    #[test]
    fn keep_existing_field_names() {
        for (file, field) in [
            ("Title-Card.png", "title_card_png"),
            ("TITLE_CARD.PNG", "title_card_png"),
            ("2-Journée.VTT", "_2_journée_vtt"),
            ("type.vtt", "type_vtt"),
        ] {
            assert_eq!(media_field_ident(file).unwrap(), field);
        }
    }
}
