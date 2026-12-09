# Development and Building from Source

Sustain-AFC is written in **Rust (edition 2024, MSRV 1.89)** with **GTK4 (`>= 4.18`)**, **GStreamer**, and **SQLite**.

## Dependencies on Debian 13 (Trixie)

```bash
sudo apt update
sudo apt install build-essential pkg-config git gettext \
  libgtk-4-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly \
  libsqlite3-dev libsecret-1-dev libavahi-client-dev avahi-daemon
```

## Clone, Build, and Test

```bash
git clone https://github.com/Tylosaurus-AFC/Sustain-AFC.git
cd Sustain-AFC
cargo build --release -p sustain-app
cargo test --workspace
cargo clippy --workspace --all-targets
```

## Build This Book (mdBook)

```bash
mdbook build docs/en
mdbook build docs/es
```
