#!/bin/sh

set -eu

if [ "$#" -ne 1 ] || ! printf '%s\n' "$1" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+$'; then
    printf 'Usage: sh install.sh vMAJOR.MINOR.PATCH\n' >&2
    exit 2
fi
case "$1" in
    *[!v.0-9]*) printf 'Usage: sh install.sh vMAJOR.MINOR.PATCH\n' >&2; exit 2 ;;
esac

case "$(uname -s):$(uname -m)" in
    Linux:x86_64) target=x86_64-unknown-linux-gnu ;;
    Linux:aarch64) target=aarch64-unknown-linux-gnu ;;
    Darwin:x86_64) target=x86_64-apple-darwin ;;
    Darwin:arm64) target=aarch64-apple-darwin ;;
    *) printf 'TaskWiz has no portable package for this platform.\n' >&2; exit 1 ;;
esac

version=${1#v}
archive="taskwiz-$version-$target.tar.gz"
release="https://github.com/BatchRouter/TaskWiz/releases/download/$1"
bin_dir=${XDG_BIN_HOME:-${HOME:?Set HOME or XDG_BIN_HOME}/.local/bin}
case "$bin_dir" in
    /*) ;;
    *) printf 'The installation directory must be an absolute path.\n' >&2; exit 1 ;;
esac

download() {
    curl -q --proto '=https' --proto-redir '=https' --fail --silent --show-error \
        --location --retry 3 --output "$1" "$2"
}

scratch=$(mktemp -d "${TMPDIR:-/tmp}/taskwiz-install.XXXXXXXX")
transaction=
updated=
cleanup() {
    status=$?
    trap - 0
    set +e
    if [ -n "$transaction" ]; then
        keep_transaction=false
        for name in $updated; do
            previous="$transaction/$name.old"
            if [ -e "$previous" ] || [ -L "$previous" ]; then
                mv -f "$previous" "$bin_dir/$name" || keep_transaction=true
            else
                rm -f "$bin_dir/$name" || keep_transaction=true
            fi
        done
        if "$keep_transaction"; then
            printf 'Could not restore the installation. Installer files remain in %s.\n' "$transaction" >&2
        else
            rm -rf "$transaction"
        fi
    fi
    rm -rf "$scratch"
    exit "$status"
}
trap cleanup 0
trap 'exit 1' HUP INT TERM
download "$scratch/SHA256SUMS" "$release/SHA256SUMS"

digest=$(awk -v archive="$archive" '$2 == archive { print $1 }' "$scratch/SHA256SUMS")
case "$digest" in
    ''|*[!0-9a-f]*) printf 'Invalid or missing checksum for %s.\n' "$archive" >&2; exit 1 ;;
esac
if [ "${#digest}" -ne 64 ]; then
    printf 'Invalid checksum for %s.\n' "$archive" >&2
    exit 1
fi

download "$scratch/$archive" "$release/$archive"
if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum < "$scratch/$archive")
elif command -v shasum >/dev/null 2>&1; then
    actual=$(shasum -a 256 < "$scratch/$archive")
else
    printf 'Install sha256sum or shasum to verify the download.\n' >&2
    exit 1
fi
if [ "${actual%% *}" != "$digest" ]; then
    printf 'Checksum mismatch for %s.\n' "$archive" >&2
    exit 1
fi

binaries="twz taskwiz"
for name in $binaries; do
    tar -xzf "$scratch/$archive" -C "$scratch" "$name"
    if [ "$("$scratch/$name" --version)" != "taskwiz $version" ]; then
        printf 'The downloaded %s did not report taskwiz %s.\n' "$name" "$version" >&2
        exit 1
    fi
    if [ -d "$bin_dir/$name" ]; then
        printf 'The installation destination %s is a directory.\n' "$bin_dir/$name" >&2
        exit 1
    fi
done
mkdir -p "$bin_dir"
install_lock="$bin_dir/.taskwiz-install"
if ! mkdir "$install_lock"; then
    printf 'Could not stage TaskWiz in %s. Check whether another install is running.\n' "$install_lock" >&2
    exit 1
fi
transaction=$install_lock
for name in $binaries; do
    staged="$transaction/$name"
    cp "$scratch/$name" "$staged"
    chmod 755 "$staged"
    destination="$bin_dir/$name"
    if [ -e "$destination" ] || [ -L "$destination" ]; then
        cp -pP "$destination" "$transaction/$name.old"
    fi
done
for name in $binaries; do
    updated="$updated $name"
    mv -f "$transaction/$name" "$bin_dir/$name"
done
updated=
for name in $binaries; do
    printf 'Installed %s\n' "$bin_dir/$name"
done
