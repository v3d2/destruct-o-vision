#!/usr/bin/env bash
set -euo pipefail
cp -a /source/. /build/
export CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target
# Do not install clippy/rustfmt just to package the app.
toolchain=$(python3 -c 'import tomllib; print(tomllib.load(open("rust-toolchain.toml", "rb"))["toolchain"]["channel"])')
export RUSTUP_TOOLCHAIN="$toolchain"
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || { echo 'Invalid version.' >&2; exit 1; }
name="Destruct-O-Vision-$version-x86_64.AppImage"
# Do not overwrite the previous successful package on a failed build.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/AppDir"
mkdir -p "$app/usr/bin" "$app/usr/share/applications" \
    "$app/usr/share/icons/hicolor/256x256/apps" "$app/usr/share/doc/destructovision"
doc="$app/usr/share/doc/destructovision"
cargo build --release --locked -p dov-app
install -m755 "$CARGO_TARGET_DIR/release/destructovision" "$app/usr/bin/"
install -m644 packaging/linux/destructovision.desktop "$app/usr/share/applications/"
install -m644 packaging/macos/AppIcon.png "$app/usr/share/icons/hicolor/256x256/apps/destructovision.png"
cp LICENSE LICENSE-MIT "$doc/"
cp /opt/tools/runtime-LICENSE /opt/tools/launcher-LICENSE "$doc/"
printf '%s\n' \
    'AppImage runtime source: https://github.com/AppImage/type2-runtime/tree/fedfad51acc2860b2916a1eef32ba4a500ff31ef' \
    'AppRun launcher source: https://github.com/linuxdeploy/linuxdeploy/tree/07333c6e942c7d71782b66be924c5d867f9dfdfc' \
    >"$doc/APPIMAGE_SOURCES.txt"
python3 -I scripts/third_party_licenses.py x86_64-unknown-linux-gnu >"$doc/THIRD_PARTY_LICENSES.txt"
cp -a examples/modules "$doc/example-modules"
# Include the exact app source/build inputs with the binary.
tar -czf "$doc/source.tar.gz" -C /source .
printf '%s\n' "$DOV_BUILD_COMMIT" >"$doc/SOURCE_COMMIT"

# Select plugins rather than dragging every optional GUI/network backend in.
plugins="$work/plugins"
helpers="$work/helpers"
mkdir -p "$plugins" "$helpers"
for plugin in coreelements app playback typefindfunctions videoconvertscale \
    videorate videofilter video4linux2 jpeg png isomp4 matroska avi \
    videoparsersbad libav x264 openh264 audioconvert audioresample \
    audioparsers rawparse ogg theora vorbis opus vpx deinterlace encoding videotestsrc; do
    cp "/usr/lib/x86_64-linux-gnu/gstreamer-1.0/libgst$plugin.so" "$plugins/"
done
cp /usr/lib/x86_64-linux-gnu/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner "$helpers/"
install -m755 /usr/bin/gst-inspect-1.0 /usr/bin/gst-launch-1.0 "$app/usr/bin/"

export GSTREAMER_PLUGINS_DIR="$plugins" GSTREAMER_HELPERS_DIR="$helpers"
export LINUXDEPLOY=/opt/tools/linuxdeploy/AppRun
export ARCH=x86_64 LINUXDEPLOY_OUTPUT_VERSION="$version"
# linuxdeploy normally expects these font libraries on the host, but FFmpeg's
# bundled filters link to them even for an encoding pipeline without text.
font_libraries=()
for library in harfbuzz fontconfig freetype fribidi; do
    suffix=0
    [[ $library != freetype ]] || suffix=6
    [[ $library != fontconfig ]] || suffix=1
    font_libraries+=(--library "/usr/lib/x86_64-linux-gnu/lib$library.so.$suffix")
done
"$LINUXDEPLOY" --appdir "$app" "${font_libraries[@]}" --plugin gstreamer
# The optional PTP helper is deliberately absent; sourcing this hook must
# still succeed when its final conditional finds no helper.
printf '\ntrue\n' >>"$app/apprun-hooks/linuxdeploy-plugin-gstreamer.sh"
sed "s/@VERSION@/$version/g" packaging/linux/data-home.sh >"$app/apprun-hooks/data-home.sh"
python3 packaging/linux/native-notices.py "$app"
export LDAI_OUTPUT="$work/$name" LDAI_NO_APPSTREAM=1
export LDAI_RUNTIME_FILE=/opt/tools/runtime-x86_64
"$LINUXDEPLOY" --appdir "$app" --output appimage

python3 - "$version" "$work/$name" <<'PY'
import hashlib, json, os, pathlib, sys
version, filename = sys.argv[1:]
artifact = pathlib.Path(filename)
digest = hashlib.file_digest(artifact.open('rb'), 'sha256').hexdigest()
metadata = dict(version=version, commit=os.environ['DOV_BUILD_COMMIT'],
                dirty=os.environ['DOV_BUILD_DIRTY'] == 'true', arch='x86_64',
                baseline='Debian 12 / glibc 2.36', sha256=digest, artifact=artifact.name)
artifact.with_suffix('.AppImage.build.json').write_text(json.dumps(metadata, indent=2) + '\n')
artifact.with_suffix('.AppImage.sha256').write_text(f'{digest}  {artifact.name}\n')
notes = pathlib.Path('packaging/linux/release-notes.md').read_text()
for key, value in dict(VERSION=version, UPSTREAM_VERSION=version.split('-linux.', 1)[0],
                       COMMIT=metadata['commit'], REPO='hacklab01/destruct-o-vision').items():
    notes = notes.replace(f'@{key}@', value)
artifact.with_suffix('.AppImage.notes.md').write_text(notes)
PY
for output in "$work/$name"*; do
    install -m644 "$output" "/out/$(basename "$output")"
    chown "$LOCAL_UID:$LOCAL_GID" "/out/$(basename "$output")"
done
chmod +x "/out/$name"
echo "Built /out/$name"
