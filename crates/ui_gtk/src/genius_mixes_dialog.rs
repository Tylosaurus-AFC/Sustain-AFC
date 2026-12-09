//! Sustain300e: Genius Mixes (docs/GENIUS-MIXES.md).
//!
//! Vista "Mezclas Genius" al estilo de iTunes (Genius → Mezclas Genius en la barra lateral): mosaicos cuadrados
//! de cuatro carátulas reales de las semillas con su nombre; "Basada en…" en la que suena o al pasar. Tocar el
//! mosaico la reproduce (tandas del motor Genius "v2 final mejorado" ancladas al mix) y muestra ⏮ ⏸ ⏭ encima. Clic derecho o
//! pulsación larga: fijar (siempre va al iPod), regenerar (otras semillas, mismo nombre) y quitar del iPod. La
//! insignia del iPod marca las 12 que Sustain elige para el Classic; la elección se guarda en
//! `<datos>/genius-mixes-seleccion.json` y las preferencias en `<datos>/genius-mixes.json`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gtk::glib;
use gtk::prelude::*;
use sustain_app_runtime::{
    ApplicationCommand, PlaybackCommand, PlaybackQueueRequest, PlaybackQueueSource, TrackId,
};
use sustain_genius::Motor;
use sustain_genius::mixes::{
    Contexto, Grafo, Historial, MAXIMO_CLASSIC, Mix, PESOS_CALIBRADOS, Preferencias, Seleccion,
    Tipo, apto_classic, elegir,
};
use sustain_i18n::{gettext, tr_format};

use crate::SharedRuntime;
use crate::artwork_loader::{ArtworkLoader, ArtworkSource};
use crate::command_controller::SharedCommandController;

/// Media carátula: el mosaico mide 2 × TESELA (unos 150 px, como en iTunes a 1366 px de ancho).
const TESELA: i32 = 75;

static GRAFO: Mutex<Option<Arc<Grafo>>> = Mutex::new(None);

/// Sustain300e: descarta el grafo en memoria para recalcular mezclas con el grafo nuevo.
pub(crate) fn invalidate_cache() {
    let mut guard = GRAFO.lock().unwrap_or_else(|poison| poison.into_inner());
    *guard = None;
}

fn datos_dir() -> PathBuf {
    sustain_domain::identity::auxiliary_data_dir()
}

