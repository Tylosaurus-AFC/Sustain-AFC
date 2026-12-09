# 18. Tres IAs y un humano

Este proyecto no se escribió de la manera tradicional, y ocultarlo sería deshonesto. Entre el 26 de noviembre y diciembre de 2026, Sustain-AFC se construyó con un esquema de trabajo poco habitual: **un humano al mando del producto y las pruebas físicas**, coordinando a **tres modelos de inteligencia artificial** con roles diferenciados.

## Cómo se repartió el trabajo

- **El autor del proyecto (humano):** definió qué problema había que resolver, qué funciones valían la pena y cuáles no, tomó todas las decisiones de producto, diseño visual y prioridades, conectó físicamente los iPods, escuchó los discos, detectó chirridos de audio, probó la pantalla táctil y dio (o negó) el visto bueno final a cada cambio.
- **Claude:** actuó como desarrollador principal y coordinador técnico. Diseñó planes de trabajo, dividió incidencias, revisó código ajeno, integró ramas en `master`, compiló los paquetes `.deb` en un chroot de Debian 13 y verificó que las reglas de datos y seguridad se cumplieran.
- **Codex:** ejecutó tareas de ingeniería pesada en worktrees aislados de Git —gran parte del motor de sincronización de iPod, proyección de Sound Check, sustitución por espacio en el nano 6G, pruebas automatizadas, correcciones de Genius y capítulos técnicos del libro.
- **Gemini:** asumió tareas completas de interfaz, utilidades y documentación en su propio worktree —el visualizador optimizado, integración inicial de Google Cast, tipo de medio *Nota de voz*, cierre de Last.fm cuando otro agente alcanzó su límite semanal, y la capa editorial (manual, sitio web y capítulos narrativos).

## La mecánica: worktrees, pruebas y revisión cruzada

Trabajar con varios agentes en paralelo sobre el mismo repositorio se vuelve un desastre en cinco minutos si todos editan la misma carpeta. La solución fue aburrida y eficaz: **Git worktrees** independientes (una carpeta y una rama por tarea) y un chroot de Debian 13 aislado para compilar y correr `cargo test` y `cargo clippy` sin contaminar el entorno de los demás.

Ninguna rama entraba a `master` por confianza ciega:

1. El agente asignado investigaba, implementaba y corría pruebas y `clippy` en su worktree.
2. El coordinador revisaba el diff buscando regresiones, fugas de privacidad, rutas peligrosas o bloqueos en el hilo de GTK.
3. Cuando hacía falta, un segundo agente hacía una pasada de endurecimiento (por ejemplo, endurecer rutas y E/S fuera de GTK en la sincronización de contactos/calendarios/notas del iPod, o terminar la migración de Last.fm).
4. Finalmente, el humano probaba el `.deb` en la laptop real y con los iPods reales.

## Lo que salió mal (errores reales de los agentes)

Presentar esto como una máquina perfecta sería mentir. Los agentes cometieron errores muy concretos que hubo que cazar a mano:

- **Límites de cuota a mitad de tarea:** el 2 de diciembre, durante la implementación de Last.fm integrado, Codex alcanzó su límite semanal dejando un avance parcial (`94003c6`) con una migración de SQLite incompleta; otro agente tuvo que retomar la rama, corregir la migración 45 y cerrar el envío por lotes (`2b72e55`).
- **Compilación rota en integraciones rápidas:** hubo merges donde faltó un campo de estructura al combinar cambios concurrentes (como `01053d6`, en la recuperación de audio tras suspensión).
- **Suposiciones falsas que solo el hardware desmintió:** una prueba automatizada puede pasar mientras el audio de un video en un iPod Classic suena con chirridos por picos por encima de `0 dBTP` (`910852a`), o mientras una carpeta en red CIFS no emite eventos `inotify` al agregar archivos desde otro equipo (`ebecc9a`), o mientras el publicador de Avahi queda huérfano si la app se cierra mal (`a505081`).
- **Sobreconfianza en la primera versión:** sin la revisión cruzada ni el criterio del autor humano para frenar «rondas de perfección» innecesarias, los agentes tienden a complicar de más lo que ya funciona o a dar por bueno algo que solo compila.

## Qué no hicieron las IAs

Las IAs escribieron muchísimo Rust, CSS, pruebas y Markdown, pero **no** tomaron las decisiones humanas del proyecto. No decidieron rescatar primero las 745 canciones que solo existían en el iPod antes de tocar nada; no decidieron rechazar el soporte de Windows para enfocar el esfuerzo en Debian 13; no decidieron que el icono final fuera un vinilo limpio sin serpiente (`921d7ef`); ni decidieron qué significa que un gestor musical se sienta «cómodo» al usarlo una hora seguida en una pantalla de 1366×768.

La herramienta aceleró el teclado por un factor enorme. El criterio, la responsabilidad sobre los datos y la prueba final en el mundo físico siguieron siendo, de principio a fin, humanos.
