#!/usr/bin/env bash
# Sustain300e: medición repetible de rendimiento (arranque, reposo, RSS y vistas)
# Ejecutar en una sesión GNOME Wayland de prueba; calibrado para 1366x768.
#
# Uso:
#   bash packaging/medir-rendimiento.sh [opciones]
#
# Opciones:
#   --salida RUTA     Archivo Markdown donde agregar resultados (por defecto: docs/RENDIMIENTO.md)
#   --binario CMD     Comando para lanzar la aplicación (por defecto: sustain-afc o sustain300e)
#   --reposo SEG      Duración de la medición en reposo en segundos (por defecto: 30)
#   --solo-reposo     Medir solo arranque y reposo (omite el recorrido de vistas con mouse.py/keys.py)
#   --sin-cerrar      No cerrar sustain al terminar la medición
#   -h, --help        Mostrar esta ayuda
#
# Variables de entorno opcionales para calibrar clics en 1366x768 (formato "x,y"):
#   COORD_MUSICA, COORD_ALBUMES, COORD_COVER_FLOW, COORD_ARTISTAS,
#   COORD_PODCASTS, COORD_AUDIOLIBROS, COORD_MEZCLAS_GENIUS, COORD_PARECIDAS
#   MOUSE_PY (por defecto: "$HOME/mouse.py")
#   KEYS_PY  (por defecto: "$HOME/keys.py")

set -euo pipefail

# --- Configuración por defecto ---
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
ARCHIVO_SALIDA="${ARCHIVO_SALIDA:-$REPO_ROOT/docs/RENDIMIENTO.md}"
BINARIO=""
SEG_REPOSO=30
SOLO_REPOSO=0
SIN_CERRAR=0

MOUSE_PY="${MOUSE_PY:-$HOME/mouse.py}"
KEYS_PY="${KEYS_PY:-$HOME/keys.py}"

# Umbrales que marcan ⚠ (en unidades base: % de 1 núcleo, núcleo·s, MiB)
UMBRAL_REPOSO_PCT="1.0"
UMBRAL_VISTA_CPU_S="1.0"
UMBRAL_VISTA_RSS_MB="100.0"

# Parámetros de espera para asentamiento
ASENTAR_CPU_PCT="2.0"      # CPU instantánea por debajo de la cual se considera asentado
ASENTAR_MUESTRAS_OK=3      # Muestras consecutivas de 1 s por debajo del umbral
ASENTAR_MAX_ARRANQUE=45    # Tope de espera en arranque (s)
ASENTAR_MIN_VISTA=3        # Espera mínima tras abrir una vista (s)
ASENTAR_MAX_VISTA=15       # Tope de espera por vista (s)

# Coordenadas por defecto en pantalla 1366x768 (ventana maximizada de Sustain300e).
# Ajustar con variables de entorno COORD_* si cambia el diseño o la barra lateral.
COORD_MUSICA="${COORD_MUSICA:-110,130}"
COORD_ALBUMES="${COORD_ALBUMES:-110,165}"
COORD_COVER_FLOW="${COORD_COVER_FLOW:-1240,95}"
COORD_ARTISTAS="${COORD_ARTISTAS:-110,200}"
COORD_PODCASTS="${COORD_PODCASTS:-110,235}"
COORD_AUDIOLIBROS="${COORD_AUDIOLIBROS:-110,270}"
COORD_MEZCLAS_GENIUS="${COORD_MEZCLAS_GENIUS:-110,305}"
COORD_PARECIDAS="${COORD_PARECIDAS:-1320,95}"

# --- Parseo de argumentos ---
uso() {
    sed -n '2,21p' "$0" | sed 's/^# \{0,1\}//'
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --salida)
            ARCHIVO_SALIDA="$2"
            shift 2
            ;;
        --binario)
            BINARIO="$2"
            shift 2
            ;;
        --reposo)
            SEG_REPOSO="$2"
            shift 2
            ;;
        --solo-reposo)
            SOLO_REPOSO=1
            shift
            ;;
        --sin-cerrar)
            SIN_CERRAR=1
            shift
            ;;
        -h|--help)
            uso
            exit 0
            ;;
        *)
            echo "Opción desconocida: $1" >&2
            uso >&2
            exit 2
            ;;
    esac
done

# --- Entorno gráfico Wayland de la sesión del usuario ---
export WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-wayland-0}"
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
export DBUS_SESSION_BUS_ADDRESS="${DBUS_SESSION_BUS_ADDRESS:-unix:path=${XDG_RUNTIME_DIR}/bus}"

# Constantes del kernel para convertir ticks y páginas de /proc/<pid>/stat
CLK_TCK="$(getconf CLK_TCK)"
PAGE_SIZE="$(getconf PAGESIZE)"

