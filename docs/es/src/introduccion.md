# Introducción

**Sustain-AFC** es un gestor de biblioteca musical, reproductor de escritorio y herramienta de sincronización para iPod pensado para Linux. Su lema resume todo el proyecto en seis palabras: **Your music. Your library. Your iPod.**

Este libro cumple dos funciones a la vez:

1. **Manual de usuario:** explica paso a paso cómo instalar Sustain-AFC, traer su música (o migrar una biblioteca completa de iTunes), escucharla, organizar listas inteligentes y sincronizar sus iPods sin sobresaltos. No supone que usted sepa usar iTunes, Linux avanzado, Rust ni SQLite.
2. **Libro técnico (*Anatomía de un gestor musical*):** cuenta por dentro cómo funciona cada subsistema, qué decisiones se tomaron, qué salió mal al probarlo en hardware real y qué evidencia respalda cada función.

![Ventana principal de Sustain-AFC con biblioteca de ejemplo](assets/capturas/ventana-principal.png)

## Qué es y qué no es

- **Es** software libre (`GPL-3.0-or-later`), nativo para Linux (Rust, GTK4, GStreamer), que guarda su biblioteca en SQLite local y funciona sin conexión por omisión.
- **Es** un derivado independiente de [Sustain](https://github.com/open-sustain/sustain) (`open-sustain/sustain`, creado por AnnoyingTechnology y sus colaboradores), sobre el cual se construyó soporte profundo de iPod, Genius local, Cover Flow, Last.fm integrado y mejoras táctiles.
- **No es** iTunes ni un producto de Apple. No reproduce archivos con DRM (`.m4p` de FairPlay ni pistas de suscripción de Apple Music) y no distribuye firmware ni juegos comerciales.
- **No es** multiplataforma: el objetivo de referencia es **Debian 13 (Trixie) `amd64`**. Windows y macOS están fuera de alcance.

## Por dónde empezar

- Si quiere instalarlo hoy mismo: vaya a [Instalación, actualización y desinstalación](primeros-pasos/instalacion.md).
- Si viene de iTunes y quiere conservar sus estrellas, contadores y listas: lea [Importar biblioteca o migrar desde iTunes](primeros-pasos/importar-biblioteca.md).
- Si quiere saber si su iPod funciona antes de conectar nada: revise primero la [Matriz de compatibilidad](compatibilidad.md).
- Si le interesa la ingeniería detrás del proyecto: salte directo al [Prólogo del libro técnico](libro/00-prologo.md).
