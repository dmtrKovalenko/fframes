#!/usr/bin/env bash
# Encodes a rendered video into what the landing page plays:
#
#   scripts/landing-video.sh out.mp4 [name]
#
# landing/hls/<name>/master.m3u8  HLS with 1080p, 720p and 480p renditions, the player
#                                 picks one by bandwidth and player size and switches
#                                 while it plays
# landing/<name>.mp4              H.264 with faststart for fallback playback and download
#
# name defaults to fframes-demo, the Introducing fframes film in the showcase.
# Renditions keep the input aspect ratio and frame rate. Scale the short side
# so a 1080-wide portrait stays native. Each 4-second segment starts with a keyframe, so the
# player can switch quality and seek on any segment boundary. Cloudflare serves files of at
# most 25 MiB; the segments are far below that, which is why the stream can use more bits
# than a single progressive file could.
set -euo pipefail
export LC_NUMERIC=C

input="${1:?usage: scripts/landing-video.sh <rendered-video> [name]}"
name="${2:-fframes-demo}"
if [[ ! "$name" =~ ^[a-z0-9][a-z0-9-]*$ ]]; then
  echo "error: expected a film name like fframes-demo" >&2
  exit 1
fi
root="$(cd "$(dirname "$0")/.." && pwd)"
landing="$root/landing"
out="$landing/hls/$name"
# Claim one staging directory per film so two encodes cannot publish a
# stream and a fallback from different masters. Keep it out of the site.
tmp="$root/target/landing-video/$name"
mkdir -p "$(dirname "$tmp")"
if ! mkdir "$tmp"; then
  echo "Cannot stage $name. Check for an active encode before clearing $tmp." >&2
  exit 1
fi
trap 'rm -rf "$tmp"' EXIT

mkdir -p "$tmp/hls"
audio=$(ffprobe -v error -select_streams a:0 -show_entries stream=codec_name -of csv=p=0 "$input")
if [[ -n "$audio" ]]; then
  streams='v:0,a:0,name:1080p v:1,a:1,name:720p v:2,a:2,name:480p'
  sound=(-c:a aac -b:a 128k -ar:a 48000 -ac:a 2)
else
  streams='v:0,name:1080p v:1,name:720p v:2,name:480p'
  sound=(-an)
fi
scale_to() {
  echo "scale='if(lt(iw,ih),min($1,iw),-2)':'if(lt(iw,ih),-2,min($1,ih))':flags=lanczos"
}
# Signed composition offsets keep frame zero at time zero in native HLS and
# Media Source Extensions, even when H.264 reorders frames.
ffmpeg -hide_banner -loglevel warning -y -i "$input" \
  -filter_complex "[0:v]split=3[a][b][c];\
[a]$(scale_to 1080)[v1080];\
[b]$(scale_to 720)[v720];\
[c]$(scale_to 480)[v480]" \
  -map '[v1080]' -map '0:a:0?' -map '[v720]' -map '0:a:0?' -map '[v480]' -map '0:a:0?' \
  -c:v libx264 -preset slow -pix_fmt yuv420p -profile:v high -level:v 4.2 \
  -crf:v:0 20 -maxrate:v:0 7000k -bufsize:v:0 14000k \
  -crf:v:1 21 -maxrate:v:1 3500k -bufsize:v:1 7000k \
  -crf:v:2 22 -maxrate:v:2 1400k -bufsize:v:2 2800k \
  -force_key_frames 'expr:gte(t,n_forced*4)' -sc_threshold:v 0 -flags:v +cgop \
  "${sound[@]}" \
  -f hls -hls_time 4 -hls_playlist_type vod -hls_segment_type fmp4 \
  -hls_segment_options 'movflags=+negative_cts_offsets:use_editlist=0' \
  -hls_flags independent_segments -hls_fmp4_init_filename init.mp4 \
  -hls_segment_filename "$tmp/hls/%v/segment-%03d.m4s" \
  -var_stream_map "$streams" \
  -master_pl_name master.m3u8 "$tmp/hls/%v/index.m3u8"

# FFmpeg omits FRAME-RATE from the master playlist. Apple HLS clients
# need the encoded frame rate on every variant, including silent films.
rate=$(ffprobe -v error -select_streams v:0 -show_entries stream=avg_frame_rate -of csv=p=0 "$input" |
  awk -F / '{ printf "%.3f", $1 / $2 }')
awk -v rate="$rate" '/^#EXT-X-STREAM-INF:/ && !/FRAME-RATE=/ { $0=$0 ",FRAME-RATE=" rate } NF' \
  "$tmp/hls/master.m3u8" > "$tmp/master.m3u8"
mv "$tmp/master.m3u8" "$tmp/hls/"

# Preserve web-ready source frames if they already fit. Budget 22 MiB for
# larger masters to leave room for container overhead and variable bitrate.
video=$(ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,pix_fmt -of csv=p=0 "$input")
if [[ "$video" == h264,yuv420p && ( "$audio" == aac || -z "$audio" ) ]] &&
  (( $(wc -c <"$input") <= 22 * 1024 * 1024 )); then
  fallback=(-c copy)
else
  duration=$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$input")
  kbps=$(awk -v duration="$duration" 'BEGIN {
    k = 22 * 1024 * 1024 * 8 / 1000 * 0.97 / duration - 96
    print int(k < 2500 ? k : 2500)
  }')
  fallback=(-vf "$(scale_to 720)" -c:v libx264 -preset slow -crf 24
    -maxrate "${kbps}k" -bufsize "$((kbps * 2))k" -profile:v high -level:v 4.1
    -pix_fmt yuv420p -c:a aac -b:a 96k)
fi
ffmpeg -hide_banner -loglevel error -y -i "$input" -map 0:v:0 -map '0:a:0?' \
  "${fallback[@]}" -movflags +faststart "$tmp/$name.mp4"

limit=$((25 * 1024 * 1024))
while IFS= read -r file; do
  size=$(wc -c <"$file")
  if [ "$size" -gt "$limit" ]; then
    echo "error: $file is $((size / 1024 / 1024)) MiB, Cloudflare serves at most 25 MiB" >&2
    exit 1
  fi
done < <(find "$tmp" -type f)

# Publish the playlists last. The build rejects a missing stream, so an
# interrupted update cannot pair the new stream with an old MP4.
rm -rf "$out"
mkdir -p "$(dirname "$out")"
mv "$tmp/$name.mp4" "$landing/"
mv "$tmp/hls" "$out"
du -sh "$out" "$landing/$name.mp4"
