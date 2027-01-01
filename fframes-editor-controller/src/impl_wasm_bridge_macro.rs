/// Add `; params = VideoArgs, build = build_video` to expose a clap schema and
/// live updates. The builder takes owned arguments and returns the video.
/// Use `WasmBridge::from_params` to start with the same defaults as the CLI.
#[macro_export]
macro_rules! impl_wasm_bridge_for {
    ($x:ty $(, $media:ty)?; params = $args:ty, build = $build:path $(,)?) => {
        $crate::impl_wasm_bridge_for!($x $(, $media)?);

        impl WasmBridge {
            fn video_from_params(json: &str) -> Result<($x, $crate::fframes::params::EditorValues), JsValue> {
                $crate::fframes::params::from_json_with_values::<$args>(json)
                    .map(|(args, values)| ($build(args), values))
                    .map_err(|e| JsValue::from_str(&e.to_string()))
            }

            /// Construct the initial video from the same defaults as the CLI.
            pub fn from_params($(media: &'static $media)?) -> Result<Self, JsValue> {
                let (video, values) = Self::video_from_params("{}")?;
                let bridge = Self::new(video $(, media as &'static $media)?);
                bridge.0.parameter_values.replace(Some(values));
                Ok(bridge)
            }
        }

        #[wasm_bindgen]
        impl WasmBridge {
            /// Return the ordered controls, defaults and validation limits as JSON.
            #[wasm_bindgen]
            pub fn parameter_schema(&self) -> Result<String, JsValue> {
                $crate::fframes::params::schema_json::<$args>()
                    .map_err(|e| JsValue::from_str(&e.to_string()))
            }

            /// Effective values of the last accepted inputs, including conditional defaults.
            #[wasm_bindgen]
            pub fn parameter_values(&self) -> Option<String> {
                Some(self.0.parameter_values.borrow().as_ref()?.values.clone())
            }

            /// Original text for numeric controls whose parsers accept units.
            #[wasm_bindgen]
            pub fn parameter_text(&self) -> Option<String> {
                self.0.parameter_values.borrow().as_ref()?.text.clone()
            }

            /// Validate a complete set of overrides and replace the live video.
            /// Omitted arguments take their CLI defaults. Invalid edits leave the previous video intact.
            #[wasm_bindgen(unchecked_return_type = "Promise<VideoMetadata>")]
            pub fn update_params(&self, json: String, fps: Option<usize>) -> JsValue {
                // Run project code before returning. A panic in an async export
                // would leave its promise pending forever.
                $crate::settled(Self::video_from_params(&json).and_then(|(video, values)| {
                    let metadata = self.0.replace_at_fps(video, fps)?;
                    self.0.parameter_values.replace(Some(values));
                    Ok(metadata)
                }))
            }

            /// Create a separate video for a render. Call prepare before drawing
            /// frames and free the returned bridge when the job finishes.
            #[wasm_bindgen]
            pub fn snapshot_params(&self, json: &str) -> Result<WasmBridge, JsValue> {
                let (video, values) = Self::video_from_params(json)?;
                let fork = self.0.fork_video(video);
                fork.parameter_values.replace(Some(values));
                Ok(Self(fork))
            }
        }
    };
    ($x:ty) => {
        #[wasm_bindgen]
        pub struct WasmBridge(fframes_editor_controller::WasmEditor<$x, ()>);

        impl WasmBridge {
            pub fn new(video: $x) -> Self {
                WasmBridge(fframes_editor_controller::WasmEditor::new(video, &()))
            }

            pub async fn update_video(&self, new_video: $x) -> Result<VideoMetadata, JsValue> {
                self.0.replace(new_video).await
            }
        }

        internal_impl_wasm_bridge!();
    };
    ($x:ty, $static_media:ty) => {
        #[wasm_bindgen]
        pub struct WasmBridge(fframes_editor_controller::WasmEditor<$x, $static_media>);

        impl WasmBridge {
            pub fn new(video: $x, static_media: &'static $static_media) -> Self {
                WasmBridge(fframes_editor_controller::WasmEditor::new(
                    video,
                    static_media,
                ))
            }

            pub async fn update_video(&self, new_video: $x) -> Result<VideoMetadata, JsValue> {
                self.0.replace(new_video).await
            }
        }

        internal_impl_wasm_bridge!();
    };
}

#[macro_export]
macro_rules! internal_impl_wasm_bridge {
    () => {
        #[wasm_bindgen]
        impl WasmBridge {
            #[wasm_bindgen(unchecked_return_type = "Promise<VideoMetadata>")]
            pub fn prepare(&self, fps: Option<i32>) -> JsValue {
                // See update_params: a panic must throw instead of never settling.
                $crate::settled(
                    fps.map(<usize as ::std::convert::TryFrom<i32>>::try_from)
                        .transpose()
                        .map_err(|err| JsValue::from_str(&err.to_string()))
                        .and_then(|fps| self.0.prepare(fps).into_inner()),
                )
            }

            #[wasm_bindgen]
            pub fn add_audio_source(
                &self,
                file: String,
                sample_rate: u32,
                input: Vec<f32>,
                right: Option<Vec<f32>>,
            ) {
                self.0.add_audio_source(file, sample_rate, input, right);
            }

            /// Allocate a mixer for a single playback or render session. Missing files
            /// are an error unless skipped.
            #[wasm_bindgen]
            pub fn create_audio_mixer(
                &self,
                skip_missing: Option<bool>,
            ) -> Result<fframes_editor_controller::wasm_audio::WebAudioMixer, JsValue> {
                self.0.create_audio_mixer(skip_missing.unwrap_or(false))
            }

            #[wasm_bindgen]
            pub fn add_subtitles_source(
                &self,
                file: String,
                content: String,
            ) -> Result<usize, JsValue> {
                self.0.add_subtitles_source(file, content)
            }

            #[wasm_bindgen]
            pub fn add_json_subtitles_source(
                &self,
                file: String,
                content: String,
            ) -> Result<Option<usize>, JsValue> {
                self.0.add_json_subtitles_source(file, content)
            }

            #[wasm_bindgen]
            pub fn add_lottie_source(&self, file: String, content: String) -> Option<f32> {
                self.0.add_lottie_source(file, content)
            }

            /// Supply either an inline data URL or the original compressed image bytes.
            #[wasm_bindgen]
            pub fn add_image_source(
                &self,
                file: String,
                url: String,
                width: u32,
                height: u32,
                base64_data: Option<String>,
                bytes: Option<Vec<u8>>,
            ) {
                self.0
                    .add_image_source(file, url, width, height, base64_data, bytes);
            }

            #[wasm_bindgen]
            pub fn add_video_source_placeholder(
                &self,
                file: String,
                url: String,
                width: u32,
                height: u32,
                duration: f64,
                ticks_per_second: Option<f64>,
            ) {
                self.0.add_video_source_placeholder(
                    file,
                    url,
                    width,
                    height,
                    duration,
                    ticks_per_second,
                );
            }

            #[wasm_bindgen]
            pub fn render_frame(&self, frame: i64) -> String {
                self.0.render_frame(frame)
            }

            /// Draw an interactive preview, allowing cheaper 3D rasterization.
            #[wasm_bindgen]
            pub fn render_player_frame(&self, frame: i64, playing: Option<bool>) -> String {
                self.0.render_player_frame(frame, playing.unwrap_or(false))
            }

            #[wasm_bindgen]
            pub fn render_preview_frame(&self, frame: i64) -> String {
                self.0.render_preview_frame(frame)
            }

            /// Read the shader layers referenced by the last SVG returned by this bridge.
            #[wasm_bindgen]
            pub fn take_shader_draws(&self) -> Result<JsValue, JsValue> {
                self.0.take_shader_draws()
            }

            /// Register a font and return its properties, or undefined for invalid bytes.
            #[wasm_bindgen(unchecked_return_type = "FontInfo | undefined")]
            pub fn ingest_font(&self, slice: &[u8]) -> JsValue {
                self.0.ingest_font(slice)
            }

            #[wasm_bindgen]
            pub fn populate_static_fonts_db_with_static_fonts(&self) {
                self.0.populate_static_fonts_db_with_static_fonts();
            }

            #[wasm_bindgen]
            pub fn get_static_font_data_by_index(
                &self,
                index: usize,
            ) -> Option<wasm_font_source::StaticFontFace> {
                self.0.get_static_font_data_by_index(index)
            }

            /// Read the original compressed bytes of an embedded image on first use.
            #[wasm_bindgen]
            pub fn get_static_image(&self, href: &str) -> Option<Vec<u8>> {
                $crate::fframes::media::embedded_web_image(href).map(<[u8]>::to_vec)
            }

            /// Single-channel waveform for display only. Use create_audio_mixer for playback.
            #[wasm_bindgen]
            pub fn get_static_audio_waveform_by_index(
                &self,
                index: usize,
            ) -> Option<wasm_audio::AudioData> {
                self.0.get_static_audio_waveform_by_index(index)
            }

            #[wasm_bindgen]
            pub fn get_static_audio_data_by_index(
                &self,
                index: usize,
            ) -> Option<wasm_audio::AudioData> {
                self.0.get_static_audio_data_by_index(index)
            }
        }
    };
}
