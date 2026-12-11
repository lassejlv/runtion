#!/usr/bin/env bash
# Assemble Runtion.app for one target, sign it with Developer ID (hardened runtime, secure
# timestamp), notarize and staple it, then build the signed, notarized DMG and the ZIP from the
# stapled app. Without Apple credentials (APPLE_SIGN_IDENTITY unset) it makes an ad hoc build,
# unless APPLE_REQUIRE_SIGNING=1.
#
# Usage: packaging/macos-package.sh <target> <version> <out dir>
set -euo pipefail
cd "$(dirname "$0")/.."

target=${1:?target}
version=${2:?version}
out=${3:?out dir}
identity=${APPLE_SIGN_IDENTITY:--}
if [[ "${APPLE_REQUIRE_SIGNING:-0}" == 1 && "$identity" == - ]]; then
    echo "Developer ID signing credentials are required for a release." >&2
    exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/Runtion.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$out"
cp "target/$target/release/runtion" "$app/Contents/MacOS/runtion"
sed "s/VERSION/$version/g" packaging/Info.plist > "$app/Contents/Info.plist"
mkdir -p "$work/Runtion.iconset"
for s in 16 32 128 256 512; do
    sips -z $s $s packaging/icon.png --out "$work/Runtion.iconset/icon_${s}x${s}.png" >/dev/null
    sips -z $((s * 2)) $((s * 2)) packaging/icon.png --out "$work/Runtion.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$work/Runtion.iconset" -o "$app/Contents/Resources/Runtion.icns"

if [[ "$identity" == - ]]; then
    echo "Signing ad hoc (no Developer ID credentials)…"
    codesign --force --sign - --timestamp=none "$app"
else
    [[ "${APPLE_TEAM_ID:-}" =~ ^[A-Z0-9]{10}$ ]] || { echo "APPLE_TEAM_ID is required." >&2; exit 1; }
    args=(--force --sign "$identity" --options runtime --timestamp)
    [[ -n "${APPLE_SIGNING_KEYCHAIN:-}" ]] && args+=(--keychain "$APPLE_SIGNING_KEYCHAIN")
    echo "Signing with Developer ID for team ${APPLE_TEAM_ID}…"
    codesign "${args[@]}" "$app/Contents/MacOS/runtion"
    codesign "${args[@]}" "$app"
    details=$(codesign --display --verbose=4 "$app" 2>&1)
    [[ "$details" == *"Authority=Developer ID Application:"* && "$details" == *"TeamIdentifier=$APPLE_TEAM_ID"* &&
       "$details" == *"(runtime)"* && "$details" == *"Timestamp="* ]] \
        || { echo "Developer ID, team, hardened runtime or timestamp check failed." >&2; exit 1; }
fi
codesign --verify --deep --strict --verbose=2 "$app"

notarize=0
[[ "$identity" != - && -n "${APPLE_NOTARY_KEY:-}" ]] && notarize=1
if [[ $notarize == 1 ]]; then
    ditto -c -k --keepParent "$app" "$work/notarize.zip"
    packaging/macos-notarize.sh "$work/notarize.zip"
    xcrun stapler staple "$app"
    xcrun stapler validate "$app"
    spctl --assess --type execute --verbose=2 "$app"
fi

# The ZIP is made from the stapled app; the updater installs this one.
zip="$out/Runtion-$version-$target.zip"
ditto -c -k --keepParent "$app" "$zip"
cp "$zip" "$out/runtion-$target.app.zip"

dmg="$out/Runtion-$version-$target.dmg"
mkdir -p "$work/dmg"
ditto "$app" "$work/dmg/Runtion.app"
ln -s /Applications "$work/dmg/Applications"
hdiutil create -volname Runtion -srcfolder "$work/dmg" -ov -format UDZO "$dmg" >/dev/null
if [[ "$identity" != - ]]; then
    codesign --force --sign "$identity" --timestamp ${APPLE_SIGNING_KEYCHAIN:+--keychain "$APPLE_SIGNING_KEYCHAIN"} "$dmg"
    codesign --verify --strict --verbose=2 "$dmg"
fi
if [[ $notarize == 1 ]]; then
    packaging/macos-notarize.sh "$dmg"
fi

(cd "$out" && shasum -a 256 "runtion-$target.app.zip" > "runtion-$target.app.zip.sha256")
ls -la "$out"
for f in "$zip" "$dmg" "$out/runtion-$target.app.zip" "$out/runtion-$target.app.zip.sha256"; do
    [[ -s "$f" ]] || { echo "Missing $f" >&2; exit 1; }
done
