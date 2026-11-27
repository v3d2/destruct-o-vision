#!/usr/bin/env bash
# Build a Linux x86-64 AppImage locally using Docker. No GitHub access needed.
# Outputs the AppImage, checksum, build metadata, and release notes in dist/.
set -euo pipefail
cd "$(dirname "$0")/.."

[[ $(uname -sm) == 'Linux x86_64' ]] || { echo 'Build on x86-64 Linux.' >&2; exit 1; }
for tool in docker python3 git tar; do
    command -v "$tool" >/dev/null || { echo "Install $tool first." >&2; exit 1; }
done
docker info >/dev/null
toolchain=$(python3 -c 'import tomllib; print(tomllib.load(open("rust-toolchain.toml", "rb"))["toolchain"]["channel"])')
commit=$(git rev-parse HEAD)
dirty=false
[[ -z $(git status --porcelain) ]] || dirty=true
mkdir -p dist
snapshot=$(mktemp -d)
trap 'rm -rf "$snapshot"' EXIT
# Copy only build inputs, including local changes. Never mount the working
# repository, credentials, host target/, or .git into the build container.
git ls-files --cached --others --exclude-standard -z -- \
    Cargo.toml Cargo.lock rust-toolchain.toml rustfmt.toml crates scripts \
    packaging examples LICENSE LICENSE-MIT \
    | tar --null --verbatim-files-from --ignore-failed-read -T - -cf - \
    | tar -xf - -C "$snapshot"

image=destructovision-appimage-builder
docker build --platform linux/amd64 --build-arg "RUST_VERSION=$toolchain" \
    -t "$image" packaging/linux
docker run --rm --platform linux/amd64 \
    --mount "type=bind,src=$snapshot,dst=/source,readonly" \
    --mount "type=bind,src=$PWD/dist,dst=/out" \
    --mount type=volume,src=destructovision-appimage-cache,dst=/cache \
    -e "DOV_BUILD_COMMIT=$commit" -e "DOV_BUILD_DIRTY=$dirty" \
    -e "LOCAL_UID=$(id -u)" -e "LOCAL_GID=$(id -g)" "$image"
docker build --platform linux/amd64 -f packaging/linux/Dockerfile.smoke \
    -t destructovision-appimage-smoke packaging/linux
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
artifact="Destruct-O-Vision-$version-x86_64.AppImage"
docker run --rm --platform linux/amd64 \
    --mount "type=bind,src=$PWD/dist,dst=/out,readonly" \
    destructovision-appimage-smoke "/out/$artifact"
python3 - "dist/$artifact.build.json" <<'PY'
import json, pathlib, sys
path = pathlib.Path(sys.argv[1])
metadata = json.loads(path.read_text())
metadata['smoke_test_passed'] = True
path.write_text(json.dumps(metadata, indent=2) + '\n')
PY
echo "Ready: dist/$artifact"
