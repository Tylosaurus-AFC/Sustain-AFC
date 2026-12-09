# Sincronización con iPod

La escritura está **desactivada por omisión**. Conectar un iPod no autoriza cambios. Consulta primero la [Matriz de compatibilidad](../compatibilidad.md): cada modelo y función tiene su propio nivel de evidencia; sincronizar una base no prueba toda la experiencia de reproducción.

## Conectar y configurar

1. Conecta el iPod por USB y espera a que Linux lo monte como unidad de almacenamiento.
2. Selecciónalo en **Dispositivos** de la barra lateral.
3. Revisa las pestañas disponibles para tu modelo y elige música o listas. Podcasts, audiolibros, videos, fotos e Info dependen del modelo y tienen validación independiente.
4. Antes de permitir cambios, conserva un respaldo externo y recupera cualquier canción que solo exista en el aparato.
5. En **Resumen**, activa **Permitir cambios en los iPods (se requiere un respaldo completo)** cuando hayas decidido escribir. Es un permiso persistente; desactívalo al terminar si quieres volver al uso sin escritura.

El shuffle no tiene valoraciones con estrellas ni Genius nativo. En él las listas inteligentes se copian como listas normales ya evaluadas. Classic y nano usan perfiles de audio distintos; no todos muestran las mismas opciones de conversión. La caché de conversión conserva los originales.

<<<<<<< HEAD
El panel del dispositivo reúne capacidad, selección de música y opciones de sincronización. Revise el resumen y la vista previa antes de aplicar cambios.
=======
## Confirmar y sincronizar
>>>>>>> afc/editorial

Pulsa **Sincronizar** (o **Aplicar** en modo manual). La confirmación muestra los archivos que se agregarán, reemplazarán o quitarán; no existe un botón general separado llamado «Vista previa».

Al confirmar, Sustain-AFC guarda un **respaldo completo y verificado del volumen**, fuera del iPod, antes de aplicar los cambios. La ruta por omisión es `~/.local/share/sustain-afc/ipod-backups/` (respeta `XDG_DATA_HOME`). Necesitas espacio para esa copia, incluida la música. Si el respaldo falla, la sincronización no continúa.

Durante la sincronización se leen primero las estadísticas disponibles del dispositivo para incorporarlas a SQLite antes de renovar el catálogo. Este flujo puede escribir marcas de lectura en el iPod: no es una importación independiente de solo lectura. Las reproducciones y saltos dependen del formato del modelo; las estrellas no están disponibles en shuffle.

La sincronización conserva juegos, partidas y autorizaciones. El respaldo no es un restaurador de firmware y no hay un botón general que deshaga toda sincronización: no copies una base antigua sobre archivos ya cambiados sin evaluar su coherencia.

Cuando termine, usa **Expulsar** antes de desconectar.
