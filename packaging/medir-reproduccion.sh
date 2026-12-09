#!/usr/bin/env bash
# Sustain300e: reproducción prolongada en la sesión gráfica de prueba.
set -euo pipefail
export LC_ALL=C
raiz="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
salida="$raiz/docs/RENDIMIENTO.md"
minutos=60
lista=''
simular=0
servicio_mpris="${SUSTAIN_MPRIS_BUS_NAME:-org.mpris.MediaPlayer2.sustain_afc}"
uso() {
    cat <<'EOF'
Uso: bash packaging/medir-reproduccion.sh --lista OBJETO_MPRIS [opciones]
  --minutos N     Duración total par, en minutos (60 por omisión, mínimo 2).
  --salida RUTA   Agregar informe Markdown (docs/RENDIMIENTO.md por omisión).
  --simular       Ensayo inmediato de 4 minutos ficticios, sin D-Bus, /proc ni batería.
  --help          Mostrar ayuda.

Preparación (dentro de la sesión GNOME del usuario):
Abrir Sustain con una biblioteca de prueba y una lista suficientemente larga.
Consultar los objetos de listas con:
  gdbus call --session --dest org.mpris.MediaPlayer2.sustain_afc \
    --object-path /org/mpris/MediaPlayer2 \
    --method org.mpris.MediaPlayer2.Playlists.GetPlaylists 0 100 Alphabetical false
Pasar el objeto elegido a --lista. El script inicia esa lista, verifica Playing
cada minuto y pausa al terminar, también al interrumpirse. No cierra Sustain.
Primero mide con pantalla encendida y después apagada (mitad y mitad).
Restaura idle-delay y PowerSaveMode al salir. No mueve el puntero.
La estimación usa solo intervalos con batería Discharging; no es autonomía medida.
En simulación --salida es obligatorio para no publicar resultados ficticios.
Para otra identidad, define SUSTAIN_MPRIS_BUS_NAME con su nombre D-Bus.
EOF
}
fallar() { echo "Error: $*" >&2; exit 1; }
while (($#)); do
    case "$1" in
        --minutos|--lista|--salida)
            (($# >= 2)) || fallar "Falta valor para $1"
            case "$1" in
                --minutos) minutos="$2";;
                --lista) lista="$2";;
                --salida) salida="$2"; salida_explicita=1;;
            esac
            shift 2;;
        --simular) simular=1; shift;;
        -h|--help) uso; exit 0;;
        *) fallar "Opción desconocida: $1";;
    esac
