# Desarrollo y compilación desde fuente

Sustain-AFC está escrito en **Rust (edición 2024, MSRV 1.89)** con **GTK4 (`>= 4.18`)**, **GStreamer** y **SQLite**.

## Dependencias en Debian 13 (Trixie)

Instale la cadena de herramientas de Rust (`rustup` o paquetes del sistema) y las bibliotecas de desarrollo:

```bash
sudo apt update
sudo apt install build-essential pkg-config git gettext \
  libgtk-4-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly \
  libsqlite3-dev libsecret-1-dev libavahi-client-dev avahi-daemon
```

## Clonar y compilar

```bash
git clone https://github.com/Tylosaurus-AFC/Sustain-AFC.git
cd Sustain-AFC
cargo build --release -p sustain-app
```

El binario resultante queda en `target/release/sustain-app`.

## Pruebas y verificación de calidad

El espacio de trabajo rechaza `unsafe` (`unsafe_code = "deny"`, salvo los tres envoltorios auditados en `Cargo.toml`) y exige `clippy` limpio:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
```

Para iterar rápido sobre un solo crate:

```bash
cargo test -p sustain-ipod
cargo clippy -p sustain-ui-gtk --all-targets
```

## Compilar este libro (mdBook)

Si tiene instalado `mdbook`:

```bash
mdbook build docs/es
mdbook build docs/en
```

La salida HTML se genera en `docs/es/book/` y `docs/en/book/`.
