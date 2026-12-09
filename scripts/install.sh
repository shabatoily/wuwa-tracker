#!/bin/sh
set -eu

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
release_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
bin_dir="$HOME/.wuwa-tracker/bin"

for binary do
    if [ ! -f "$release_dir/$binary" ]; then
        printf 'Release executable is missing: %s\n' "$release_dir/$binary" >&2
        exit 1
    fi
done

mkdir -p "$bin_dir"
for binary do
    destination="$bin_dir/$binary"
    if [ -e "$destination" ] || [ -L "$destination" ]; then
        printf 'Already exists: %s\n' "$destination"
    else
        install -m 0755 "$release_dir/$binary" "$destination"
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
