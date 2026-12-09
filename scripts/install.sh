#!/bin/sh
set -eu

download_release() {
    case "$(uname -s):$(uname -m)" in
        Darwin:arm64) platform=darwin-arm64 ;;
        Darwin:x86_64) platform=darwin-amd64 ;;
        Linux:x86_64) platform=linux-amd64 ;;
        *)
            printf '%s\n' 'No Wuwa Tracker release for this OS and architecture.' >&2
            exit 1
            ;;
    esac

    repository=https://github.com/shabatoily/wuwa-tracker
    latest=$(curl -fsSL --proto '=https' --proto-redir '=https' \
        -o /dev/null -w '%{url_effective}' "$repository/releases/latest")
    tag=${latest#"$repository/releases/tag/"}
    case "$tag" in
        *[!a-zA-Z0-9.+-]*)
            printf '%s\n' 'Could not determine the latest Wuwa Tracker release tag.' >&2
            exit 1
            ;;
        v[0-9]*) ;;
        *)
            printf '%s\n' 'Could not determine the latest Wuwa Tracker release tag.' >&2
            exit 1
            ;;
    esac

    package="wuwa-tracker-$tag-$platform"
    temporary_dir=$(mktemp -d)
    trap 'rm -rf "$temporary_dir"' EXIT
    archive="$temporary_dir/$package.tar.gz"
    printf 'Downloading Wuwa Tracker %s for %s\n' "$tag" "$platform"
    curl -fsSL --proto '=https' --proto-redir '=https' -o "$archive" \
        "$repository/releases/download/$tag/$package.tar.gz"

    for binary do
        tar -xOzf "$archive" "$package/$binary" > "$temporary_dir/$binary"
        if [ ! -s "$temporary_dir/$binary" ]; then
            printf 'Release executable is missing or empty: %s\n' "$binary" >&2
            exit 1
        fi
    done
}

case $#:${1-} in
    0:)
        set -- wuwa-tracker-cli
        ;;
    1:--with-gui)
        set -- wuwa-tracker-cli wuwa-tracker
        ;;
    1:-h|1:--help)
        printf '%s\n' 'Usage: ./install.sh [--with-gui]'
        exit 0
        ;;
    *)
        printf '%s\n' 'Usage: ./install.sh [--with-gui]' >&2
        exit 2
        ;;
esac

: "${HOME:?HOME is not set}"
bin_dir="$HOME/.wuwa-tracker/bin"
download_release "$@"

mkdir -p "$bin_dir"
for binary do
    destination="$bin_dir/$binary"
    if [ -e "$destination" ] || [ -L "$destination" ]; then
        printf 'Already exists: %s\n' "$destination"
    else
        install -m 0755 "$temporary_dir/$binary" "$destination"
        printf 'Installed: %s\n' "$destination"
    fi
done

case ":${PATH-}:" in
    *":$bin_dir:"*) ;;
    *)
        startup_file=
        shell=${SHELL-}
        case "${shell##*/}" in
            fish)
                printf '\n%s\n' 'Run this in fish to add the install folder to PATH:' \
                    'fish_add_path "$HOME/.wuwa-tracker/bin"'
                exit 0
                ;;
            zsh)
                startup_file='"${ZDOTDIR:-$HOME}/.zshrc"'
                ;;
            bash)
                if [ "$(uname -s)" = Darwin ]; then
                    startup_file='"$HOME/.bash_profile"'
                else
                    startup_file='"$HOME/.bashrc"'
                fi
                ;;
        esac

        path_command='export PATH="$HOME/.wuwa-tracker/bin:$PATH"'
        printf '\n%s\n' 'Run this to use Wuwa Tracker in the current terminal:' "$path_command"
        if [ -n "$startup_file" ]; then
            printf '\n%s\n' 'Run this once to keep the PATH setting in new terminal sessions:'
            printf '%s\n' "printf '\n%s\n' '$path_command' >> $startup_file"
        else
            printf '%s\n' 'To keep this setting, add the export line to your shell startup file.'
        fi
        ;;
esac
