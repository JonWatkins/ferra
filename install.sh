#!/bin/sh
# Install ferra from its GitHub releases.
#
#   curl -fsSL https://raw.githubusercontent.com/JonWatkins/ferra/main/install.sh | sh
#
# Picks the build for this machine (macOS or Linux, x86_64 or arm64),
# checks its SHA-256, and puts `ferra` in ~/.local/bin. No root needed.
#
# Options, also settable as environment variables:
#   --version vX.Y.Z   FERRA_VERSION      a release to install (default: the latest)
#   --dir PATH         FERRA_INSTALL_DIR  where to put ferra (default: ~/.local/bin)
#
# Arguments go after `sh -s --`, e.g.
#   curl -fsSL .../install.sh | sh -s -- --version v0.1.1
#
# The whole script is a function called on the last line, so a download
# cut short runs nothing.

set -eu

REPO="JonWatkins/ferra"

say() { printf '%s\n' "$*"; }
die() { printf 'ferra install: %s\n' "$*" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

usage() {
    cat <<EOF
Install ferra from https://github.com/$REPO/releases

Options (or environment variables):
  --version vX.Y.Z   FERRA_VERSION      a release to install (default: the latest)
  --dir PATH         FERRA_INSTALL_DIR  where to put ferra (default: ~/.local/bin)
EOF
}

# fetch URL FILE: download URL to FILE, failing on HTTP errors.
fetch() {
    if has curl; then
        curl --proto '=https' --tlsv1.2 -fsSL "$1" -o "$2"
    elif has wget; then
        wget -q --https-only "$1" -O "$2"
    else
        die "needs curl or wget to download ferra"
    fi
}

# The tag the releases/latest page redirects to, without the API (which
# rate-limits anonymous callers).
latest_tag() {
    url="https://github.com/$REPO/releases/latest"
    if has curl; then
        final=$(curl --proto '=https' -fsSL -o /dev/null -w '%{url_effective}' "$url")
    else
        final=$(wget --https-only -q -S -O /dev/null "$url" 2>&1 |
            sed -n 's/^ *[Ll]ocation: *//p' | tail -n 1 | tr -d '\r')
    fi
    tag=${final##*/}
    case "$tag" in
        v*) printf '%s\n' "$tag" ;;
        *) die "couldn't find the latest release at $url" ;;
    esac
}

# The Rust target triple of the build for this machine.
target() {
    os=$(uname -s)
    arch=$(uname -m)
    case "$arch" in
        x86_64 | amd64) arch=x86_64 ;;
        arm64 | aarch64) arch=aarch64 ;;
        *) die "no prebuilt ferra for $arch; build from source: https://github.com/$REPO#install" ;;
    esac
    case "$os" in
        Darwin)
            # A shell under Rosetta reports x86_64 on Apple Silicon: the
            # native build is the better one there.
            if [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" = 1 ]; then
                arch=aarch64
            fi
            printf '%s\n' "$arch-apple-darwin"
            ;;
        Linux)
            check_glibc
            printf '%s\n' "$arch-unknown-linux-gnu"
            ;;
        *) die "no prebuilt ferra for $os; build from source: https://github.com/$REPO#install" ;;
    esac
}

# The Linux builds need glibc 2.28 or newer (they load language packs with
# dlopen, so they can't be static musl binaries).
check_glibc() {
    version=$(getconf GNU_LIBC_VERSION 2>/dev/null | sed -n 's/^glibc //p')
    if [ -z "$version" ]; then
        die "the Linux builds need glibc, and this system doesn't seem to have it (musl, e.g. Alpine?); build from source: https://github.com/$REPO#install"
    fi
    major=${version%%.*}
    minor=${version#*.}
    minor=${minor%%.*}
    if [ "$major" -lt 2 ] || { [ "$major" -eq 2 ] && [ "$minor" -lt 28 ]; }; then
        die "the Linux builds need glibc 2.28 or newer, and this system has $version; build from source: https://github.com/$REPO#install"
    fi
}

sha256() {
    if has sha256sum; then
        sha256sum "$1" | cut -d ' ' -f 1
    elif has shasum; then
        shasum -a 256 "$1" | cut -d ' ' -f 1
    else
        die "needs sha256sum or shasum to check the download"
    fi
}

main() {
    version=${FERRA_VERSION:-}
    dir=${FERRA_INSTALL_DIR:-"$HOME/.local/bin"}
    while [ $# -gt 0 ]; do
        case "$1" in
            --version) [ $# -ge 2 ] || die "--version needs a value"; version=$2; shift 2 ;;
            --version=*) version=${1#*=}; shift ;;
            --dir) [ $# -ge 2 ] || die "--dir needs a value"; dir=$2; shift 2 ;;
            --dir=*) dir=${1#*=}; shift ;;
            -h | --help) usage; exit 0 ;;
            *) die "unknown option $1 (try --help)" ;;
        esac
    done

    has tar || die "needs tar to unpack ferra"
    target=$(target)
    if [ -z "$version" ]; then
        version=$(latest_tag)
    fi
    case "$version" in
        v*) ;;
        *) version="v$version" ;;
    esac

    name="ferra-$version-$target"
    base="https://github.com/$REPO/releases/download/$version"
    tmp=$(mktemp -d 2>/dev/null || mktemp -d -t ferra)
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 1' HUP INT TERM

    say "Downloading ferra $version for $target"
    fetch "$base/$name.tar.gz" "$tmp/$name.tar.gz" ||
        die "couldn't download $base/$name.tar.gz (is $version a release?)"
    fetch "$base/$name.tar.gz.sha256" "$tmp/$name.tar.gz.sha256" ||
        die "couldn't download the checksum for $name.tar.gz"

    want=$(cut -d ' ' -f 1 "$tmp/$name.tar.gz.sha256")
    got=$(sha256 "$tmp/$name.tar.gz")
    [ "$want" = "$got" ] || die "checksum mismatch for $name.tar.gz (expected $want, got $got)"

    tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
    mkdir -p "$dir" || die "couldn't create $dir"
    # Copy beside the old binary and rename over it, so a running ferra
    # keeps its file and the swap is atomic.
    cp "$tmp/$name/ferra" "$dir/.ferra.new" || die "couldn't write to $dir"
    chmod 755 "$dir/.ferra.new"
    mv -f "$dir/.ferra.new" "$dir/ferra"

    say "Installed $("$dir/ferra" --version 2>/dev/null || echo ferra) to $dir/ferra"

    case ":${PATH:-}:" in
        *":$dir:"*) ;;
        *)
            say ""
            say "$dir isn't on your PATH. Add this to your shell's startup file:"
            say "    export PATH=\"$dir:\$PATH\""
            ;;
    esac

    missing=""
    has git || missing="git"
    has cc || missing="${missing:+$missing and }a C compiler (cc)"
    if [ -n "$missing" ]; then
        say ""
        say "Language packs (highlighting) and the git features need $missing."
    fi
    say ""
    say "Run \`ferra notes.md\` to open a file, or \`ferra\` to start."
}

main "$@"
