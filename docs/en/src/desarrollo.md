# Development and Building from Source

Sustain-AFC uses Rust (edition 2024; declared MSRV: 1.89), GTK4 ≥ 4.18, GStreamer, and SQLite. Use **rustup** and **1.95.0**, pinned in `rust-toolchain.toml`; Debian 13's Rust package may be older than required.

## Dependencies on Debian 13 (amd64)

```bash
sudo apt update
sudo apt install build-essential pkg-config git gettext curl ca-certificates \
  libgtk-4-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  libdiscid-dev libclang-dev xvfb xauth dbus-x11 libglib2.0-bin python3 \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
  gstreamer1.0-plugins-bad gstreamer1.0-libav ffmpeg avahi-utils espeak-ng playerctl
```

## Build with the public identity

With rustup installed:

```bash
git clone https://github.com/Tylosaurus-AFC/Sustain-AFC.git
cd Sustain-AFC
rustup toolchain install 1.95.0 --component rustfmt --component clippy
export SUSTAIN_APP_ID=io.github.tylosaurus_afc.SustainAFC
export SUSTAIN_APP_NAME=Sustain-AFC
export SUSTAIN_BINARY_NAME=sustain-afc
export SUSTAIN_XDG_NAME=sustain-afc
export SUSTAIN_MPRIS_BUS_NAME=org.mpris.MediaPlayer2.sustain_afc
cargo build --release --locked -p sustain-app
mkdir -p prueba-local
(cd prueba-local && ../target/release/sustain --local-scope)
```

The Cargo package is `sustain-app`; its binary is **`target/release/sustain`**. The Debian package installs the `sustain-afc` launcher. `--local-scope` isolates settings, database, and caches in the working directory. Use test audio files: isolation does not copy the audio.

To build the public package without installing it:

```bash
sudo apt install dpkg-dev
SUSTAIN_DEB_OUTPUT="$PWD/target/deb" bash packaging/deb/hacer-deb-publico.sh "$PWD"
```

Output is in `target/deb/sustain-afc/`. Rust version `1.0.0-beta.1` becomes `1.0.0~beta.1` in Debian.

## Tests and quality checks

The workspace denies `unsafe` except for explicit FFI boundaries in HashAB, i18n, and runtime priority. Isolate the display and session bus for GTK tests:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
GDK_BACKEND=x11 GDK_DISABLE=gl GSK_RENDERER=cairo xvfb-run -a dbus-run-session -- cargo test --workspace --locked --no-fail-fast
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --locked --no-deps --document-private-items
```

## Build this book

With `mdbook` installed:

```bash
mdbook build docs/en
mdbook build docs/es
```

Output is in `docs/en/book/` and `docs/es/book/`.