# ==============================================================================
# Cómo leer /proc/<pid>/stat correctamente
# ==============================================================================
# El archivo /proc/<pid>/stat tiene una sola línea con campos separados po
# espacios, PERO el campo 2 (comm, nombre del proceso) va entre paréntesis y
# puede contener espacios o paréntesis internos, por ejemplo:
#   1234 (sustain (main)) S 1 1234 ...
#
# Por eso NUNCA se debe hacer `awk '{print $14}'` directamente sobre la línea.
# Forma correcta:
#   1. Recortar todo hasta la ÚLTIMA aparición de ") ":
#        resto="${linea##*) }"
#   2. A partir de `resto`, los campos están desplazados en -2 respecto a la
#      numeración de `man 5 proc_pid_stat`:
#        - campo 3  (state)  -> índice 0 en el arreglo `campos` (1-based: 1)
#        - campo 14 (utime)  -> índice 11 (ticks de CPU en modo usuario)
#        - campo 15 (stime)  -> índice 12 (ticks de CPU en modo kernel)
#        - campo 24 (rss)    -> índice 21 (páginas residentes en RAM)
#   3. Conversión a unidades físicas:
#        - CPU acumulada (núcleo·s) = (utime + stime) / CLK_TCK
#        - RSS (MiB)                = rss * PAGE_SIZE / 1048576
# ==============================================================================
leer_proc_stat() {
    local pid="$1"
    local linea resto
    local -a campos

    if [[ ! -r "/proc/$pid/stat" ]]; then
        return 1
    fi

    IFS= read -r linea < "/proc/$pid/stat"
    resto="${linea##*) }"
    read -r -a campos <<< "$resto"

    local utime="${campos[11]}"
    local stime="${campos[12]}"
    local rss_paginas="${campos[21]}"

    awk -v u="$utime" -v s="$stime" -v r="$rss_paginas" \
        -v clk="$CLK_TCK" -v pg="$PAGE_SIZE" \
        'BEGIN { printf "%.6f %.2f\n", (u + s) / clk, (r * pg) / 1048576.0 }'
}

# Utilidades aritméticas con awk (evita depender de bc)
f_sub() { awk -v a="$1" -v b="$2" 'BEGIN { printf "%.4f", a - b }'; }
f_pct() { awk -v cpu="$1" -v seg="$2" 'BEGIN { printf "%.2f", (seg > 0) ? (cpu / seg) * 100.0 : 0.0 }'; }
f_gt()  { awk -v a="$1" -v b="$2" 'BEGIN { exit !(a > b) }'; }
f_fmt2() { awk -v a="$1" 'BEGIN { printf "%.2f", a }'; }
f_fmt1() { awk -v a="$1" 'BEGIN { printf "%.1f", a }'; }

ahora_s() {
    date +%s.%N
}

# --- Interacción con mouse.py / keys.py ---
hacer_clic() {
    local coord="$1"
    if [[ -f "$MOUSE_PY" ]]; then
        sudo python3 "$MOUSE_PY" "move:${coord}" click
    else
        echo "Aviso: no se encontró $MOUSE_PY; no se puede hacer clic en $coord" >&2
        return 1
    fi
}

enviar_tecla() {
    local tecla="$1"
    if [[ -f "$KEYS_PY" ]]; then
        sudo python3 "$KEYS_PY" "$tecla"
    else
        echo "Aviso: no se encontró $KEYS_PY; no se puede enviar tecla $tecla" >&2
        return 1
    fi
}

despertar_pantalla() {
    if [[ -f "$MOUSE_PY" ]]; then
        sudo python3 "$MOUSE_PY" move:10,10 >/dev/null 2>&1 || true
    fi
}

# Espera a que el proceso se asiente (CPU < ASENTAR_CPU_PCT durante ASENTAR_MUESTRAS_OK segundos seguidos)
esperar_asentamiento() {
    local pid="$1"
    local min_seg="$2"
    local max_seg="$3"
    local transcurrido=0
    local seguidas_ok=0
    local cpu_ant rss_act cpu_act delta_cpu pct

    read -r cpu_ant rss_act < <(leer_proc_stat "$pid")
    while (( transcurrido < max_seg )); do
        sleep 1
        transcurrido=$((transcurrido + 1))
        read -r cpu_act rss_act < <(leer_proc_stat "$pid")
        delta_cpu="$(f_sub "$cpu_act" "$cpu_ant")"
        pct="$(f_pct "$delta_cpu" 1)"
        cpu_ant="$cpu_act"

        if (( transcurrido >= min_seg )); then
            if ! f_gt "$pct" "$ASENTAR_CPU_PCT"; then
                seguidas_ok=$((seguidas_ok + 1))
                if (( seguidas_ok >= ASENTAR_MUESTRAS_OK )); then
                    break
                fi
            else
                seguidas_ok=0
            fi
        fi
    done
}

