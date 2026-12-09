#!/usr/bin/env bash
# Sustain300e: compilar, probar y empaquetar esta copia aislada en Debian 13.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/preparar-wsl.sh"
chroot "$R" /usr/bin/env -i PATH=/root/.cargo/bin:/usr/bin:/bin HOME=/root \
  DESTINO="$DESTINO" GDK_DISABLE=gl GSK_RENDERER=cairo bash -euo pipefail -c '
cd "/root/$DESTINO"
cargo fmt --all -- --check
xvfb-run -a dbus-run-session -- cargo test --release --workspace --locked --no-fail-fast
bash packaging/deb/hacer-deb.sh "$PWD" privado
objdump -T target/release/sustain | grep -o "GLIBC_2\.[0-9]*" | sort -Vu | tail -1
'
