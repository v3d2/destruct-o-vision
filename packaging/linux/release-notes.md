Unofficial Linux x86-64 build of [Destruct-O-Vision](https://github.com/bradbrok/destruct-o-vision), based on upstream **v@UPSTREAM_VERSION@**. The original application is developed by [bradbrok and upstream contributors](https://github.com/bradbrok/destruct-o-vision/graphs/contributors).

This fork adds Linux support and AppImage packaging. Package version: **@VERSION@**. For other builds, including macOS, check the [original repository](https://github.com/bradbrok/destruct-o-vision) and its [releases](https://github.com/bradbrok/destruct-o-vision/releases).

### Requirements

- A 64-bit Intel/AMD Linux desktop with **glibc 2.36 or newer**. Built on Debian 12; older systems and musl-based systems such as Alpine are unsupported. Other distributions need equivalent system components; packaging checks are described below.
- A working **Vulkan graphics driver** for your GPU, and an X11 or Wayland desktop session. Install your distribution's Mesa Vulkan driver or NVIDIA driver as appropriate. GPU drivers are provided by your system.
- A running desktop D-Bus session and **xdg-desktop-portal**, with a portal backend for your desktop, for file dialogs.
- ALSA runtime/configuration for audio input; your desktop's PipeWire or PulseAudio setup can provide audio devices.
- Working **FUSE** support to mount the AppImage, or use the extraction method below. This AppImage embeds a static runtime and does not require `libfuse2`.

GStreamer, common movie decoders, camera support, H.264 and ProRes software encoders are bundled. You do **not** need to install GStreamer or Rust.

Typical system packages (GPU drivers and desktop portal backend depend on your system):

```sh
# Debian 12
sudo apt install fuse3 libasound2 libasound2-plugins xdg-desktop-portal
# Ubuntu 24.04+
sudo apt install fuse3 libasound2t64 libasound2-plugins xdg-desktop-portal
# Arch Linux
sudo pacman -S fuse3 alsa-lib alsa-plugins xdg-desktop-portal
```

### Run

Download the AppImage and its `.sha256` file into the same folder:

```sh
sha256sum -c Destruct-O-Vision-@VERSION@-x86_64.AppImage.sha256
chmod +x Destruct-O-Vision-@VERSION@-x86_64.AppImage
./Destruct-O-Vision-@VERSION@-x86_64.AppImage
```

Without FUSE (no root or installation required):

```sh
./Destruct-O-Vision-@VERSION@-x86_64.AppImage --appimage-extract
./squashfs-root/AppRun
```

Patches, captures and user modules are stored in `~/Documents/Destruct-O-Vision`. Set `DOV_HOME` to use another folder. Camera access requires permission to access your `/dev/video*` device.

### Packaging checks

The build verifies bundled library resolution, module validation, and GStreamer discovery, H.264/ProRes encoding and decoding in a Debian 12 container without system GStreamer installed. These checks do not certify every distribution or graphics driver. A desktop check is still needed for GPU rendering, file dialogs and physical cameras.

Built from commit `@COMMIT@`. Source and build scripts: [@REPO@](https://github.com/@REPO@/tree/@COMMIT@). Bundled dependency source references and license notices are included inside the AppImage under `usr/share/doc/destructovision`.
