# Rendimiento: medir antes de contar la historia

Un gestor musical puede reproducir perfectamente una canción y volverse incómodo al abrir una colección. También puede mostrar la ventana rápido y seguir cargando datos durante segundos. El problema no se resuelve escogiendo una única cifra favorable: hay que definir qué se midió y qué trabajo estaba ocurriendo.

Este capítulo reúne mediciones históricas reales disponibles al revisar el árbol `ebbc307`. No son una prueba de rendimiento nueva de Sustain-AFC ni una comparación controlada con otros programas. La plataforma de referencia histórica es una Lenovo 300e con Celeron N5100 y 8 GB, Debian 13 y GNOME. Se omiten datos de la colección y rutas del entorno privado.

## Tres relojes diferentes

El perfil de arranque de Sustain heredado marca hitos con `--profile`: entrada a `main`, presentación de la ventana y primer ciclo libre (*idle*). El presupuesto histórico de 225 ms se fijó para los equipos de desarrollo originales, con compilación optimizada (*release*), caché de archivos caliente, cargador conectado y perfil `balanced`. Es un objetivo bajo condiciones concretas, no una medición lograda por la laptop de referencia ni por esta edición.

`LibraryHydrationWorker` puede continuar cargando el catálogo después del primer ciclo libre. La medición «ventana visible» no incluye necesariamente esa disponibilidad. Por otro lado, `medir-rendimiento.sh` espera a que el proceso se asiente: CPU inferior a 2 % de un núcleo durante tres muestras consecutivas de un segundo. Sus segundos de arranque **no son** los milisegundos del hito de primer ciclo libre.

Finalmente, la CPU acumulada mide trabajo de proceso, no tiempo transcurrido. Dos núcleo·segundos pueden consumirse en menos de dos segundos si trabajan varios núcleos. Una espera de red puede durar mucho sin consumir casi CPU.

## Cómo mide el instrumental

`packaging/medir-rendimiento.sh` lee `/proc/<pid>/stat`, separando correctamente el nombre entre paréntesis antes de indexar los campos. Calcula:

```text
CPU acumulada = (utime + stime) / CLK_TCK
CPU % de un núcleo = 100 × ΔCPU / Δtiempo
RSS MiB = páginas residentes × tamaño_de_página / 1 048 576
```

En un equipo de cuatro núcleos, 100 % significa un núcleo ocupado; no significa todo el procesador. RSS es memoria residente del proceso, no memoria exclusiva ni suma de todas las cachés del sistema. El encabezado histórico usa «MB», aunque el cálculo del script es en MiB; aquí se explicita la unidad calculada.

El script marca aviso si el reposo supera 1 %, si una vista consume más de un núcleo·segundo o si su incremento RSS supera 100 MiB. Son umbrales de diagnóstico del script, no mediciones ni presupuestos universales de producto. Cambia vistas mediante la interfaz y observa el proceso; por eso hay que comprobar que cada interacción sí abrió la vista esperada.

## Unas mediciones que sí existen

Cuatro pasadas registradas el 28 de noviembre de 2026 muestran lo siguiente. El registro no identificó el commit del binario: esa carencia limita cualquier atribución causal.

| Pasada | Asentamiento | CPU de arranque, núcleo·s | RSS al asentarse, MiB | Reposo durante 30 s, % de un núcleo |
|---|---:|---:|---:|---:|
| 06:54 | 6.1 s | 2.69 | 252.0 | 2.53 |
| 07:05 | 8.1 s | 2.62 | 252.7 | 2.27 |
| 08:47 | 7.1 s | 2.47 | 245.8 | 2.37 |
| 09:33 | 8.1 s | 2.48 | 243.2 | 2.03 |

La primera pasada registró 32.19 núcleo·s y +81.3 MiB al abrir Mezclas Genius; la tercera, 0.55 núcleo·s y +26.6 MiB; la cuarta, 0.04 núcleo·s y 0 MiB. El registro de las 07:05 presenta casi todas las vistas en 0.00–0.02 núcleo·s. No se tomó esa fila como demostración de que todas las vistas fueran prácticamente gratuitas: sin verificar activación, caché y tareas pendientes, el número es ambiguo.

La implementación incorpora carga diferida, miniaturas en segundo plano y cachés. Son mecanismos que pueden explicar diferencias, pero estas pasadas no aíslan sus efectos. Tampoco justifican calcular un «porcentaje de mejora» atribuido a un commit desconocido.

### Una hora de reproducción, 29 de noviembre

El registro histórico de 07:28–08:28 describe audio silenciado y cargador conectado. El estado observado fue `Playing` en 60 de 60 muestras por minuto. CPU media: 8.7 % de un núcleo; aproximadamente 4–5 % al reproducir sin otras actividades; 11–18 % al cambiar vistas; 79 % en el minuto con visualizador abierto.

RSS empezó en 293 MB según el registro, llegó aproximadamente a 470 al recorrer vistas y terminó en 482. Los últimos quince minutos pasaron de 470 a 482: no basta esa observación para demostrar ausencia general de fugas. Un registro separado de reposo después de 3 h 45 min informa 0.05 % de CPU y 248 MB. Las unidades de estos apuntes narrativos se conservan como fueron anotadas; no se reinterpretan con precisión de bytes que no existe.

