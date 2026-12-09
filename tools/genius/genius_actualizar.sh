#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Sustain300e: entrada instalada; Python coordina exclusivamente datos auxiliares.
set -euo pipefail
exec python3 "$(dirname "${BASH_SOURCE[0]}")/genius_actualizar.py" "$@"
