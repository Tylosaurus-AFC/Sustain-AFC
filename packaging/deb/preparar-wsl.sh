#!/usr/bin/env bash
# Sustain300e: sincronización aislada y verificable del worktree en WSL.
set -euo pipefail
: "${ORIGEN:?Indica ORIGEN con la ruta del worktree en WSL}"
: "${DESTINO:?Indica DESTINO con el nombre de la copia aislada}"
[[ "$DESTINO" =~ ^[a-zA-Z0-9_-]+$ ]] || { echo 'DESTINO no válido' >&2; exit 2; }
R="${SUSTAIN_CHROOT:-/opt/trixie-s300e}"
[[ -d "$ORIGEN/crates" && -f "$ORIGEN/Cargo.toml" && -f "$R/etc/debian_version" ]] || {
  echo 'ORIGEN o chroot Debian no válido' >&2; exit 2;
}
for m in proc sys dev; do
  mountpoint -q "$R/$m" || mount --rbind "/$m" "$R/$m"
done
rsync -a --delete --exclude /target --exclude .git --exclude /packaging/deb/privado.env \
  "$ORIGEN/" "$R/root/$DESTINO/"
export R DESTINO
