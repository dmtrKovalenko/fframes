#!/bin/sh
# Run with cargo-fframes, Python 3, FFmpeg and ffprobe installed.
# Pass --fframes-path and/or --lockfile with absolute paths to test a warm checkout.
set -eu
tools=$(cd "$(dirname "$0")/../skills/fframes-video/scripts" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
export CARGO_BUILD_BUILD_DIR="${CARGO_BUILD_BUILD_DIR:-$PWD/build}"

# Both paths must be reachable in the installed skill through links and scripts/ref.
for backend in gpu cpu; do
    grep -Fq "(references/$backend-workflow.md)" "$tools/../SKILL.md"
    python3 "$tools/ref" "$backend-workflow" project | grep -q '^## Project$'
done
python3 "$tools/ref" gpu-workflow live | grep -Fq 'preview --json'
python3 "$tools/ref" cpu-workflow check | grep -Fq './render.sh'

# A local engine checkout must keep the platform GPU and the native review window.
# Check the scaffold without requiring a GPU or opening a window on CI.
checkout=$(cd "$tools/../../.." && pwd)
cargo fframes new desktop --yes --fframes-path "$checkout"
grep -Fq "$checkout/fframes-native-player" desktop/Cargo.toml
grep -Fq '.preview(fframes_native_player::cli_preview)' desktop/src/main.rs
grep -Eq 'Skia(Metal|Vulkan)Ctx::new' desktop/src/main.rs

python3 "$tools/ref" api text | grep -q '^## Text$'
python3 "$tools/ref" cpu depth | grep -q '^## Depth$'
ffmpeg -v error -f lavfi -i anoisesrc=d=0.25 -ac 1 "short sound.wav"
ffmpeg -v error -f lavfi -i color=red:s=320x240:r=12:d=1 -vf setsar=4/3 -c:v libx264 wide.mp4

check_render() {
    sh "$tools/check" 3 200
    test -s proof.png
    ./render.sh
    actual=$(ffprobe -v error -select_streams v:0 -of csv=p=0 \
        -show_entries stream=codec_name,width,height,r_frame_rate,nb_frames out.mp4)
    test "$actual" = "h264,$1,$2,12/1,12"
    if ./render.sh; then
        echo "Replaced an existing render" >&2
        exit 1
    fi
}

mkdir plain sound footage
cd plain
python3 "$tools/start" 12 1 landscape "$@"
if grep -q 'fframes_native_player' film/Cargo.toml; then
    echo "CPU starter unexpectedly requires the native player" >&2
    exit 1
fi
cat > film/src/scene.rs <<'RS'
fn art(ctx: &FFramesContext, i: usize, t: f64) -> Vec<Node> {
    vec![
        backdrop(ctx, || vec![rect(0., 0., 1920., 1080., 0., "#123456")]),
        label(960., 480., 80., i, "#ffffff"),
        dot(100. + 1700. * t, 620., 50., "#33ccee"),
    ]
}
RS
if python3 "$tools/start" 12 1 landscape "$@"; then
    echo "Replaced an existing project" >&2
    exit 1
fi
check_render 1920 1080

cd ../sound
python3 "$tools/start" 12 1 portrait "../short sound.wav" "$@"
grep -q '1.00000, .*0.00000\];' film/src/config.rs
cat > film/src/scene.rs <<'RS'
fn art(_ctx: &FFramesContext, i: usize, _t: f64) -> Vec<Node> {
    vec![dot(540., 960., 50. + 350. * VOL[i], "#179bdc")]
}
RS
check_render 1080 1920
test "$(ffprobe -v error -select_streams a -show_entries stream=codec_name -of csv=p=0 out.mp4)" = aac

cd ../footage
python3 "$tools/start" 12 1 square ../wide.mp4 "$@"
# A 4:3 frame with a 4:3 pixel aspect ratio should display as 16:9.
grep -q '0.0, 236.0, 1080, 608' film/src/config.rs
check_render 1080 1080
test -z "$(ffprobe -v error -select_streams a -show_entries stream=codec_name -of csv=p=0 out.mp4)"
