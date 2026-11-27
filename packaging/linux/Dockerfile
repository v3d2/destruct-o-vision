FROM debian:12-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e

ARG RUST_VERSION
ENV DEBIAN_FRONTEND=noninteractive \
    RUSTUP_HOME=/opt/rustup \
    CARGO_HOME=/opt/cargo \
    PATH=/opt/cargo/bin:/opt/tools:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential ca-certificates curl file git python3 pkg-config cmake \
    patchelf squashfs-tools desktop-file-utils libasound2-dev libudev-dev \
    libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
    gstreamer1.0-tools gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
    gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly gstreamer1.0-libav \
    && rm -rf /var/lib/apt/lists/*

RUN curl -fsSL https://static.rust-lang.org/rustup/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init -o /tmp/rustup-init \
    && curl -fsSL https://static.rust-lang.org/rustup/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init.sha256 -o /tmp/rustup-init.sha256 \
    && cd /tmp && sha256sum -c rustup-init.sha256 \
    && chmod +x rustup-init \
    && ./rustup-init -y --profile minimal --default-toolchain "$RUST_VERSION" \
    && rm rustup-init rustup-init.sha256

# The continuous upstream URLs can change; a checksum mismatch fails closed.
# Update these hashes deliberately when upgrading the packaging tools.
RUN mkdir -p /opt/tools && cd /opt/tools \
    && curl -fsSL https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage -o linuxdeploy.AppImage \
    && echo 'df908b19f1ed1cdafa79508d415aa12d6c56ce4d56d4149aa8c09286718706e5  linuxdeploy.AppImage' | sha256sum -c - \
    && curl -fsSL https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/continuous/linuxdeploy-plugin-appimage-x86_64.AppImage -o appimage-plugin.AppImage \
    && echo '49d6a17160675a6bd1781699aae6bdf7692d98552e02a3671d2183d10547842e  appimage-plugin.AppImage' | sha256sum -c - \
    && curl -fsSL https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gstreamer/432af639725bc8b99df12351e86bb2e8a6b3585f/linuxdeploy-plugin-gstreamer.sh -o linuxdeploy-plugin-gstreamer.sh \
    && echo 'd1cf90701047aa9583c274bb66dd82db352255374fbfb8f3c4c89a05fe23bce0  linuxdeploy-plugin-gstreamer.sh' | sha256sum -c - \
    && chmod +x *.AppImage *.sh \
    && curl -fsSL https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64 -o runtime-x86_64 \
    && echo '617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46  runtime-x86_64' | sha256sum -c - \
    && ./linuxdeploy.AppImage --appimage-extract >/dev/null \
    && mv squashfs-root linuxdeploy \
    && ./appimage-plugin.AppImage --appimage-extract >/dev/null \
    && mv squashfs-root appimage-plugin \
    && ln -s /opt/tools/appimage-plugin/AppRun linuxdeploy-plugin-appimage \
    && rm *.AppImage

RUN curl -fsSL https://raw.githubusercontent.com/AppImage/type2-runtime/fedfad51acc2860b2916a1eef32ba4a500ff31ef/LICENSE -o /opt/tools/runtime-LICENSE \
    && curl -fsSL https://raw.githubusercontent.com/linuxdeploy/linuxdeploy/07333c6e942c7d71782b66be924c5d867f9dfdfc/LICENSE.txt -o /opt/tools/launcher-LICENSE

# rusty_link generates C bindings with bindgen during compilation.
RUN apt-get update && apt-get install -y --no-install-recommends libclang-dev shellcheck \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build
ENTRYPOINT ["bash", "/source/packaging/linux/build-in-container.sh"]
