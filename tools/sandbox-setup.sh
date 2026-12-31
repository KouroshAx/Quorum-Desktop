#!/bin/sh
# How the Rust code was compile-checked inside a Linux sandbox that had no Rust installed.
# (The real target is Windows; this only proves the Rust compiles, it cannot run the app.)
#
# 1. System libraries cpal, opus and the Tauri web view need:
apt-get install -y libasound2-dev libopus-dev pkg-config build-essential libssl-dev git \
  libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev

# 2. A Rust toolchain without rustup (only conda-forge was reachable): micromamba -> rust, cmake
#    mkdir mm && curl -L https://conda.anaconda.org/conda-forge/linux-64/<micromamba package>.tar.bz2 | tar xj -C mm
#    MAMBA_ROOT_PREFIX=/tmp/mamba ./mm/bin/micromamba create -y -n rs -c conda-forge rust cmake pkg-config
#    export PATH=/tmp/mamba/envs/rs/bin:$PATH

# 3. Make cargo use the system pkg-config (the conda one cannot see /usr/lib):
export PKG_CONFIG=/usr/bin/pkg-config
export PKG_CONFIG_PATH=/usr/lib/x86_64-linux-gnu/pkgconfig:/usr/share/pkgconfig

# 4. Check the app. A full build from nothing takes ~15 minutes, and single tool calls were limited to
#    300 seconds, so run it detached and poll:
#    cd src-tauri && setsid nohup sh -c 'cargo check > /tmp/check.log 2>&1; echo DONE-$? >> /tmp/check.log' </dev/null &
#    tail /tmp/check.log
