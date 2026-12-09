# 00. Prólogo: ¿Por qué demonios seguimos utilizando iPods?

La pregunta parece justa en pleno 2026. Un teléfono moderno puede tener más almacenamiento que un iPod Classic, reproduce audio sin pérdida y lleva en el bolsillo el catálogo entero de la industria musical a cambio de una mensualidad eterna. ¿Para qué molestarse en resucitar un reproductor con rueda táctil, disco de estado sólido modificado o una pinza sin pantalla?

La respuesta no es nostalgia barata, aunque algo de cariño hay. Es control.

Un iPod no tiene notificaciones, no te pide que inicies sesión cada treinta días, no te borra un álbum porque venció una licencia en tu país y no te cambia la versión remasterizada de un disco de 1994 sin avisarte. Al presionar *Play*, un iPod reproduce archivos guardados localmente. Las funciones varían: el shuffle no tiene estrellas ni un motor de reglas inteligentes; recibe listas ya evaluadas.

El problema nunca fueron los iPods. El problema fue que el ecosistema que los mantenía vivos envejeció o desapareció:

- Un flujo construido alrededor de iTunes no se traslada automáticamente a Linux.
- Nuestro caso requería reunir en una aplicación la lectura de contadores, las valoraciones donde existen, la conversión sin tocar originales, VoiceOver para shuffle y firma del catálogo del nano 6G.
- Quien migraba a Linux se encontraba con una disyuntiva incómoda: mantener una máquina virtual solo para enchufar el iPod, o resignarse a perder años de historial musical.

Este proyecto nació el **26 de noviembre de 2026** con un objetivo concreto: devolverle un hogar digno en Linux (Debian 13 sobre una portátil modesta, una Lenovo 300e con Celeron N5100, 8 GB de RAM y pantalla táctil de 1366×768) a una biblioteca musical real y a tres iPods reales que todavía tenían mucha cuerda: un **Classic**, un **nano 6G** y un **shuffle 4G**.

Lo que empezó como «veamos si podemos adaptar un reproductor libre para no perder las reproducciones del iPod» terminó convirtiéndose en una inmersión profunda en bases de datos SQLite, formatos binarios de Apple, firmas criptográficas, psicoacústica de volumen, síntesis de voz, motor local de Genius y empaquetado Debian.

Este libro documenta ese viaje sin maquillaje. Cada capítulo distingue implementación, pruebas automáticas, validación de archivos y pruebas físicas. La [matriz de compatibilidad](../compatibilidad.md) delimita la evidencia por modelo y función. Si alguna vez abriste un iPod con una espátula de plástico o perdiste datos porque una actualización te borró tus contadores de reproducción, estás en casa.