Ese mismo apunte cita una reducción del visualizador de 187 % a 28 % en Xvfb. Es otro entorno y otra medición: no se puede sustituir con ella el 79 % observado en la laptop ni anunciar el mismo ahorro físico. El backend vigente usa 32 bandas a 25 Hz y desmonta la rama al cerrar; la atribución exacta exige comparar revisiones y condiciones iguales.

### Una hora controlada, 3 de diciembre

El informe completo de las 01:09 usó una copia aislada de biblioteca y caché, sin cuenta Last.fm, reproducción a volumen 0.02 y cargador conectado. Hubo treinta intervalos por fase:

| Pantalla | Intervalos | CPU ponderada, % de un núcleo | RSS medio, MiB | Carga media de 1 min |
|---|---:|---:|---:|---:|
| Encendida | 30 | 4.85 | 314.35 | 0.24 |
| Apagada | 30 | 4.71 | 324.09 | 0.20 |

La batería estaba cargando al 76 % y los campos `power_now` y `energy_now` no estaban disponibles. **No hay una estimación de autonomía.** El mayor RSS medio de la segunda fase no demuestra que apagar la pantalla aumente la memoria: las fases fueron consecutivas y la caché ya había cambiado.

Se descartó un primer intento sin caché porque reanalizaba audio y rondaba 109 % de CPU. Se documentó el descarte por una diferencia de condiciones; no se borró para presentar solo el resultado más bonito. Una prueba de reproducción con caché preparada responde una pregunta distinta de «¿cuánto consume importar y analizar mientras suena música?».

## Cómo repetir sin fabricar una batería

`packaging/medir-reproduccion.sh` puede consultar listas por MPRIS y reproducir una elegida durante una hora. Registra muestras por minuto, divide pantalla encendida y apagada, y restaura el estado de pantalla e inactividad al salir. Pausa el reproductor al terminar; no restaura la cola previa. Debe ejecutarse en una sesión gráfica de prueba, con una lista que cubra la duración solicitada.

```bash
# Consultar primero opciones y objetos MPRIS disponibles.
bash packaging/medir-reproduccion.sh --help

# El objeto es ficticio: sustituir por el devuelto por la consulta.
bash packaging/medir-reproduccion.sh --lista /objeto/de/ejemplo --minutos 60
```

Si deja de observar `Playing`, el script termina con error y conserva un informe interrumpido. Su comprobación es puntual: no detecta necesariamente pausas breves entre muestras. Para autonomía exige descarga y energía decreciente; `capacity` por sí sola no proporciona watts. Estima autonomía restante bajo esa carga, no una duración universal desde batería llena.

El modo siguiente comprueba el instrumento con datos ficticios:

```bash
bash packaging/medir-reproduccion.sh --simular --salida /tmp/reproduccion-simulada.md
```

Genera cuatro minutos sintéticos con 2 % de CPU, 256 MiB y descarga de 6 W. Esos números **no son resultados del equipo** y no se incorporan a las tablas anteriores. Sirven para comprobar cálculos, fases y etiquetado de simulación.

## De una cifra a una decisión

Una hipótesis útil sería «la FFT queda activa después de cerrar el visualizador». Se mide antes, se cierra y se vuelve a medir; además se comprueba en código la retirada de la rama. Otra sería «la vista retiene todas las miniaturas». Se registran RSS y cachés durante ciclos repetidos, no solo dos fotos del proceso.

Para una comparación nueva hay que fijar revisión, versión, compilación, plugins, número de pistas, estado de análisis y caché, alimentación, perfil de energía, salida de audio y secuencia de acciones. Se repiten padre y cambio en las mismas condiciones. El libro no publica títulos ni rutas de la colección para hacer ese procedimiento reproducible: se puede construir un catálogo sintético con la misma escala.

La alternativa de optimizar solo por intuición es barata hasta que cambia el hardware. También es insuficiente sustituir la medición de escritorio por tiempos unitarios de una función: ni SQLite caliente, ni decodificación ni dibujo tienen el mismo costo.

## Evidencia y limitaciones

Las tablas de este capítulo se transcribieron de registros privados, eliminando identificadores de entorno. Su fuente histórica es `docs/RENDIMIENTO.md`: pasadas del 28 de noviembre, informe narrativo del 29 y tabla por minuto del 3 de diciembre de 2026. Ese documento no se distribuye con la edición pública. Las cifras y condiciones necesarias están aquí; el libro no incorpora enlaces rotos hacia las rutas privadas.

No se hicieron nuevas mediciones físicas para redactar este capítulo. Las pasadas antiguas con commit desconocido no representan automáticamente el árbol actual. No hay comparación controlada con iTunes, otros gestores ni autonomía real en descarga. Los pendientes que figuran en una lista de verificación anterior pueden haber sido superados por un informe posterior: por eso la fecha y el tipo de evidencia acompañan cada conclusión.

## Referencias al código

- `packaging/medir-rendimiento.sh`: lectura de `/proc`, asentamiento y umbrales.
- `packaging/medir-reproduccion.sh`: MPRIS, fases, muestras y simulación.
- `crates/profiler/src/lib.rs`, `crates/app/src/main.rs`, `crates/ui_gtk/src/lib.rs`: hitos de arranque.
- `crates/app_runtime/src/library_hydration.rs`: disponibilidad del catálogo tras el primer idle.
- `crates/playback/src/visualizer.rs`: 32 bandas, intervalo y retirada del análisis.

Los scripts de medición son instrumental del desarrollo privado: su distribución pública depende de la selección del exportador. Las referencias identifican el origen de los números, no garantizan que todo paquete instalado los incluya.
