# 18. Tres IAs y un humano

Desde el inicio del desarrollo privado, el 26 de noviembre de 2026, el proyecto combinó decisiones humanas con trabajo de Claude, Codex y Gemini. Las herramientas participaron en código, pruebas, diagnóstico y documentación; eso no convierte cada función implementada en una función probada físicamente.

## Reparto del trabajo

El autor humano definió las prioridades de producto, conectó los aparatos, aportó observaciones de uso y decidió qué conservar. Claude actuó como desarrollador principal y coordinador: repartió tareas, revisó cambios e integró ramas. Codex y Gemini recibieron incidencias completas, incluidas investigación, implementación, compilación y pruebas.

El historial registra trabajo en sincronización, volumen, recuperación de audio, interfaz y documentación. Evitamos atribuir un subsistema entero a un solo agente: hubo cambios compartidos y revisiones posteriores.

## Worktrees y revisión cruzada

Se usaron worktrees de Git para separar tareas y copias de compilación en un chroot Debian 13. Esta separación evita que dos tareas escriban simultáneamente sobre los mismos archivos de trabajo, pero no evita por sí sola los errores al integrar ramas.

El flujo previsto incluía investigación, pruebas automáticas, revisión de los cambios (*diff*) e integración. La validación física fue una etapa separada y sigue pendiente para varias funciones. La [matriz de compatibilidad](../compatibilidad.md) indica cuáles.

## Errores documentados

El historial privado y el plan registran casos concretos:

- El 2 de diciembre, el avance de Last.fm quedó parcial al agotarse la cuota de Codex. Otro cambio completó la corrección de la migración 45 y el envío por lotes.
- La recuperación de audio tras suspensión necesitó añadir un campo que faltaba para compilar.
- La preparación de video del Classic recibió una corrección que mide el pico verdadero del AAC final. El registro de generación de archivos no sustituye escuchar el resultado en el aparato.
- La carpeta de entrada en CIFS necesitó una revisión periódica porque los cambios desde otro equipo no producían los eventos esperados.
- El publicador de Avahi necesitó quedar vinculado a la vida del proceso para no mantener anuncios después de un cierre anormal.

Estos registros prueban cambios y problemas concretos; no demuestran que toda rama haya pasado por una prueba humana completa antes de integrarse.

## Responsabilidad y evidencia

Las IAs ayudaron a escribir y revisar, pero las decisiones de producto y la aceptación correspondieron al autor. Las pruebas automáticas verifican los casos que ejecutan; las simulaciones, los archivos generados y las comprobaciones físicas tienen alcances distintos. Documentar esa diferencia forma parte del trabajo.
