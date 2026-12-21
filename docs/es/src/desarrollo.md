# Desarrollo y compilación desde fuente

Sustain-AFC usa Rust (edición 2024; MSRV declarado: 1.89), GTK4 ≥ 4.18, GStreamer y SQLite. Instala **rustup** y la versión **1.95.0**, fijada en `rust-toolchain.toml`, ya que el Rust de Debian 13 puede ser anterior al requerido.

## Dependencias en Debian 13 (amd64)

```bash
sudo apt update
sudo apt install build-essential pkg-config git gettext curl ca-certificates \
  libgtk-4-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  libdiscid-dev libclang-dev xvfb xauth dbus-x11 libglib2.0-bin python3 \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
  gstreamer1.0-plugins-bad gstreamer1.0-libav ffmpeg avahi-utils espeak-ng playerctl
```

## Compilar con la identidad pública

Con `rustup` instalado:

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

El paquete Cargo es `sustain-app` y su binario es **`target/release/sustain`**. El paquete Debian instala el lanzador `sustain-afc`. `--local-scope` aísla la configuración, la base y las cachés en el directorio de trabajo. Usa música de prueba: el aislamiento no crea copias del audio.

Para generar el paquete público sin instalarlo:

```bash
sudo apt install dpkg-dev
SUSTAIN_DEB_OUTPUT="$PWD/target/deb" bash packaging/deb/hacer-deb-publico.sh "$PWD"
```

La salida queda en `target/deb/sustain-afc/`. La versión Rust `1.0.0-beta.1` se representa como `1.0.0~beta.1` en Debian.

## Pruebas y calidad

El workspace rechaza `unsafe`, salvo excepciones explícitas en los límites FFI de HashAB, i18n y prioridad del runtime. Ejecuta las pruebas GTK con pantalla y bus de sesión aislados:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
GDK_BACKEND=x11 GDK_DISABLE=gl GSK_RENDERER=cairo xvfb-run -a dbus-run-session -- cargo test --workspace --locked --no-fail-fast
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --locked --no-deps --document-private-items
```

## Compilar el libro

Con `mdbook` instalado:

```bash
mdbook build docs/es
mdbook build docs/en
```

La salida queda en `docs/es/book/` y `docs/en/book/`.
