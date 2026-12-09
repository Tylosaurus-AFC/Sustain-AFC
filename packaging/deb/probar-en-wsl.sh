#!/usr/bin/env bash
# Sustain300e: pruebas por paquete o workspace, con resultado real y salida completa.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/preparar-wsl.sh"
paquete="${1:---workspace}"
shift || true
args=()
if [[ "$paquete" == --workspace ]]; then args+=(--workspace); else args+=(-p "$paquete"); fi
chroot "$R" /usr/bin/env -i PATH=/root/.cargo/bin:/usr/bin:/bin HOME=/root \
  DESTINO="$DESTINO" GDK_DISABLE=gl GSK_RENDERER=cairo bash -euo pipefail -c '
cd "/root/$DESTINO"
xvfb-run -a dbus-run-session -- cargo test --release --locked "$@"
' bash "${args[@]}" "$@"