# --- Validaciones previas ---
if [[ -z "$BINARIO" ]]; then
    if command -v sustain-afc >/dev/null 2>&1; then
        BINARIO="sustain-afc"
    elif command -v sustain300e >/dev/null 2>&1; then
        BINARIO="sustain300e"
    elif command -v sustain >/dev/null 2>&1; then
        BINARIO="sustain"
    else
        echo "Error: no se encontró Sustain en PATH. Usa --binario." >&2
        exit 1
    fi
fi

PROCESO="$(basename "$BINARIO")"
[[ "$PROCESO" == sustain300e ]] && PROCESO=sustain
if pgrep -x "$PROCESO" >/dev/null 2>&1; then
    echo "Error: ya hay un proceso 'sustain' en ejecución. Ciérralo antes de medir para no alterar el arranque." >&2
    exit 1
fi

if (( SOLO_REPOSO == 0 )) && [[ ! -f "$MOUSE_PY" ]]; then
    echo "Aviso: no existe $MOUSE_PY. Se ejecutará en modo --solo-reposo." >&2
    SOLO_REPOSO=1
fi

# --- Gestión limpia del proceso lanzado ---
SUSTAIN_PID=""
limpiar() {
    if (( SIN_CERRAR == 0 )) && [[ -n "$SUSTAIN_PID" ]] && kill -0 "$SUSTAIN_PID" 2>/dev/null; then
        kill "$SUSTAIN_PID" 2>/dev/null || true
        sleep 1
        if kill -0 "$SUSTAIN_PID" 2>/dev/null; then
            kill -9 "$SUSTAIN_PID" 2>/dev/null || true
        fi
    fi
}
trap limpiar EXIT

# --- 1. Arranque hasta asentarse ---
echo "Despertando pantalla y lanzando $BINARIO..."
despertar_pantalla

T_INICIO="$(ahora_s)"
"$BINARIO" >/tmp/sustain-medicion.log 2>&1 &
LANZADOR_PID=$!

# Esperar a que aparezca el proceso real `sustain` (el lanzador puede ser un wrapper)
for _ in $(seq 1 50); do
    SUSTAIN_PID="$(pgrep -x "$PROCESO" | tail -n 1 || true)"
    if [[ -n "$SUSTAIN_PID" ]]; then
        break
    fi
    if ! kill -0 "$LANZADOR_PID" 2>/dev/null; then
        echo "Error: el lanzador terminó antes de que apareciera 'sustain'. Revisa /tmp/sustain-medicion.log." >&2
        exit 1
    fi
    sleep 0.2
done

if [[ -z "$SUSTAIN_PID" ]]; then
    echo "Error: no se detectó el proceso 'sustain' tras 10 s." >&2
    exit 1
fi

echo "Proceso sustain detectado (PID $SUSTAIN_PID). Esperando asentamiento..."
esperar_asentamiento "$SUSTAIN_PID" 3 "$ASENTAR_MAX_ARRANQUE"
T_ASENTADO="$(ahora_s)"

TIEMPO_ARRANQUE="$(f_sub "$T_ASENTADO" "$T_INICIO")"
read -r CPU_ARRANQUE RSS_ARRANQUE < <(leer_proc_stat "$SUSTAIN_PID")
echo "Arranque asentado en $(f_fmt1 "$TIEMPO_ARRANQUE") s | CPU: $(f_fmt2 "$CPU_ARRANQUE") núcleo·s | RSS: $(f_fmt1 "$RSS_ARRANQUE") MB"

# --- 2. CPU en reposo (30 s por defecto) ---
echo "Midiendo CPU en reposo durante ${SEG_REPOSO} s..."
read -r CPU_REP_INI _ < <(leer_proc_stat "$SUSTAIN_PID")
T_REP_INI="$(ahora_s)"
sleep "$SEG_REPOSO"
T_REP_FIN="$(ahora_s)"
read -r CPU_REP_FIN RSS_REPOSO < <(leer_proc_stat "$SUSTAIN_PID")

DUR_REPOSO="$(f_sub "$T_REP_FIN" "$T_REP_INI")"
DELTA_CPU_REPOSO="$(f_sub "$CPU_REP_FIN" "$CPU_REP_INI")"
PCT_CPU_REPOSO="$(f_pct "$DELTA_CPU_REPOSO" "$DUR_REPOSO")"
ESTADO_REPOSO="OK"
if f_gt "$PCT_CPU_REPOSO" "$UMBRAL_REPOSO_PCT"; then
    ESTADO_REPOSO="⚠"
fi
echo "Reposo (${SEG_REPOSO} s): ${PCT_CPU_REPOSO} % núcleo | RSS: $(f_fmt1 "$RSS_REPOSO") MB | ${ESTADO_REPOSO}"

