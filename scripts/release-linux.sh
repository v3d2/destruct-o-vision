#!/usr/bin/env bash
# Validate locally, then create a draft in this Linux fork. Never builds or tags.
# Usage: scripts/release-linux.sh [--check] v0.1.9-linux.1
set -euo pipefail
cd "$(dirname "$0")/.."
check=false
if [[ ${1:-} == --check ]]; then check=true; shift; fi
[[ $# == 1 && $1 =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || {
    echo 'Usage: scripts/release-linux.sh [--check] vVERSION' >&2; exit 1;
}
tag=$1
repo=hacklab01/destruct-o-vision
version=${tag#v}
title="Destruct-O-Vision $version — unofficial Linux build"
if [[ $version =~ ^(.+)-linux\.([0-9]+)$ ]]; then
    title="Destruct-O-Vision ${BASH_REMATCH[1]} — unofficial Linux build ${BASH_REMATCH[2]}"
fi
artifact="dist/Destruct-O-Vision-$version-x86_64.AppImage"
[[ -z $(git status --porcelain) ]] || { echo 'Commit your changes before releasing.' >&2; exit 1; }
commit=$(git rev-parse --verify "refs/tags/$tag^{commit}")
[[ $commit == "$(git rev-parse HEAD)" ]] || { echo 'Check out the tagged commit first.' >&2; exit 1; }
python3 - "$version" "$commit" "$artifact" <<'PY'
import hashlib, json, pathlib, sys, tomllib
version, commit, filename = sys.argv[1:]
artifact = pathlib.Path(filename)
metadata = json.loads(pathlib.Path(filename + '.build.json').read_text())
expected_version = tomllib.load(open('Cargo.toml', 'rb'))['workspace']['package']['version']
def require(condition, message):
    if not condition:
        raise SystemExit(message)
require(version == expected_version == metadata['version'], 'Tag, workspace and package versions must match.')
require(metadata['commit'] == commit and metadata['dirty'] is False, 'Rebuild from the clean tagged commit.')
require(metadata.get('smoke_test_passed') is True, 'Run scripts/package-linux.sh and pass its smoke test first.')
require(metadata['arch'] == 'x86_64' and metadata['artifact'] == artifact.name, 'Unexpected artifact.')
digest = hashlib.file_digest(artifact.open('rb'), 'sha256').hexdigest()
require(digest == metadata['sha256'], 'AppImage does not match build metadata.')
require(pathlib.Path(filename + '.sha256').read_text() == f'{digest}  {artifact.name}\n', 'Checksum file does not match.')
notes = pathlib.Path('packaging/linux/release-notes.md').read_text()
for key, value in dict(VERSION=version, UPSTREAM_VERSION=version.split('-linux.', 1)[0],
                       COMMIT=commit, REPO='hacklab01/destruct-o-vision').items():
    notes = notes.replace(f'@{key}@', value)
require(pathlib.Path(filename + '.notes.md').read_text() == notes, 'Release notes differ from the tagged template.')
print(f'Validated {artifact} from {commit}')
PY
if $check; then
    echo "Local checks passed. Publishing will verify the remote tag and create a draft in $repo."
    exit 0
fi
command -v gh >/dev/null || { echo 'Install GitHub CLI and run gh auth login.' >&2; exit 1; }
remote_commit=$(gh api "repos/$repo/commits/$tag" --jq .sha)
[[ $remote_commit == "$commit" ]] || { echo 'Push the matching tag to the fork first.' >&2; exit 1; }
# --verify-tag prevents gh from silently creating a tag at the default branch.
# gh release create refuses an existing release; no uploads use --clobber.
gh release create "$tag" --repo "$repo" --draft --verify-tag \
    --title "$title" \
    --notes-file "$artifact.notes.md" "$artifact" "$artifact.sha256"
