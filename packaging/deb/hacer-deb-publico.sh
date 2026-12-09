#!/usr/bin/env bash
# Sustain300e: entrada pública; reutiliza el empaquetador común.
set -euo pipefail
exec bash "$(dirname "${BASH_SOURCE[0]}")/hacer-deb.sh" "${1:?Indica la raíz del repositorio}" publico