# --- 3. Medición de cada vista ---
FILAS_VISTAS=()

medir_vista() {
    local nombre="$1"
    local tipo_accion="$2"
    local parametro="$3"
    local cpu_ini rss_ini cpu_fin rss_fin delta_cpu delta_rss estado

    read -r cpu_ini rss_ini < <(leer_proc_stat "$SUSTAIN_PID")

    case "$tipo_accion" in
        clic)
            hacer_clic "$parametro"
            ;;
        tecla)
            enviar_tecla "$parametro"
            ;;
    esac

    esperar_asentamiento "$SUSTAIN_PID" "$ASENTAR_MIN_VISTA" "$ASENTAR_MAX_VISTA"
    read -r cpu_fin rss_fin < <(leer_proc_stat "$SUSTAIN_PID")

    delta_cpu="$(f_sub "$cpu_fin" "$cpu_ini")"
    delta_rss="$(f_sub "$rss_fin" "$rss_ini")"

    estado="OK"
    if f_gt "$delta_cpu" "$UMBRAL_VISTA_CPU_S" || f_gt "$delta_rss" "$UMBRAL_VISTA_RSS_MB"; then
        estado="⚠"
    fi

    local signo_rss=""
    if f_gt "$delta_rss" "0"; then
        signo_rss="+"
    fi

    echo "Vista ${nombre}: ΔCPU $(f_fmt2 "$delta_cpu") núcleo·s | RSS $(f_fmt1 "$rss_fin") MB (${signo_rss}$(f_fmt1 "$delta_rss") MB) | ${estado}"
    FILAS_VISTAS+=("| Vista: ${nombre} | $(f_fmt2 "$delta_cpu") núcleo·s | $(f_fmt1 "$rss_fin") MB (${signo_rss}$(f_fmt1 "$delta_rss") MB) | ${estado} |")
}

if (( SOLO_REPOSO == 0 )); then
    # Orden de recorrido de vistas en Sustain300e
    medir_vista "Música"          clic "$COORD_MUSICA"
    medir_vista "Álbumes"         clic "$COORD_ALBUMES"
    medir_vista "Cover Flow"      clic "$COORD_COVER_FLOW"
    medir_vista "Artistas"        clic "$COORD_ARTISTAS"
    medir_vista "Podcasts"        clic "$COORD_PODCASTS"
    medir_vista "Audiolibros"     clic "$COORD_AUDIOLIBROS"
    medir_vista "Mezclas Genius"  clic "$COORD_MEZCLAS_GENIUS"
    medir_vista "Panel Parecidas" clic "$COORD_PARECIDAS"
fi

# --- 4. Escribir tabla Markdown en docs/RENDIMIENTO.md (agrega, no reemplaza) ---
mkdir -p "$(dirname "$ARCHIVO_SALIDA")"

if [[ ! -f "$ARCHIVO_SALIDA" ]]; then
    cat > "$ARCHIVO_SALIDA" <<'EOF'
# Registro de rendimiento — Sustain300e

Mediciones repetibles con `packaging/medir-rendimiento.sh`; el equipo se registra al ejecutar.

- **Umbrales de alerta (`⚠`):**
  - Reposo (30 s): `> 1 %` de un núcleo.
  - Apertura de vista: `> 1 núcleo·s` de CPU o `> +100 MB` de RSS.
EOF
fi

FECHA="$(date '+%Y-%m-%d %H:%M')"
COMMIT_CORTO="$(git -C "$REPO_ROOT" rev-parse --short HEAD 2>/dev/null || echo "desconocido")"
NUCLEOS="$(nproc 2>/dev/null || echo "?")"

{
    echo ""
    echo "## ${FECHA}"
    echo ""
    echo "- Binario: \`${BINARIO}\` · Commit: \`${COMMIT_CORTO}\` · Núcleos: ${NUCLEOS}"
    echo ""
    echo "| Medición | CPU | RSS (Δ) | Estado |"
    echo "| --- | --- | --- | --- |"
    echo "| Arranque hasta asentarse ($(f_fmt1 "$TIEMPO_ARRANQUE") s) | $(f_fmt2 "$CPU_ARRANQUE") núcleo·s | $(f_fmt1 "$RSS_ARRANQUE") MB | - |"
    echo "| Reposo (${SEG_REPOSO} s) | ${PCT_CPU_REPOSO} % de un núcleo ($(f_fmt2 "$DELTA_CPU_REPOSO") núcleo·s) | $(f_fmt1 "$RSS_REPOSO") MB | ${ESTADO_REPOSO} |"
    for fila in "${FILAS_VISTAS[@]}"; do
        echo "$fila"
    done
} >> "$ARCHIVO_SALIDA"

echo "Resultados agregados a $ARCHIVO_SALIDA"
