# Linux releases from Arch

Prerequisites: Docker with access to its daemon, Git, Python 3.11+, and GitHub CLI (`gh`) for uploading. Builds are x86-64 only. Docker downloads a Debian 12 environment and the repository's pinned Rust toolchain; no Rust installation on Arch is needed.

```sh
scripts/package-linux.sh
```

The first build downloads dependencies and takes longer. Later builds reuse the local Docker image and `destructovision-appimage-cache` volume. The builder sees a snapshot of build inputs, not your `.git`, credentials, or Arch build artifacts. Build outputs appear in `dist/`, owned by your user. The script also runs a clean Debian 12 smoke test without system GStreamer. Failure leaves the package ineligible for release.

For a release, choose an unused version, update the workspace version and its entries in `Cargo.lock` (for example with `cargo update --workspace` if Rust is installed), commit all changes, then create a matching tag. Build from that clean commit. Existing upstream tags such as `v0.1.9` must not be moved:

```sh
# Linux build 1 of upstream 0.1.9, after committing the version and code changes.
git tag v0.1.9-linux.1
scripts/package-linux.sh
scripts/release-linux.sh --check v0.1.9-linux.1
git push origin v0.1.9-linux.1
gh auth login
scripts/release-linux.sh v0.1.9-linux.1
```

The release command targets `hacklab01/destruct-o-vision` explicitly. Use package versions such as `0.1.9-linux.1`: this identifies Linux build 1 of upstream 0.1.9. The release title is “Destruct-O-Vision 0.1.9 — unofficial Linux build 1,” and the notes credit upstream. Increment the Linux build number for another build of the same upstream version.

The command checks the version, local tag, source commit, clean build, smoke result and checksum. Publishing also verifies the remote tag. It creates a draft with the AppImage, checksum and installation instructions from `release-notes.md`; review the draft and publish it on GitHub. It never creates tags, pushes commits, overwrites assets or builds macOS.

Before publishing, launch the AppImage on your Arch desktop and check rendering, file dialogs, playback, recording and your camera. These checks need an interactive desktop/device and cannot be certified by the container smoke test. Add actual desktop testing results to the draft notes.

The AppImage uses the host GPU driver, desktop session/portal and audio configuration. Application libraries and selected GStreamer plugins are bundled. It preserves command-line relative paths and sets `DOV_HOME` to `~/Documents/Destruct-O-Vision` unless you already set it.

Tool downloads and the Debian base image are checksum pinned in `Dockerfile`. If upstream replaces a continuous tool release, a fresh build deliberately fails checksum verification; review the new release and update its hash. Debian security packages are resolved when rebuilding the image. To refresh them, run `docker build --no-cache --build-arg RUST_VERSION=1.99 -t destructovision-appimage-builder packaging/linux`, substituting the version from `rust-toolchain.toml` if it changes.

Run release-command tests without uploading anything with `python3 packaging/linux/test-release.py`.

License texts, native dependency versions/source references and the exact application source snapshot are inside the AppImage under `usr/share/doc/destructovision`. GStreamer helper tools are included for packaging diagnostics.