done
[[ "$minutos" =~ ^[0-9]{1,5}$ ]] || fallar 'Minutos debe ser un entero par positivo'
minutos=$((10#$minutos))
((minutos >= 2 && minutos % 2 == 0)) || fallar 'Minutos debe ser par y al menos 2'
if ((simular)); then
    [[ ${salida_explicita:-0} == 1 ]] || fallar 'Simulación requiere --salida temporal'
    minutos=4
else
    [[ "$lista" =~ ^/([A-Za-z0-9_]+/)*[A-Za-z0-9_]+$ ]] || fallar 'Indica --lista con un objeto MPRIS válido'
fi
mkdir -p "$(dirname "$salida")"
temporal="$(mktemp -d)"
restaurar_idle=''
restaurar_pantalla=''
iniciado=0
completo=0
mpris() {
    gdbus call --session --dest "$servicio_mpris" \
        --object-path /org/mpris/MediaPlayer2 --method "$@"
}
pantalla_get() {
    gdbus call --session --dest org.gnome.Mutter.DisplayConfig \
        --object-path /org/gnome/Mutter/DisplayConfig \
        --method org.freedesktop.DBus.Properties.Get org.gnome.Mutter.DisplayConfig PowerSaveMode
}
pantalla_set() {
    gdbus call --session --dest org.gnome.Mutter.DisplayConfig \
        --object-path /org/gnome/Mutter/DisplayConfig \
        --method org.freedesktop.DBus.Properties.Set org.gnome.Mutter.DisplayConfig PowerSaveMode "<int32 $1>" >/dev/null
}
limpiar() {
    local codigo=$?
    trap - EXIT
    if ((!simular)); then
        if ((iniciado)); then mpris org.mpris.MediaPlayer2.Player.Pause >/dev/null || true; fi
        if [[ -n "$restaurar_pantalla" ]]; then pantalla_set "$restaurar_pantalla" || true; fi
        if [[ -n "$restaurar_idle" ]]; then gsettings set org.gnome.desktop.session idle-delay "$restaurar_idle" || true; fi
    fi
    if [[ -s "$temporal/filas" ]]; then
        {
            printf '\n## Reproducción prolongada — %s\n\n' "$(date '+%Y-%m-%d %H:%M')"
            printf 'Estado: %s · Simulación: %s · Duración solicitada: %s min.\n\n' "$([[ $completo == 1 ]] && echo completa || echo interrumpida)" "$simular" "$minutos"
            echo 'CPU: porcentaje de un núcleo por intervalo; RSS: MiB; carga: media de 1 minuto.'
            echo 'Batería: valores crudos de sysfs (µW y µWh); N/D indica campo ausente.'
            echo
            echo '| Minuto | Pantalla | CPU % | RSS MiB | Carga | Batería | % | power_now µW | energy_now µWh | Estado |'
            echo '|---|---|---|---|---|---|---|---|---|---|'
            cat "$temporal/filas"
            echo
            awk -F '\t' '
                { k=$1; n[k]++; dt[k]+=$2; cpu[k]+=$3; rss[k]+=$4; load[k]+=$5 }
                END {
                    print "| Pantalla | Intervalos | CPU % (ponderada) | RSS medio MiB | Carga media |"
                    print "|---|---|---|---|---|"
                    for(k in n) printf "| %s | %d | %.2f | %.2f | %.2f |\n",k,n[k],100*cpu[k]/dt[k],rss[k]/n[k],load[k]/n[k]
                }' "$temporal/metricas"
            echo
            awk -F '\t' '
                $3=="Discharging" && $4=="Discharging" && $5!="N/D" && $6!="N/D" && $5>$6 {
                    k=$1 SUBSEP $2; seconds[k]+=$7; used[k]+=$5-$6; remaining[k]=$6
                }
                END {
                    print "Autonomía restante estimada por descarga de energy_now (cada batería y fase por separado):"
                    found=0
                    for(k in seconds) { split(k,a,SUBSEP); found=1
                        printf "\n- %s, %s: consumo medio %.2f W; autonomía restante %.2f h.\n",a[1],a[2],used[k]*3600/seconds[k]/1000000,remaining[k]*seconds[k]/used[k]/3600
                    }
                    if(!found) print "\nN/D: faltan intervalos de descarga con energía decreciente. No se extrapola desde capacity."
                }' "$temporal/energia"
        } >> "$salida"
        echo "Informe agregado a $salida"
    fi
    rm -rf -- "$temporal"
    exit "$codigo"
}
trap limpiar EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
: > "$temporal/metricas"
: > "$temporal/energia"
if ((!simular)); then
    command -v gdbus >/dev/null || fallar 'Se requiere gdbus'
    command -v gsettings >/dev/null || fallar 'Se requiere gsettings'
    # Sustain300e: usar el dueño del servicio, evitando confundir instancias/PID.
    propietario="$(gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus --method org.freedesktop.DBus.GetConnectionUnixProcessID "$servicio_mpris")"
    [[ "$propietario" =~ uint32\ ([0-9]+) ]] || fallar 'No se pudo resolver el PID MPRIS'
    pid="${BASH_REMATCH[1]}"
    clk="$(getconf CLK_TCK)"
    pagina="$(getconf PAGESIZE)"
    restaurar_idle="$(gsettings get org.gnome.desktop.session idle-delay)"
    modo="$(pantalla_get)"
    [[ "$modo" =~ \<(int32\ )?(-?[0-9]+)\> ]] || fallar 'PowerSaveMode no disponible'
    restaurar_pantalla="${BASH_REMATCH[2]}"
    ((restaurar_pantalla >= 0)) || fallar 'GNOME no permite controlar la pantalla'
    gsettings set org.gnome.desktop.session idle-delay 'uint32 0'
    iniciado=1
    mpris org.mpris.MediaPlayer2.Playlists.ActivatePlaylist "$lista" >/dev/null
    mpris org.mpris.MediaPlayer2.Player.Play >/dev/null
    # Sustain300e: las órdenes MPRIS se despachan al hilo GTK; esperar su efecto.
    for ((intento=0; intento<20; intento++)); do
        estado="$(mpris org.freedesktop.DBus.Properties.Get org.mpris.MediaPlayer2.Player PlaybackStatus)"
        activa="$(mpris org.freedesktop.DBus.Properties.Get org.mpris.MediaPlayer2.Playlists ActivePlaylist)"
        [[ "$estado" == *"'Playing'"* && "$activa" == *"'$lista'"* ]] && break
        sleep 0.5
    done
    [[ "$estado" == *"'Playing'"* && "$activa" == *"'$lista'"* ]] || fallar 'La lista solicitada no empezó a reproducirse'
fi
leer() {
    if ((simular)); then
        tiempo=$((indice*60)); ticks=$((indice*120)); rss=256; carga=0.25; identidad=123
    else
        local linea resto
        local -a campos
        IFS= read -r linea < "/proc/$pid/stat" || fallar 'Sustain terminó'
        resto="${linea##*) }"; read -r -a campos <<< "$resto"
        ticks=$((${campos[11]} + ${campos[12]})); identidad="${campos[19]}"
        rss="$(awk -v r="${campos[21]}" -v p="$pagina" 'BEGIN {print r*p/1048576}')"
        read -r tiempo _ < /proc/uptime
        read -r carga _ < /proc/loadavg
        estado="$(mpris org.freedesktop.DBus.Properties.Get org.mpris.MediaPlayer2.Player PlaybackStatus)"
        [[ "$estado" == *"'Playing'"* ]] || fallar 'La reproducción dejó de estar activa'
    fi
}
valor() { if [[ -r "$1" ]]; then cat "$1"; else echo N/D; fi; }
declare -A energia_anterior estado_anterior
baterias() {
    local bat nombre capacidad potencia energia estado
    local -a rutas
    if ((simular)); then rutas=(SIMULADA); else shopt -s nullglob; rutas=(/sys/class/power_supply/BAT*); fi
    if ((${#rutas[@]} == 0 && indice > 0)); then
        printf '| %s | %s | %s | %s | %s | N/D | N/D | N/D | N/D | N/D |\n' "$indice" "$fase" "$cpu" "$rss" "$carga" >> "$temporal/filas"
    fi
    for bat in "${rutas[@]}"; do
        nombre="${bat##*/}"
        if ((simular)); then
            capacidad=80; potencia=6000000; energia=$((40000000-indice*100000)); estado=Discharging
        else
            capacidad="$(valor "$bat/capacity")"; potencia="$(valor "$bat/power_now")"
            energia="$(valor "$bat/energy_now")"; estado="$(valor "$bat/status")"
        fi
        if ((indice > 0)); then
            printf '| %s | %s | %s | %s | %s | %s | %s | %s | %s | %s |\n' "$indice" "$fase" "$cpu" "$rss" "$carga" "$nombre" "$capacidad" "$potencia" "$energia" "$estado" >> "$temporal/filas"
            printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$fase" "$nombre" "${estado_anterior[$nombre]:-N/D}" "$estado" "${energia_anterior[$nombre]:-N/D}" "$energia" "$delta" >> "$temporal/energia"
        fi
        energia_anterior[$nombre]="$energia"; estado_anterior[$nombre]="$estado"
    done
}
indice=0
((simular)) && clk=100
leer
identidad_inicial="$identidad"
baterias
for ((indice=1; indice<=minutos; indice++)); do
    fase=encendida; modo=0
    if ((indice > minutos/2)); then fase=apagada; modo=3; fi
    if ((!simular)); then pantalla_set "$modo"; fi
    anterior_ticks="$ticks"; anterior_tiempo="$tiempo"
    if ((!simular)); then sleep 60; fi
    leer
    [[ "$identidad" == "$identidad_inicial" ]] || fallar 'El PID fue reutilizado'
    if ((!simular)); then
        actual="$(pantalla_get)"
        [[ "$actual" =~ \<(int32\ )?(-?[0-9]+)\> && "${BASH_REMATCH[2]}" == "$modo" ]] || fallar 'Cambió el estado de pantalla durante la muestra'
    fi
    delta="$(awk -v a="$tiempo" -v b="$anterior_tiempo" 'BEGIN {print a-b}')"
    cpu_s="$(awk -v a="$ticks" -v b="$anterior_ticks" -v c="$clk" 'BEGIN {print (a-b)/c}')"
    cpu="$(awk -v c="$cpu_s" -v t="$delta" 'BEGIN {printf "%.2f",100*c/t}')"
    printf '%s\t%s\t%s\t%s\t%s\n' "$fase" "$delta" "$cpu_s" "$rss" "$carga" >> "$temporal/metricas"
    baterias
    echo "Minuto $indice/$minutos: pantalla $fase, CPU $cpu %, RSS $rss MiB"
done
completo=1
