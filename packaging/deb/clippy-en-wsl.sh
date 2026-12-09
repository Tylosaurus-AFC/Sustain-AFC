#!/usr/bin/env bash
# Sustain300e: clippy devuelve el fallo real, sin recortar sus diagnósticos.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/preparar-wsl.sh"
args=()
for paquete in "$@"; do args+=(-p "$paquete"); done
if ((${#args[@]} == 0)); then args+=(--workspace); fi
chroot "$R" /usr/bin/env -i PATH=/root/.cargo/bin:/usr/bin:/bin HOME=/root \
  DESTINO="$DESTINO" bash -euo pipefail -c '
cd "/root/$DESTINO"
cargo clippy --release --locked "$@" --all-targets -- -D warnings
' bash "${args[@]}"