fn preferencias() -> Preferencias {
    std::fs::read(datos_dir().join("genius-mixes.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn guardar_preferencias(p: &Preferencias) {
    if let Ok(b) = serde_json::to_vec_pretty(p) {
        let _ = std::fs::write(datos_dir().join("genius-mixes.json"), b);
    }
}

fn unix(t: Option<SystemTime>) -> Option<i64> {
    t.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
}

fn historial(runtime: &SharedRuntime) -> Vec<Historial> {
    let runtime = runtime.borrow();
    runtime
        .library_tracks()
        .iter()
        .filter(|t| !t.location.is_missing())
        .map(|t| Historial {
            id: t.id.get(),
            artista: t.metadata.artist.clone().unwrap_or_default(),
            estrellas: t.rating.stars(),
            plays: t.statistics.play_count as i64,
            skips: t.statistics.skip_count as i64,
            ultima: unix(t.statistics.last_played_at),
            agregada: unix(t.statistics.date_added_at),
            semana: 0,
        })
        .collect()
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Resultado {
    mixes: Vec<Mix>,
    seleccion: Seleccion,
}

/// Sustain300e (rendimiento, 28 nov 2026): calcular las mezclas cuesta ~32 núcleo·s y ~80 MB en la 300e (motor
/// Genius + grafo completo). Se guardan en `genius-mixes-cache.json` y se reutilizan mientras no cambien los datos
/// del motor (`genius-datos.json`), las preferencias ni el número de canciones, y tengan menos de 7 días.
const CACHE_VIGENCIA: i64 = 7 * 86_400;

#[derive(serde::Serialize, serde::Deserialize)]
struct Cache {
    firma: String,
    generado: i64,
    resultado: Resultado,
}

fn firma(runtime: &SharedRuntime, prefs: &Preferencias) -> String {
    let datos = std::fs::metadata(crate::genius_dialog::data_path()).ok();
    let (tam, mod_) = datos.map_or((0, 0), |m| (m.len(), unix(m.modified().ok()).unwrap_or(0)));
    let canciones = runtime.borrow().library_tracks().len();
    // La versión cambia cuando cambia cómo se calculan las mezclas.
    format!(
        "v2:{tam}:{mod_}:{canciones}:{}",
        serde_json::to_string(prefs).unwrap_or_default()
    )
}

fn cache_leer(firma: &str) -> Option<Resultado> {
    let c: Cache =
        serde_json::from_slice(&std::fs::read(datos_dir().join("genius-mixes-cache.json")).ok()?)
            .ok()?;
    let ahora = unix(Some(SystemTime::now())).unwrap_or(0);
    (c.firma == firma && ahora - c.generado < CACHE_VIGENCIA).then_some(c.resultado)
}

fn cache_guardar(firma: String, resultado: &Resultado) {
    let c = serde_json::json!({ "firma": firma, "generado": unix(Some(SystemTime::now())).unwrap_or(0), "resultado": resultado });
    if let Ok(b) = serde_json::to_vec(&c) {
        let _ = std::fs::write(datos_dir().join("genius-mixes-cache.json"), b);
    }
}

/// Tres artistas distintos de las semillas, separados por ",,," (el formato de iTunes).
fn artistas(nombres: &HashMap<i64, String>, semillas: &[i64]) -> String {
    let mut vistos = std::collections::HashSet::new();
    semillas
        .iter()
        .filter_map(|i| nombres.get(i))
        .filter(|a| !a.is_empty() && vistos.insert(a.to_lowercase()))
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join(",,,")
}

/// Calcula definiciones, mixes y la selección del Classic en otro hilo.
fn calcular(motor: Arc<Motor>, hist: Vec<Historial>, prefs: Preferencias) -> Resultado {
    let nombres: HashMap<i64, String> = hist.iter().map(|h| (h.id, h.artista.clone())).collect();
    let grafo = {
        let guard = GRAFO.lock().unwrap_or_else(|poison| poison.into_inner());
        guard.as_ref().cloned()
    }
    .unwrap_or_else(|| {
        let nuevo = Arc::new(motor.grafo_completo());
        let mut guard = GRAFO.lock().unwrap_or_else(|poison| poison.into_inner());
        guard.get_or_insert(nuevo).clone()
    });
    let ahora = unix(Some(SystemTime::now())).unwrap_or(0);
    let ctx = Contexto::new(&motor, &grafo, hist, ahora);
    let mut mixes: Vec<Mix> = ctx
        .definiciones(20)
        .iter()
        .map(|d| ctx.construir(d, prefs.variantes.get(&d.clave).copied().unwrap_or(0)))
        .filter(|m| m.semillas.len() >= 2)
        .collect();
    let seleccion = elegir(
        &mixes,
        motor.len(),
        PESOS_CALIBRADOS,
        &prefs,
        MAXIMO_CLASSIC,
    );
    // Primero los del iPod (en el orden elegido), luego el resto por nombre.
    mixes.sort_by_key(|m| {
        (
            seleccion
                .claves
                .iter()
                .position(|k| k == &m.clave)
                .unwrap_or(usize::MAX),
            m.nombre.to_lowercase(),
        )
    });
    let elegidos: Vec<&Mix> = mixes
        .iter()
        .filter(|m| seleccion.claves.contains(&m.clave))
        .collect();
    let salida = serde_json::json!({
        "generado": ahora,
        "pesos": PESOS_CALIBRADOS,
        "seleccion": &seleccion,
        "mixes": elegidos.iter().map(|m| {
            let mut vistos = std::collections::HashSet::new();
            let miembros: Vec<i64> =
                m.semillas.iter().chain(&m.secuencia).copied().filter(|i| vistos.insert(*i)).take(100).collect();
            serde_json::json!({
                "clave": m.clave, "id": format!("{:016x}", m.id), "nombre": m.nombre,
                "descripcion": artistas(&nombres, &m.semillas), "semillas": m.semillas, "miembros": miembros,
            })
        }).collect::<Vec<_>>(),
    });
    if let Ok(b) = serde_json::to_vec_pretty(&salida) {
        let _ = std::fs::write(datos_dir().join("genius-mixes-seleccion.json"), b);
    }
    Resultado { mixes, seleccion }
}

fn tipo_texto(t: Tipo) -> String {
    match t {
        Tipo::Escena => gettext("Scene"),
        Tipo::Genero => gettext("Genre"),
        Tipo::Epoca => gettext("Era"),
        Tipo::Idioma => gettext("Language"),
        Tipo::Energia => gettext("Energy"),
        Tipo::Artista => gettext("Artist"),
        Tipo::Favoritas
        | Tipo::FueraDeRutina
        | Tipo::EnElOlvido
        | Tipo::TuSemana
        | Tipo::OtraOportunidad
        | Tipo::Recientes
        | Tipo::Etapa => gettext("For you"),
    }
}

/// Mosaicos que muestran los controles de "sonando" (para quitarlos del anterior al tocar otro).
type Sonando = Rc<RefCell<Vec<(gtk::Widget, gtk::Widget, gtk::Widget)>>>;
type Recalcular = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// La vista "Mezclas Genius" en el área principal (Genius → Mezclas Genius en la barra lateral, como iTunes).
/// Se calcula la primera vez que se muestra; fijar / regenerar / quitar la recalculan.
pub(crate) fn install(
    stack: &crate::content_stack::ContentStack,
    sidebar: &crate::sidebar::PlaylistSidebar,
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    artwork_loader: &ArtworkLoader,
) {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("genius-mixes-vista");
    let status = gtk::Label::new(Some(&gettext("Preparing your Genius Mixes…")));
    status.add_css_class("dim-label");
    status.set_wrap(true);
    status.set_margin_top(12);
    root.append(&status);
    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(3)
        .max_children_per_line(4)
        .row_spacing(26)
        .column_spacing(40)
        .valign(gtk::Align::Start)
        .halign(gtk::Align::Center)
        .build();
    grid.add_css_class("genius-mixes");
    let scroller = gtk::ScrolledWindow::builder()
        .child(&grid)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .kinetic_scrolling(true)
        .build();
    root.append(&scroller);
    stack.widget().add_named(&root, Some("genius-mixes"));

    let prefs = Rc::new(RefCell::new(preferencias()));
    let recalcular: Recalcular = Rc::default();
    let sonando: Sonando = Rc::default();
    let pintar = {
        let (runtime, command_controller, artwork_loader) = (
            runtime.clone(),
            command_controller.clone(),
            artwork_loader.clone(),
        );
        let (grid, status, prefs, recalcular, sonando) = (
            grid.clone(),
            status.clone(),
            prefs.clone(),
            recalcular.clone(),
            sonando.clone(),
        );
        Rc::new(move |res: Resultado| {
            sonando.borrow_mut().clear();
            while let Some(hijo) = grid.first_child() {
                grid.remove(&hijo);
            }
            status.set_visible(false);
            for mix in &res.mixes {
                let tile = tesela(
                    mix,
                    res.seleccion.claves.contains(&mix.clave),
                    &runtime,
                    &artwork_loader,
                    &command_controller,
                    &prefs,
                    &recalcular,
                    &sonando,
                );
                grid.insert(&tile, -1);
            }
        })
    };
    let lanzar: Rc<dyn Fn()> = {
        let (runtime, status, prefs) = (runtime.clone(), status.clone(), prefs.clone());
        Rc::new(move || {
            let clave = firma(&runtime, &prefs.borrow());
            if let Some(res) = cache_leer(&clave) {
                pintar(res);
                return;
            }
            status.set_visible(true);
            status.set_text(&gettext("Preparing your Genius Mixes…"));
            let hist = historial(&runtime);
            let prefs = prefs.borrow().clone();
            let pintar = pintar.clone();
            let status = status.clone();
            crate::genius_dialog::with_motor(move |motor| match motor {
                Ok(motor) => {
                    let (tx, rx) = mpsc::channel();
                    std::thread::spawn(move || {
                        let res = calcular(motor, hist, prefs);
                        cache_guardar(clave, &res);
                        let _ = tx.send(res);
                    });
                    let mut pintar = Some(pintar);
                    glib::timeout_add_local(Duration::from_millis(150), move || {
                        match rx.try_recv() {
                            Ok(res) => {
                                if let Some(p) = pintar.take() {
                                    p(res);
                                }
                                glib::ControlFlow::Break
                            }
                            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                            Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
                        }
                    });
                }
                Err(error) => status.set_text(&tr_format!(
                    gettext("Genius is not available: {error}"),
                    error = error
                )),
            });
        })
    };
    recalcular.replace(Some(lanzar.clone()));
    let calculado = Rc::new(std::cell::Cell::new(false));
    stack.connect_visible_child_name_notify(move |stack| {
        if stack.visible_child_name().as_deref() == Some("genius-mixes") && !calculado.replace(true)
        {
            lanzar();
        }
    });
    let stack_for_row = stack.clone();
    sidebar.add_genius_mixes_entry(Rc::new(move || {
        stack_for_row.set_visible_child_name("genius-mixes")
    }));
}

/// "Basada en: A, B y otros" con los artistas distintos de las semillas (como iTunes).
fn basada_en(runtime: &SharedRuntime, semillas: &[i64]) -> String {
    let rt = runtime.borrow();
    let mut vistos = std::collections::HashSet::new();
    let artistas: Vec<String> = semillas
        .iter()
        .filter_map(|&id| rt.library_track(TrackId::new(id)?)?.metadata.artist.clone())
        .filter(|a| !a.is_empty() && vistos.insert(a.to_lowercase()))
        .take(3)
        .collect();
    match artistas.len() {
        0 => String::new(),
        1 => tr_format!(
            gettext("Based on: {artists}"),
            artists = artistas[0].clone()
        ),
        _ => tr_format!(
            gettext("Based on: {artists} and others"),
            artists = artistas.join(", ")
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn tesela(
    mix: &Mix,
    en_ipod: bool,
    runtime: &SharedRuntime,
    artwork_loader: &ArtworkLoader,
    command_controller: &SharedCommandController,
    prefs: &Rc<RefCell<Preferencias>>,
    recalcular: &Recalcular,
    sonando: &Sonando,
) -> gtk::Widget {
    let caja = gtk::Box::new(gtk::Orientation::Vertical, 2);
    caja.add_css_class("genius-mix");
    caja.set_halign(gtk::Align::Center);

    // Mosaico 2×2 cuadrado con marco claro y sombra; sin carátula, nota musical gris (como iTunes).
    let mosaico = gtk::Grid::new();
    let fuentes: HashMap<i64, ArtworkSource> = {
        let rt = runtime.borrow();
        mix.mosaico
            .iter()
            .filter_map(|&id| {
                let track = rt.library_track(TrackId::new(id)?)?;
                let abs = rt.absolute_track_path(track)?;
                Some((
                    id,
                    ArtworkSource::embedded_track(track.location.path().to_path_buf(), abs),
                ))
            })
            .collect()
    };
    for k in 0..4 {
        let celda = gtk::Stack::new();
        celda.set_size_request(TESELA, TESELA);
        celda.set_hexpand(false);
        celda.set_vexpand(false);
        let vacia = gtk::Image::from_icon_name("audio-x-generic-symbolic");
        vacia.set_pixel_size(TESELA / 2);
        vacia.add_css_class("genius-mix-caratula-vacia");
        celda.add_named(&vacia, Some("vacia"));
        // Image con tamaño fijo: la celda queda cuadrada sea cual sea la resolución de la carátula.
        let foto = gtk::Image::new();
        foto.set_pixel_size(TESELA);
        celda.add_named(&foto, Some("foto"));
        celda.set_visible_child_name("vacia");
        // Sin repetir carátulas: si hay menos de cuatro álbumes, el resto queda con la nota (como iTunes).
        // Sustain300e (rendimiento): copia PNG pequeña de cada carátula del mosaico; leer 80 carátulas
        // incrustadas de la SD costaba ~1 núcleo·s al abrir la vista.
        let png = mix.mosaico.get(k).map(|i| {
            datos_dir()
                .join("genius-mixes-caratulas")
                .join(format!("{i}.png"))
        });
        if let Some(t) = png
            .as_ref()
            .and_then(|r| gtk::gdk::Texture::from_filename(r).ok())
        {
            foto.set_paintable(Some(&t));
            celda.set_visible_child_name("foto");
        } else if let Some(fuente) = mix.mosaico.get(k).and_then(|i| fuentes.get(i)) {
            let (debil_foto, debil_celda) = (foto.downgrade(), celda.downgrade());
            artwork_loader.request(
                fuente.clone(),
                Box::new(move |dec| {
                    if let (Some(f), Some(c), Some(t)) = (
                        debil_foto.upgrade(),
                        debil_celda.upgrade(),
                        dec.tile_texture.as_ref().or(dec.detail_texture.as_ref()),
                    ) {
                        f.set_paintable(Some(t));
                        c.set_visible_child_name("foto");
                        if let Some(r) = &png {
                            let _ = std::fs::create_dir_all(r.parent().unwrap_or(r));
                            let _ = t.save_to_png(r);
                        }
                    }
                }),
            );
        }
        mosaico.attach(&celda, (k % 2) as i32, (k / 2) as i32, 1, 1);
    }
    let marco = gtk::Box::new(gtk::Orientation::Vertical, 0);
    marco.add_css_class("genius-mix-marco");
    marco.append(&mosaico);

    // Encima: ▶ circular translúcido (al pasar); en el que suena, ⏮ ⏸ ⏭ grandes; insignia "en el iPod".
    let capa = gtk::Overlay::new();
    capa.set_halign(gtk::Align::Center);
    capa.set_valign(gtk::Align::Start);
    capa.set_child(Some(&marco));
    let play = gtk::Button::from_icon_name("media-playback-start-symbolic");
    play.add_css_class("genius-mix-play");
    play.set_halign(gtk::Align::Center);
    play.set_valign(gtk::Align::Center);
    play.set_tooltip_text(Some(&gettext("Play this Genius Mix")));
    capa.add_overlay(&play);
    // En la que suena, como iTunes: la carátula completa de la canción actual tapa el mosaico.
    let portada = gtk::Image::new();
    portada.set_pixel_size(2 * TESELA);
    portada.add_css_class("genius-mix-portada");
    portada.set_halign(gtk::Align::Center);
    portada.set_valign(gtk::Align::Center);
    portada.set_visible(false);
    capa.add_overlay(&portada);
    // ⏮ ⏸ ⏭ negros sólidos con borde blanco, el de pausa más grande (38 + 52 + 38 + 2 × 4 de separación).
    let controles = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    controles.add_css_class("genius-mix-controles");
    controles.set_halign(gtk::Align::Center);
    controles.set_valign(gtk::Align::Center);
    controles.set_visible(false);
    for (icono, comando, grande) in [
        (
            "media-skip-backward-symbolic",
            PlaybackCommand::PlayPreviousTrack,
            false,
        ),
        (
            "media-playback-pause-symbolic",
            PlaybackCommand::TogglePlayPause,
            true,
        ),
        (
            "media-skip-forward-symbolic",
            PlaybackCommand::SkipCurrentTrack,
            false,
        ),
    ] {
        let b = gtk::Button::from_icon_name(icono);
        b.add_css_class(if grande {
            "genius-mix-control-grande"
        } else {
            "genius-mix-control"
        });
        b.set_valign(gtk::Align::Center);
        if grande {
            b.set_widget_name("pausa");
        }
        let command_controller = command_controller.clone();
        let es_pausa = grande;
        b.connect_clicked(move |boton| {
            command_controller.dispatch_succeeded(ApplicationCommand::Playback(comando.clone()));
            if es_pausa {
                let icono = boton.icon_name().unwrap_or_default();
                boton.set_icon_name(if icono == "media-playback-pause-symbolic" {
                    "media-playback-start-symbolic"
                } else {
                    "media-playback-pause-symbolic"
                });
            }
        });
        controles.append(&b);
    }
    capa.add_overlay(&controles);
    if en_ipod {
        let insignia = gtk::Image::from_icon_name("multimedia-player-symbolic");
        insignia.add_css_class("genius-mix-insignia");
        insignia.set_halign(gtk::Align::End);
        insignia.set_valign(gtk::Align::End);
        insignia.set_tooltip_text(Some(&gettext("On iPod")));
        capa.add_overlay(&insignia);
    }
    caja.append(&capa);

    let nombre = gtk::Label::new(Some(&mix.nombre));
    nombre.add_css_class("genius-mix-nombre");
    nombre.set_ellipsize(gtk::pango::EllipsizeMode::End);
    nombre.set_max_width_chars(22);
    nombre.set_margin_top(10);
    caja.append(&nombre);
    // "Basada en…" solo en la que suena o al pasar el puntero (como iTunes); reserva su línea para no saltar.
    let basada = gtk::Label::new(Some(&basada_en(runtime, &mix.semillas)));
    basada.add_css_class("genius-mix-basada");
    basada.set_ellipsize(gtk::pango::EllipsizeMode::End);
    basada.set_max_width_chars(26);
    caja.append(&basada);
    let mut ayuda = tipo_texto(mix.tipo);
    if en_ipod {
        ayuda = format!("{ayuda} · {}", gettext("On iPod"));
    } else if !apto_classic(mix) {
        ayuda = format!(
            "{ayuda} · {}",
            gettext(
                "On the iPod this mix would drift to other music after a few songs; it plays well here, where Sustain keeps it on track."
            )
        );
    }
    capa.set_tooltip_text(Some(&ayuda));

    let reproducir = {
        let command_controller = command_controller.clone();
        let ids: Vec<TrackId> = mix
            .secuencia
            .iter()
            .filter_map(|&i| TrackId::new(i))
            .collect();
        let (caja, controles, play, sonando) = (
            caja.clone(),
            controles.clone(),
            play.clone(),
            sonando.clone(),
        );
        let (runtime, artwork_loader, portada) =
            (runtime.clone(), artwork_loader.clone(), portada.clone());
        move || {
            let Some(&track_id) = ids.first() else { return };
            crate::albums::ensure_shuffle_disabled(&command_controller);
            command_controller.dispatch_succeeded(ApplicationCommand::Playback(
                PlaybackCommand::PlayTrack {
                    track_id,
                    queue: PlaybackQueueRequest {
                        source: PlaybackQueueSource::Library,
                        ordered_track_ids: ids.clone(),
                    },
                },
            ));
            for (otra, sus_controles, su_play) in sonando.borrow_mut().drain(..) {
                otra.remove_css_class("genius-mix-sonando");
                sus_controles.set_visible(false);
                su_play.set_visible(true);
            }
            caja.add_css_class("genius-mix-sonando");
            controles.set_visible(true);
            play.set_visible(false);
            sonando.borrow_mut().push((
                caja.clone().upcast(),
                controles.clone().upcast(),
                play.clone().upcast(),
            ));
            seguir_cancion(&caja, &controles, &portada, &runtime, &artwork_loader);
        }
    };
    play.connect_clicked({
        let reproducir = reproducir.clone();
        move |_| reproducir()
    });
    let toque = gtk::GestureClick::new();
    toque.set_button(gtk::gdk::BUTTON_PRIMARY);
    toque.connect_released(move |gesto, _, _, _| {
        gesto.set_state(gtk::EventSequenceState::Claimed);
        reproducir();
    });
    marco.add_controller(toque);

    // Fijar / regenerar / quitar: menú con clic derecho o pulsación larga (no ensucian la cuadrícula).
    let menu = gtk::Popover::new();
    menu.set_parent(&capa);
    let opciones = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let fijado = prefs.borrow().fijados.contains(&mix.clave);
    let excluido = prefs.borrow().excluidos.contains(&mix.clave);
    let opcion = |texto: String| {
        let b = gtk::Button::with_label(&texto);
        b.add_css_class("flat");
        b.set_size_request(-1, 44);
        if let Some(l) = b.child().and_downcast::<gtk::Label>() {
            l.set_xalign(0.0);
        }
        opciones.append(&b);
        b
    };
    let fijar = opcion(if fijado {
        gettext("Unpin from the iPod")
    } else {
        gettext("Pin: always send this mix to the iPod")
    });
    let regenerar = opcion(gettext("Regenerate: other seed songs, same name"));
    let quitar = opcion(if excluido {
        gettext("Allow on the iPod again")
    } else {
        gettext("Exclude from the iPod")
    });
    menu.set_child(Some(&opciones));
    capa.connect_destroy({
        let menu = menu.clone();
        move |_| menu.unparent()
    });
    let abrir = {
        let menu = menu.clone();
        move |x: f64, y: f64| {
            menu.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            menu.popup();
        }
    };
    let derecho = gtk::GestureClick::new();
    derecho.set_button(gtk::gdk::BUTTON_SECONDARY);
    derecho.connect_pressed({
        let abrir = abrir.clone();
        move |_, _, x, y| abrir(x, y)
    });
    capa.add_controller(derecho);
    let largo = gtk::GestureLongPress::new();
    largo.connect_pressed(move |gesto, x, y| {
        gesto.set_state(gtk::EventSequenceState::Claimed);
        abrir(x, y);
    });
    capa.add_controller(largo);

    let cambiar = {
        let (prefs, recalcular, menu) = (prefs.clone(), recalcular.clone(), menu.clone());
        move |f: &dyn Fn(&mut Preferencias)| {
            menu.popdown();
            f(&mut prefs.borrow_mut());
            guardar_preferencias(&prefs.borrow());
            if let Some(r) = recalcular.borrow().clone() {
                r();
            }
        }
    };
    let clave = mix.clave.clone();
    fijar.connect_clicked({
        let (cambiar, clave) = (cambiar.clone(), clave.clone());
        move |_| {
            cambiar(&|p| {
                if p.fijados.contains(&clave) {
                    p.fijados.retain(|k| k != &clave);
                } else {
                    p.fijados.push(clave.clone());
                    p.excluidos.retain(|k| k != &clave);
                }
            })
        }
    });
    regenerar.connect_clicked({
        let (cambiar, clave) = (cambiar.clone(), clave.clone());
        move |_| cambiar(&|p| *p.variantes.entry(clave.clone()).or_insert(0) += 1)
    });
    quitar.connect_clicked(move |_| {
        cambiar(&|p| {
            if p.excluidos.contains(&clave) {
                p.excluidos.retain(|k| k != &clave);
            } else {
                p.excluidos.push(clave.clone());
                p.fijados.retain(|k| k != &clave);
            }
        })
    });
    caja.upcast()
}

/// Sustain300e: mientras esta mezcla suena, su mosaico muestra la carátula de la canción actual y el botón central
/// refleja pausa/reproducción (como iTunes). Revisa una vez por segundo y se detiene al dejar de sonar.
fn seguir_cancion(
    caja: &gtk::Box,
    controles: &gtk::Box,
    portada: &gtk::Image,
    runtime: &SharedRuntime,
    artwork_loader: &ArtworkLoader,
) {
    let (caja, controles, portada) = (caja.downgrade(), controles.downgrade(), portada.downgrade());
    let (runtime, artwork_loader) = (runtime.clone(), artwork_loader.clone());
    let mut ultima: Option<i64> = None;
    let mut paso = move || {
        let (Some(caja), Some(controles), Some(portada)) =
            (caja.upgrade(), controles.upgrade(), portada.upgrade())
        else {
            return glib::ControlFlow::Break;
        };
        if !caja.has_css_class("genius-mix-sonando") {
            portada.set_visible(false);
            portada.set_paintable(None::<&gtk::gdk::Paintable>);
            return glib::ControlFlow::Break;
        }
        let rt = runtime.borrow();
        let reproduciendo = matches!(
            rt.playback_state(),
            sustain_domain::PlaybackState::Playing { .. }
        );
        let mut hijo = controles.first_child();
        while let Some(h) = hijo {
            if h.widget_name() == "pausa"
                && let Some(b) = h.downcast_ref::<gtk::Button>()
            {
                b.set_icon_name(if reproduciendo {
                    "media-playback-pause-symbolic"
                } else {
                    "media-playback-start-symbolic"
                });
            }
            hijo = h.next_sibling();
        }
        let actual = match rt.playback_queue_current_track_id() {
            Some(sustain_domain::PlayableId::Library(id)) => Some(id),
            _ => None,
        };
        let clave = actual.map(|t| t.get());
        if clave != ultima {
            ultima = clave;
            let fuente = actual.and_then(|id| {
                let track = rt.library_track(id)?;
                let abs = rt.absolute_track_path(track)?;
                Some(ArtworkSource::embedded_track(
                    track.location.path().to_path_buf(),
                    abs,
                ))
            });
            portada.set_visible(false);
            if let Some(fuente) = fuente {
                let debil = portada.downgrade();
                artwork_loader.request_detail(
                    fuente,
                    Box::new(move |dec| {
                        if let (Some(p), Some(t)) = (
                            debil.upgrade(),
                            dec.detail_texture.as_ref().or(dec.tile_texture.as_ref()),
                        ) {
                            p.set_paintable(Some(t));
                            p.set_visible(true);
                        }
                    }),
                );
            }
        }
        glib::ControlFlow::Continue
    };
    paso();
    glib::timeout_add_local(Duration::from_secs(1), paso);
}
