#![cfg(not(target_arch = "wasm32"))]
//! A stream has the length and the samples of a decode of the whole file.

use std::path::{Path, PathBuf};
use std::process::Command;

use fframes_media::{AudioStream, PreloadedAudioData};

/// Requires the ffmpeg CLI, like the video decoder tests.
struct Fixtures(PathBuf);

impl Fixtures {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "fframes-audio-stream-{name}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// 21.337 s of two sweeps, so that every position of the file has its own samples.
    fn encode(&self, file: &str, rate: u32, args: &[&str]) -> PathBuf {
        let path = self.0.join(file);
        let source =
            format!("aevalsrc=sin(2*PI*(200+90*t)*t)|0.6*sin(2*PI*(900-30*t)*t):d=21.337:s={rate}");
        self.ffmpeg(
            ["-f", "lavfi", "-i", &source]
                .into_iter()
                .chain(args.iter().copied()),
            &path,
        );
        path
    }

    fn ffmpeg<'a>(&self, args: impl IntoIterator<Item = &'a str>, output: &Path) {
        let result = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(args)
            .arg(output)
            .output()
            .expect("the ffmpeg CLI is installed");
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

impl Drop for Fixtures {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

fn assert_same(name: &str, range: &std::ops::Range<usize>, read: &[f32], whole: &[f32]) {
    if bits(read) == bits(whole) {
        return;
    }
    assert_eq!(read.len(), whole.len(), "{name} at {range:?}");
    let first = read
        .iter()
        .zip(whole)
        .position(|(a, b)| a.to_bits() != b.to_bits());
    let count = read
        .iter()
        .zip(whole)
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    let largest = read
        .iter()
        .zip(whole)
        .map(|(a, b)| (a - b).abs())
        .fold(0., f32::max);
    panic!(
        "{name} at {range:?}: {count} of {} samples differ, the first at {first:?}, by up to {largest}",
        read.len()
    );
}

/// Opens `path` as a stream and compares it with the decode of the whole file: the length,
/// then reads in an order that seeks back and forth.
fn assert_streams_exactly(path: &Path) {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let whole = PreloadedAudioData::decode_raw_file_stereo(None, &path.to_path_buf()).unwrap();
    let stream = AudioStream::open(path, 0.)
        .unwrap()
        .unwrap_or_else(|| panic!("{name} is not streamed"));

    assert_eq!(stream.samples(), whole.samples.len(), "length of {name}");
    assert_eq!(stream.sample_rate(), whole.sample_rate);
    assert_eq!(stream.is_stereo(), whole.is_stereo());

    let length = whole.samples.len();
    let rate = whole.sample_rate as usize;
    let mut reader = stream.reader().unwrap();
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    let mut ranges = vec![
        0..4096,
        length - 100..length,
        length / 2..length / 2 + 3,
        // Forward with overlaps, like the mixer.
        rate * 5..rate * 5 + 2000,
        rate * 5 + 1900..rate * 5 + 6000,
        // A little ahead (decoded on) and a little back (still in the window).
        rate * 5 + 9000..rate * 5 + 9500,
        rate * 5 + 8800..rate * 5 + 9100,
        0..1,
        length - 1..length + 50,
        1000..3000,
    ];
    for _ in 0..60 {
        let start = random(length);
        ranges.push(start..start + 1 + random(5000));
    }

    for range in ranges {
        let window = reader.read(range.clone());
        let expected = range.start.min(length)..range.end.min(length);
        assert_eq!(window.start, expected.start);
        // Bit for bit: `==` on floats would also accept -0.0 for 0.0.
        assert_same(&name, &range, window.left, &whole.samples[expected.clone()]);
        assert_eq!(window.right.is_some(), whole.right.is_some());
        if let (Some(right), Some(whole_right)) = (window.right, whole.right.as_deref()) {
            assert_same(&name, &range, right, &whole_right[expected]);
        }
    }
}

#[test]
fn pcm_flac_and_alac_stream_exactly() {
    let fixtures = Fixtures::new("lossless");
    for (file, args) in [
        ("s16.wav", &["-c:a", "pcm_s16le"][..]),
        ("s24.wav", &["-c:a", "pcm_s24le"]),
        ("f32.wav", &["-c:a", "pcm_f32le"]),
        ("mono.wav", &["-ac", "1", "-c:a", "pcm_s16le"]),
        ("audio.flac", &["-c:a", "flac"]),
        ("alac.m4a", &["-c:a", "alac"]),
        ("pcm.mov", &["-c:a", "pcm_s16le"]),
    ] {
        assert_streams_exactly(&fixtures.encode(file, 44100, args));
    }
}

#[test]
fn mp3_streams_exactly_with_and_without_a_xing_header() {
    let fixtures = Fixtures::new("mp3");
    for (file, rate, args) in [
        (
            "cbr.mp3",
            44100,
            &["-c:a", "libmp3lame", "-b:a", "192k"][..],
        ),
        ("cbr48.mp3", 48000, &["-c:a", "libmp3lame", "-b:a", "128k"]),
        ("vbr.mp3", 44100, &["-c:a", "libmp3lame", "-q:a", "4"]),
        (
            "vbr_no_xing.mp3",
            44100,
            &["-c:a", "libmp3lame", "-q:a", "4", "-write_xing", "0"],
        ),
        (
            "cbr_no_xing_no_id3.mp3",
            44100,
            &[
                "-c:a",
                "libmp3lame",
                "-b:a",
                "128k",
                "-write_xing",
                "0",
                "-id3v2_version",
                "0",
            ],
        ),
        // MPEG-2 layer III: 576 samples in a frame.
        (
            "mpeg2.mp3",
            22050,
            &["-ac", "1", "-c:a", "libmp3lame", "-b:a", "32k"],
        ),
    ] {
        assert_streams_exactly(&fixtures.encode(file, rate, args));
    }
}

#[test]
fn an_mp3_with_garbage_after_its_last_frame_has_the_decoded_length() {
    let fixtures = Fixtures::new("garbage");
    let path = fixtures.encode("tagged.mp3", 44100, &["-c:a", "libmp3lame", "-b:a", "128k"]);
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.extend((0..5000_u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8));
    std::fs::write(&path, bytes).unwrap();

    assert_streams_exactly(&path);
}

/// A recording that stopped inside a sample: the last packet fails to decode and still
/// returns the samples before the cut, which a decode of the whole file keeps.
#[test]
fn a_wav_cut_inside_a_sample_has_the_decoded_length() {
    let fixtures = Fixtures::new("cut");
    for (file, codec) in [("s16.wav", "pcm_s16le"), ("s24.wav", "pcm_s24le")] {
        let path = fixtures.encode(file, 44100, &["-c:a", codec]);
        let bytes = std::fs::read(&path).unwrap();
        // One of these ends on a sample.
        for cut in 0..4 {
            std::fs::write(&path, &bytes[..bytes.len() / 2 + cut]).unwrap();
            assert_streams_exactly(&path);
        }
    }
}

#[test]
fn aac_streams_exactly_in_every_container_and_with_edit_lists() {
    let fixtures = Fixtures::new("aac");
    let video = [
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=64x64:rate=30:d=21.4",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
    ];
    let with_video = |audio: &[&'static str]| [&video[..], audio].concat();

    let m4a = fixtures.encode("audio.m4a", 44100, &["-c:a", "aac", "-b:a", "128k"]);
    assert_streams_exactly(&m4a);
    assert_streams_exactly(&fixtures.encode("audio48.m4a", 48000, &["-c:a", "aac"]));
    assert_streams_exactly(&fixtures.encode("adts.aac", 44100, &["-c:a", "aac"]));
    assert_streams_exactly(&fixtures.encode("surround.m4a", 44100, &["-ac", "6", "-c:a", "aac"]));
    let mp4 = fixtures.encode("video.mp4", 44100, &with_video(&["-c:a", "aac"]));
    assert_streams_exactly(&mp4);
    assert_streams_exactly(&fixtures.encode("video.mov", 44100, &with_video(&["-c:a", "aac"])));
    // Matroska keeps milliseconds, not samples.
    assert_streams_exactly(&fixtures.encode("video.mkv", 44100, &with_video(&["-c:a", "aac"])));

    // An edit list that starts in the middle of the file, one that ends early and one
    // that delays the audio.
    let cut_start = fixtures.0.join("cut_start.mp4");
    fixtures.ffmpeg(
        ["-ss", "1.234", "-i", mp4.to_str().unwrap(), "-c", "copy"],
        &cut_start,
    );
    assert_streams_exactly(&cut_start);
    let cut_end = fixtures.0.join("cut_end.m4a");
    fixtures.ffmpeg(
        ["-i", m4a.to_str().unwrap(), "-t", "17.001", "-c", "copy"],
        &cut_end,
    );
    assert_streams_exactly(&cut_end);
    let delayed = fixtures.0.join("delayed.m4a");
    fixtures.ffmpeg(
        [
            "-itsoffset",
            "0.5",
            "-i",
            m4a.to_str().unwrap(),
            "-c",
            "copy",
        ],
        &delayed,
    );
    assert_streams_exactly(&delayed);
}

#[test]
fn vorbis_streams_exactly() {
    let fixtures = Fixtures::new("vorbis");
    assert_streams_exactly(&fixtures.encode("audio.ogg", 44100, &["-c:a", "libvorbis"]));
}

/// Their decoders carry state from the first packet on: the reader decodes forward.
#[test]
fn opus_mp2_and_he_aac_stream_exactly() {
    let fixtures = Fixtures::new("stateful");
    assert_streams_exactly(&fixtures.encode("opus.ogg", 48000, &["-c:a", "libopus"]));
    assert_streams_exactly(&fixtures.encode("layer2.mp2", 44100, &["-c:a", "mp2"]));
    // The AudioToolbox encoder is there on macOS only.
    if cfg!(target_os = "macos") {
        let args = ["-c:a", "aac_at", "-profile:a", "4"];
        assert_streams_exactly(&fixtures.encode("he.m4a", 44100, &args));
    }
}

/// Opus in `WebM` has packet times in milliseconds: they do not add up to the length.
#[test]
fn a_file_whose_packets_do_not_tell_their_length_is_decoded_as_a_whole() {
    let fixtures = Fixtures::new("webm");
    let webm = fixtures.encode("audio.webm", 48000, &["-c:a", "libopus"]);
    assert!(AudioStream::open(&webm, 0.).unwrap().is_none());
}

#[test]
fn an_approximate_reader_stays_close_to_the_file_after_a_seek() {
    let fixtures = Fixtures::new("approximate");
    // Noise, which the encoder codes with PNS: the bands a restart cannot reproduce.
    let path = fixtures.0.join("noise.m4a");
    fixtures.ffmpeg(
        [
            "-f",
            "lavfi",
            "-i",
            "anoisesrc=d=20:c=pink:r=44100:a=0.3",
            "-c:a",
            "aac",
            "-b:a",
            "96k",
        ],
        &path,
    );
    let whole = PreloadedAudioData::decode_raw_file_stereo(None, &path).unwrap();
    let stream = AudioStream::open(&path, 0.).unwrap().unwrap();
    let range = 600_000..604_000;

    let mut exact = stream.reader().unwrap();
    assert_same(
        "noise.m4a",
        &range,
        exact.read(range.clone()).left,
        &whole.samples[range.clone()],
    );

    let mut approximate = stream.reader().unwrap();
    approximate.set_approximate(true);
    let read = approximate.read(range.clone()).left.to_vec();
    let expected = &whole.samples[range];
    let energy = |samples: &[f32]| samples.iter().map(|s| s * s).sum::<f32>();
    let difference: Vec<f32> = read.iter().zip(expected).map(|(a, b)| a - b).collect();
    assert!(energy(&difference) < 0.1 * energy(expected));
}

#[test]
fn a_file_shorter_than_the_minimum_is_decoded_as_a_whole() {
    let fixtures = Fixtures::new("short");
    let path = fixtures.encode("audio.wav", 44100, &["-c:a", "pcm_s16le"]);
    assert!(AudioStream::open(&path, 30.).unwrap().is_none());
    assert!(AudioStream::open(&path, 20.).unwrap().is_some());
}

#[test]
fn the_test_files_of_the_decoder_stream_exactly() {
    for file in ["audio.mp3", "audio.flac", "audio.wav", "audio.aac"] {
        assert_streams_exactly(&Path::new("test_audio").join(file));
    }
}
