#!/usr/bin/env bash
# Creates a new fframes video project.
#
#   curl -fsSL https://raw.githubusercontent.com/dmtrKovalenko/fframes/main/scripts/new-video.sh | bash -s -- my-video
#
# Every argument is passed to `cargo fframes new`, e.g.:
#
#   ... | bash -s -- my-video --format portrait --fps 60 --backend skia-metal --yes
#
# Without --yes it asks for anything not passed when a terminal is attached. It installs
# `cargo-fframes` from crates.io if it is missing (FFRAMES_FROM_GIT=1 installs the `main`
# branch instead) and checks the system dependencies (Rust, ffmpeg, pkg-config) first.
set -euo pipefail

REPO="${FFRAMES_REPO:-https://github.com/dmtrKovalenko/fframes}"
BRANCH="${FFRAMES_BRANCH:-main}"

say() { printf '\033[1m%s\033[0m\n' "$*" >&2; }
fail() { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }

command -v cargo >/dev/null 2>&1 || fail "Rust is not installed. Install it from https://rustup.rs and run this again."

rust_version=$(rustc --version) || fail "Install Rust 1.98 or newer from https://rustup.rs."
if [[ ! $rust_version =~ ^rustc[[:space:]]+([0-9]+)\.([0-9]+) ]]; then
  fail "Cannot determine the Rust version from '$rust_version'. Install Rust 1.98 or newer."
fi
major=${BASH_REMATCH[1]}
minor=${BASH_REMATCH[2]}
if ((major < 1 || (major == 1 && minor < 98))); then
  fail "cargo-fframes requires Rust 1.98 or newer (found $rust_version). Run 'rustup update stable' and check 'rustc --version'."
fi

missing=()
command -v pkg-config >/dev/null 2>&1 || missing+=("pkg-config")
command -v ffmpeg >/dev/null 2>&1 || missing+=("ffmpeg (for ffprobe/ffplay; the renderer links its own ffmpeg)")
if [[ $(uname -s) == Linux ]]; then
  command -v nasm >/dev/null 2>&1 || missing+=("nasm")
  for lib in x264 fontconfig alsa; do
    pkg-config --exists "$lib" 2>/dev/null || missing+=("$lib development files")
  done
fi
if ((${#missing[@]})); then
  say "Missing build dependencies or tools: ${missing[*]}"
  case "$(uname -s)" in
    Darwin) say "  brew install pkg-config ffmpeg nasm" ;;
    Linux) say "  sudo apt-get install -y build-essential git curl pkg-config clang libclang-dev cmake ninja-build python3 yasm nasm ffmpeg libx264-dev libx265-dev libopus-dev libvpx-dev libfontconfig1-dev libfreetype6-dev libssl-dev libasound2-dev libwayland-dev libxkbcommon-dev libvulkan-dev" ;;
  esac
fi

if ! cargo fframes --help >/dev/null 2>&1 || [[ "${FFRAMES_REINSTALL:-}" == "1" ]]; then
  if [[ "${FFRAMES_FROM_GIT:-}" == "1" ]]; then
    say "Installing cargo-fframes from $REPO ($BRANCH)"
    cargo install --locked --git "$REPO" --branch "$BRANCH" cargo-fframes
  else
    say "Installing cargo-fframes from crates.io"
    cargo install --locked cargo-fframes
  fi
fi

# When piped from curl stdin is the script itself, give the prompts the terminal back.
if [[ ! -t 0 ]] && [[ -r /dev/tty ]] && [[ " $* " != *" --yes "* ]] && [[ " $* " != *" -y "* ]]; then
  exec cargo fframes new "$@" </dev/tty
fi
exec cargo fframes new "$@"
