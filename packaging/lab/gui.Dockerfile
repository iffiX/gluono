# The window program's build machine: Ubuntu 24.04 with WebKitGTK 4.1 and the
# other development files Tauri 2 links, a virtual display with a window
# manager to run the window under, and the MinGW compiler that checks the
# crates for Windows. The Rust toolchain is the host's, mounted at run time
# (gui_check.sh).
#
#   docker build -f gui.Dockerfile -t <tag> .
FROM ubuntu:24.04
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        build-essential pkg-config ca-certificates curl git \
        libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev \
        xvfb xauth openbox wmctrl xdotool x11-utils imagemagick \
        dbus dbus-x11 at-spi2-core fonts-noto-cjk \
        gcc-mingw-w64-x86-64 \
    && rm -rf /var/lib/apt/lists/*
CMD ["sleep", "infinity"]
