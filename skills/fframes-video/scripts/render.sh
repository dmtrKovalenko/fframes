#!/bin/sh
set -eu
cd "$(dirname "$0")"
if [ -e out.mp4 ] || [ -L out.mp4 ]; then
    echo "Move out.mp4 before rendering again." >&2
    exit 1
fi
exec ./film/target/release/film render -o out.mp4
