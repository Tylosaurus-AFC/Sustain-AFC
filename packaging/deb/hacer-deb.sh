#!/usr/bin/env bash
# Sustain300e: un empaquetador para las identidades privada y pública.
# Uso: hacer-deb.sh <repositorio> [privado|publico]. No instala el paquete.
set -euo pipefail
cd "${1:?Indica la raíz del repositorio}"
modo="${2:-privado}"
case "$modo" in
  privado)
    paquete=sustain300e
    ejecutable=sustain
    nombre=Sustain300e
    app_id=io.github.tylosaurus_afc.Sustain300e
    export SUSTAIN_MPRIS_BUS_NAME=org.mpris.MediaPlayer2.sustain
    version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | tr -d '\r' | head -1 | tr '-' '~')+300e$(date +%Y%m%d%H%M)"
    ;;
  publico)
    paquete=sustain-afc
    ejecutable=sustain-afc
    nombre=Sustain-AFC
    app_id=io.github.tylosaurus_afc.SustainAFC
    # Misma versión que el workspace (beta mientras haya validaciones físicas pendientes).
    version="${SUSTAIN_PUBLIC_VERSION:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | tr -d '\r' | head -1)}"
    version="$(printf '%s' "$version" | tr '-' '~')"
    export SUSTAIN_MPRIS_BUS_NAME=org.mpris.MediaPlayer2.sustain_afc
    ;;
  *) echo 'Modo esperado: privado o publico' >&2; exit 2;;
esac
dpkg --validate-version "$version"
[[ $(dpkg --print-architecture) == amd64 ]] || { echo 'Este paquete se valida para amd64' >&2; exit 2; }
export SUSTAIN_APP_ID="$app_id" SUSTAIN_APP_NAME="$nombre"
export SUSTAIN_BINARY_NAME="$paquete" SUSTAIN_XDG_NAME="$paquete"
export SUSTAIN_INSTALLED_LOCALE_DIR="/usr/lib/$paquete/locale"
# Wrapped integrado (WebKitGTK) solo en el paquete privado; el público abre el Wrapped en el navegador.
if [[ "$modo" == publico ]]; then
  cargo build --release --locked -p sustain-app --no-default-features --features optical
else
  cargo build --release --locked -p sustain-app
fi
# Cada identidad conserva su carpeta de salida.
salida="${SUSTAIN_DEB_OUTPUT:-/root/deb-${DESTINO:-sustain-build}}/$paquete"
mkdir -p "$salida"
salida="$(cd "$salida" && pwd)"
etapa="$(mktemp -d "$salida/.paquete-XXXXXX")"
trap 'rm -rf -- "$etapa"' EXIT
mkdir -p "$etapa/DEBIAN" "$etapa/usr/bin" "$etapa/usr/lib/$paquete" \
  "$etapa/usr/share/applications" "$etapa/usr/share/doc/$paquete" \
  "$etapa/usr/share/icons/hicolor/scalable/apps" "$etapa/usr/share/icons/hicolor/scalable/actions"
