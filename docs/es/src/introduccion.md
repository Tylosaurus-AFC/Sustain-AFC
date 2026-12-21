# Introducción

**Sustain-AFC** es un gestor de biblioteca musical, reproductor de escritorio y herramienta de sincronización para iPod pensado para Linux. Su lema resume el proyecto en seis palabras: **Your music. Your library. Your iPod.**

Este libro cumple dos funciones:

1. **Manual de usuario:** explica paso a paso cómo instalar Sustain-AFC, agregar tu música, importar listas de iTunes, crear listas inteligentes y sincronizar tus iPods sin sobresaltos. No necesitas experiencia previa con iTunes, Linux avanzado, Rust ni SQLite.
2. **Libro técnico (*Anatomía de un gestor musical*):** explica cómo funciona cada subsistema por dentro, qué decisiones se tomaron, qué falló en hardware real y qué evidencia respalda cada función.

![Ventana principal de Sustain-AFC con biblioteca de ejemplo](assets/capturas/ventana-principal.png)

## Qué es y qué no es

- **Es** software libre (`GPL-3.0-or-later`), nativo para Linux (Rust, GTK4, GStreamer). Guarda tu biblioteca en SQLite local y funciona sin conexión por omisión.
- **Es** un derivado independiente de [Sustain](https://github.com/open-sustain/sustain) (`open-sustain/sustain`, creado por AnnoyingTechnology y sus colaboradores). Sobre esa base suma soporte profundo para iPod, Genius local, Cover Flow, Last.fm integrado y mejoras táctiles.
- **No es** iTunes ni un producto de Apple. No reproduce archivos con DRM (`.m4p` de FairPlay ni pistas de suscripción de Apple Music) y no distribuye firmware ni juegos comerciales.
- **No es** multiplataforma: su plataforma de referencia es **Debian 13 (Trixie) `amd64`**. Windows y macOS están fuera de alcance.

## Por dónde empezar

- Para instalarlo hoy mismo: ve a [Instalación, actualización y desinstalación](primeros-pasos/instalacion.md).
- Si vienes de iTunes: revisa [Agregar música e importar listas de iTunes](primeros-pasos/importar-biblioteca.md).
- Si quieres saber si tu iPod es compatible antes de conectarlo: consulta la [Matriz de compatibilidad](compatibilidad.md).
- Si te interesa la ingeniería detrás del proyecto: ve directo al [Prólogo del libro técnico](libro/00-prologo.md).
