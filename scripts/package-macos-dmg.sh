#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 3 ]]; then
    echo "Usage: $0 <gui-binary> <version> <output.dmg>" >&2
    exit 2
fi

binary=$1
version=$2
output=$3
repo_root=$(cd "$(dirname "$0")/.." && pwd)
config="$repo_root/crates/wuwa-tracker-app/tauri.conf.json"
product=$(plutil -extract productName raw "$config")
identifier=$(plutil -extract identifier raw "$config")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

image="$work/image"
contents="$image/$product.app/Contents"
executable=wuwa-tracker
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m 0755 "$binary" "$contents/MacOS/$executable"

icon="$repo_root/crates/wuwa-tracker-app/icons/icon.png"
sips -s format icns "$icon" --out "$contents/Resources/AppIcon.icns" >/dev/null

plist="$contents/Info.plist"
plutil -create xml1 "$plist"
plutil -insert CFBundleIdentifier -string "$identifier" "$plist"
plutil -insert CFBundleName -string "$product" "$plist"
plutil -insert CFBundleDisplayName -string "$product" "$plist"
plutil -insert CFBundleExecutable -string "$executable" "$plist"
plutil -insert CFBundlePackageType -string APPL "$plist"
plutil -insert CFBundleShortVersionString -string "$version" "$plist"
plutil -insert CFBundleVersion -string "$version" "$plist"
plutil -insert CFBundleIconFile -string AppIcon.icns "$plist"
ln -s /Applications "$image/Applications"
hdiutil create -srcfolder "$image" -volname "$product" -format UDZO "$output"