install -m755 target/release/sustain "$etapa/usr/lib/$paquete/$ejecutable"
mkdir -p "$etapa/usr/lib/$paquete/genius"
install -m644 tools/genius/*.py "$etapa/usr/lib/$paquete/genius/"
install -m755 tools/genius/genius_actualizar.sh "$etapa/usr/lib/$paquete/genius/"
install -m644 tools/genius/README.md "$etapa/usr/share/doc/$paquete/genius.md"
install -m755 "packaging/deb/$paquete-lanzar" "$etapa/usr/bin/$paquete"
install -m644 "packaging/deb/$app_id.desktop" "$etapa/usr/share/applications/"
install -m644 "data/icons/$app_id.svg" "$etapa/usr/share/icons/hicolor/scalable/apps/"
install -m644 data/icons/hicolor/scalable/actions/sustain300e-statistics-symbolic.svg \
  "$etapa/usr/share/icons/hicolor/scalable/actions/"
if [[ "$modo" == publico ]]; then
  mkdir -p "$etapa/usr/share/metainfo"
  install -m644 "data/$app_id.metainfo.xml" "$etapa/usr/share/metainfo/"
else
  # Ayudantes exclusivamente privados; la configuración local nunca entra al .deb.
  install -m755 packaging/deb/sustain300e-respaldo "$etapa/usr/lib/$paquete/respaldo"
  install -m755 packaging/deb/sustain300e-salud "$etapa/usr/lib/$paquete/salud"
  install -m755 herramientas-ipod/lista_streaming.py "$etapa/usr/lib/$paquete/lista-streaming"
  install -m755 herramientas-ipod/sonando_ahora.py "$etapa/usr/lib/$paquete/sonando-ahora"
  mkdir -p "$etapa/usr/lib/systemd/user" "$etapa/usr/lib/udev/rules.d"
  install -m644 packaging/deb/*.service packaging/deb/*.timer "$etapa/usr/lib/systemd/user/"
  install -m644 packaging/deb/70-sustain300e-ipod.rules "$etapa/usr/lib/udev/rules.d/"
  install -m644 packaging/deb/privado.env.example "$etapa/usr/share/doc/$paquete/"
fi
install -m644 LICENSE "$etapa/usr/share/doc/$paquete/copyright"
install -m644 THIRD-PARTY-LICENSES.md "$etapa/usr/share/doc/$paquete/"
mkdir -p "$etapa/usr/share/doc/$paquete/sustain-dsp" "$etapa/usr/share/doc/$paquete/sustain-hashab" "$etapa/usr/share/doc/$paquete/sustain-ipod"
install -m644 crates/dsp/LICENSE-MIT crates/dsp/LICENSE-APACHE crates/dsp/PROVENANCE.md \
  "$etapa/usr/share/doc/$paquete/sustain-dsp/"
install -m644 crates/hashab/vendor/hashab/LICENSE crates/hashab/PROVENANCE.md \
  "$etapa/usr/share/doc/$paquete/sustain-hashab/"
install -m644 crates/ipod/PROVENANCE.md "$etapa/usr/share/doc/$paquete/sustain-ipod/"
for po in po/*.po; do
  idioma="$(basename "$po" .po)"
  mkdir -p "$etapa/usr/lib/$paquete/locale/$idioma/LC_MESSAGES"
  msgfmt --check -o "$etapa/usr/lib/$paquete/locale/$idioma/LC_MESSAGES/sustain.mo" "$po"
done
# dpkg calcula las bibliotecas enlazadas y sus versiones mínimas reales.
mkdir -p "$etapa/debian"
printf 'Source: %s\nSection: sound\nPriority: optional\nMaintainer: Tylosaurus-AFC <Tylosaurus-AFC@users.noreply.github.com>\n\nPackage: %s\nArchitecture: amd64\nDescription: Music library and iPod manager\n' \
  "$paquete" "$paquete" > "$etapa/debian/control"
dependencias="$(cd "$etapa" && dpkg-shlibdeps -O -e"$etapa/usr/lib/$paquete/$ejecutable" | sed -n 's/^shlibs:Depends=//p')"
[[ -n "$dependencias" ]] || { echo 'No se pudieron calcular las dependencias' >&2; exit 1; }
rm -rf -- "$etapa/debian"
dependencias="$dependencias, python3, bash, coreutils, util-linux"
if [[ "$modo" == privado ]]; then
  dependencias="$dependencias, python3-gi, sqlite3, rsync, ffmpeg, sg3-utils, avahi-utils, libsecret-tools"
fi
cat > "$etapa/DEBIAN/control" <<EOF
Package: $paquete
Version: $version
Section: sound
Priority: optional
Architecture: amd64
Maintainer: Tylosaurus-AFC <Tylosaurus-AFC@users.noreply.github.com>
Homepage: https://github.com/Tylosaurus-AFC/Sustain-AFC
Depends: $dependencias, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, librsvg2-common
Recommends: ffmpeg, gstreamer1.0-libav, gstreamer1.0-plugins-bad, yt-dlp, ca-certificates
Suggests: fdkaac, avahi-daemon, avahi-utils, libsecret-tools, sg3-utils, espeak-ng, gvfs-backends, libglib2.0-bin, pulseaudio-utils, wireplumber, gstreamer1.0-tools, curl
Description: $nombre, music library, smart playlists and iPod manager
 Native GTK music library and player with optional iPod synchronization.
 Uses its own data and configuration directories; media files are read-only
 by default. Network and device features are optional.
EOF
cat > "$etapa/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
command -v update-desktop-database >/dev/null && update-desktop-database -q /usr/share/applications || true
exit 0
EOF
if [[ "$modo" == privado ]]; then
  # Conservar la automatización privada, ausente del paquete público.
  sed -i '$d' "$etapa/DEBIAN/postinst"
  cat >> "$etapa/DEBIAN/postinst" <<'EOF'
command -v udevadm >/dev/null && udevadm control --reload-rules && udevadm trigger --subsystem-match=block || true
systemctl --global enable sustain300e-respaldo.timer sustain300e-scrobble.timer sustain300e-salud.timer sustain300e-sonando.service >/dev/null 2>&1 || true
exit 0
EOF
fi
chmod 755 "$etapa/DEBIAN/postinst"
# No se activan servicios, reglas de acceso ni permisos de escritura en público.
archivo="$salida/${paquete}_${version}_amd64.deb"
# Sustain300e: una copia de trabajo de Windows trae CRLF; systemd y udev deben recibir LF.
find "$etapa" -type f \( -name '*.service' -o -name '*.timer' -o -name '*.rules' -o -name '*.svg' \) -exec sed -i 's/\r$//' {} +
dpkg-deb --root-owner-group -Zxz --build "$etapa" "$archivo"
(cd "$salida" && sha256sum "$(basename "$archivo")" > "$(basename "$archivo").sha256")
printf '%s\n' "$archivo"
