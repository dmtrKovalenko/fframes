#!/bin/sh
# Replace the entire soundtrack without re-encoding the picture.
set -eu
if [ "$#" -ne 2 ]; then
    echo "Usage: $0 recording.wav|--music-only output.mp4" >&2
    exit 1
fi
dir=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
video="$dir/The-Missing-Bounce.mp4"
output=$2
length=$(ffprobe -v error -select_streams v:0 -show_entries stream=duration -of csv=p=0 "$video")
music="[1:a:0]loudnorm=I=-35:TP=-3:LRA=11,aresample=48000,apad"

if [ "$1" = "--music-only" ]; then
    filters="$music[mix]"
    set --
else
    voice=$1
    if [ ! -f "$voice" ]; then
        echo "Can't find recording: $voice" >&2
        exit 1
    fi
    seconds=$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$voice")
    if ! awk -v n="$seconds" -v max="$length" 'BEGIN {exit !(n+0 > 0 && n+0 <= max+0.0001)}'; then
        echo "Use a recording of up to $length seconds. Keep the pauses for the visual cues." >&2
        exit 1
    fi
    set -- -i "$voice"
    filters="$music[m];[3:a:0]highpass=f=65,loudnorm=I=-17:TP=-2:LRA=11,aresample=48000[v];[m][v]amix=inputs=2:normalize=0,alimiter=limit=0.83:level=0:latency=1[mix]"
fi

# Select the video stream only from the reference. The guide voice is discarded.
ffmpeg -hide_banner -loglevel error -n -i "$video" -i "$dir/media/score.wav" \
    -i "$dir/The-Missing-Bounce.srt" "$@" -filter_complex "$filters" \
    -map 0:v:0 -map '[mix]' -map 2:s:0 -t "$length" -c:v copy \
    -c:a aac -ar 48000 -ac 2 -b:a 224k -c:s mov_text \
    -metadata:s:s:0 language=eng -disposition:s:0 0 -movflags +faststart "$output"
