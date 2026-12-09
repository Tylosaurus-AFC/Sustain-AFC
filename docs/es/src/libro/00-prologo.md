# 00. Prólogo: ¿Por qué demonios seguimos utilizando iPods?

La pregunta parece justa en pleno 2026. Cualquier teléfono tiene más almacenamiento que un iPod Classic, reproduce audio sin pérdida y lleva en el bolsillo el catálogo entero de la industria musical a cambio de una mensualidad eterna. ¿Para qué molestarse en resucitar un reproductor con rueda táctil, disco de estado sólido modificado o una pinza sin pantalla?

La respuesta no es nostalgia barata, aunque algo de cariño hay. Es control.

Un iPod no tiene notificaciones, no le pide que inicie sesión cada treinta días, no le borra un álbum porque venció una licencia en su país y no le cambia la versión remasterizada de un disco de 1994 sin avisarle. Cuando usted presiona *Play* en un iPod Classic, un nano de sexta generación o un shuffle de cuarta, suena exactamente el archivo que usted puso ahí, con las estrellas que usted le dio y dentro de la lista inteligente que usted diseñó hace diez años.

El problema nunca fueron los iPods. El problema fue que el ecosistema que los mantenía vivos envejeció o desapareció:

- **iTunes** dejó de existir como programa único en macOS y en Windows se volvió un fósil pesado.
- En **Linux**, las alternativas históricas (Rhythmbox, Amarok, gtkpod, Strawberry) o bien se quedaron congeladas en el tiempo o nunca resolvieron bien la sincronización bidireccional moderna: leer cuántas veces escuchó una canción en la calle, actualizar las estrellas, convertir FLAC al vuelo sin tocar el original, generar VoiceOver para un shuffle o firmar la base de un nano 6G.
- Quien migraba a Linux se encontraba con una disyuntiva incómoda: mantener una máquina virtual solo para enchufar el iPod, o resignarse a perder años de historial musical.

Este proyecto nació el **26 de noviembre de 2026** con un objetivo concreto: devolverle un hogar digno en Linux (Debian 13 sobre una portátil modesta, una Lenovo 300e con Celeron N5100, 8 GB de RAM y pantalla táctil de 1366×768) a una biblioteca musical real y a tres iPods reales que todavía tenían mucha cuerda: un **Classic**, un **nano 6G** y un **shuffle 4G**.

Lo que empezó como «veamos si podemos adaptar un reproductor libre para no perder las reproducciones del iPod» terminó convirtiéndose en una inmersión profunda en bases de datos SQLite, formatos binarios de Apple, firmas criptográficas, psicoacústica de volumen, síntesis de voz, motor local de Genius y empaquetado Debian.

Este libro documenta ese viaje sin maquillaje. Cada capítulo explica el problema original, la arquitectura real en Rust, los callejones sin salida, las pruebas físicas en hardware y las limitaciones honestas que siguen abiertas. Si usted alguna vez abrió un iPod con una espátula de plástico o lloró porque una actualización le borró sus contadores de reproducción, está en casa.
