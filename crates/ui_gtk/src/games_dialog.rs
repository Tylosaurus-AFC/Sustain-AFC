// SPDX-License-Identifier: GPL-3.0-or-later
//! Sustain300e: ventana Juegos del iPod (Click Wheel, `.ipg`). Ver docs/IPOD-GAMES.md.
//!
//! Izquierda: la biblioteca de juegos del PC (`<datos>/juegos`), con búsqueda, filtro de
//! compatibilidad con este iPod y casillas para instalar. Derecha: lo que el iPod lleva en `Games_RO`, con sus
//! partidas. Toda operación corre en un hilo y, antes de escribir el iPod, respalda la autorización
//! (`IC-Info.sidb`) y las partidas. Escribir el iPod exige `SUSTAIN300E_PERMITIR_ESCRIBIR_IPOD=1`, como la
//! sincronización.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use sustain_i18n::{gettext, tr_format};
use sustain_ipod_games::biblioteca::{Biblioteca, Filtro, Importacion};
use sustain_ipod_games::compat::{Familia, Veredicto, veredicto};
use sustain_ipod_games::{autorizacion, dispositivo, operaciones};

fn data_dir() -> PathBuf {
    sustain_domain::identity::auxiliary_data_dir().join("juegos")
}

fn puede_escribir() -> bool {
    std::env::var_os("SUSTAIN300E_PERMITIR_ESCRIBIR_IPOD").is_some_and(|v| v == "1")
}

fn espacio_libre(raiz: &Path) -> Option<u64> {
    gio::File::for_path(raiz)
        .query_filesystem_info("filesystem::free", None::<&gio::Cancellable>)
        .ok()
        .map(|i| i.attribute_uint64("filesystem::free"))
}

fn tamano(bytes: u64) -> String {
    glib::format_size(bytes).to_string()
}

fn sello() -> String {
    glib::DateTime::now_local()
        .and_then(|d| d.format("%Y%m%d-%H%M%S"))
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "respaldo".into())
}

/// Respaldo previo a toda escritura: autorización y partidas (pequeños), en `juegos/respaldos/<sello>`.
fn respaldo_previo(raiz: &Path) -> Result<PathBuf, String> {
    let destino = data_dir().join("respaldos").join(sello());
    operaciones::respaldar(
        raiz,
        &destino,
        Some(&[
            sustain_ipod_games::IC_INFO,
            sustain_ipod_games::GAMEDATA_RW,
            sustain_ipod_games::GAMESTATS_WO,
        ]),
    )
    .map_err(|e| e.to_string())?;
    Ok(destino)
}

enum Tarea {
    Diagnosticar,
    PrepararIopenpod,
    Recuperar(operaciones::Pendiente, bool),
    Importar(Vec<PathBuf>),
    Instalar(Vec<PathBuf>),
    Desinstalar(Vec<String>),
    Respaldar,
}

struct Estado {
    raiz: PathBuf,
    familia: Familia,
    biblioteca: Option<Biblioteca>,
    dispositivo: Option<dispositivo::Estado>,
    marcados: BTreeSet<String>,
    marcados_ipod: BTreeSet<String>,
}

pub(crate) fn open(parent: Option<&gtk::Window>, mount: &Path) {
    // Sin FamilyID legible el iPod es desconocido: no se supone Classic y no se instala nada.
    let identidad = autorizacion::identidad(mount);
    let desconocido = identidad.familia().is_none();
    let familia = identidad.familia().unwrap_or(Familia::SinJuegos);
    let window = gtk::Window::builder()
        .title(gettext("Games"))
        .default_width(980)
        .default_height(620)
        .modal(false)
        .build();
    if let Some(p) = parent {
        window.set_transient_for(Some(p));
    }
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let barra = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let buscar = gtk::SearchEntry::new();
    buscar.set_hexpand(true);
    buscar.set_placeholder_text(Some(&gettext("Search games")));
    let compatibles = gtk::CheckButton::with_label(&tr_format!(
        gettext("Only compatible with {model}"),
        model = if desconocido {
            gettext("this iPod (unknown model)")
        } else {
            familia.nombre().to_owned()
        }
    ));
    compatibles.set_active(true);
    let importar = gtk::Button::with_label(&gettext("Add Games…"));
    let importar_carpeta = gtk::Button::with_label(&gettext("Add Folder…"));
    let respaldar = gtk::Button::with_label(&gettext("Back Up Games"));
    for w in [
        buscar.upcast_ref::<gtk::Widget>(),
        compatibles.upcast_ref(),
        importar.upcast_ref(),
        importar_carpeta.upcast_ref(),
        respaldar.upcast_ref(),
    ] {
        barra.append(w);
    }
    root.append(&barra);

    let paneles = gtk::Paned::new(gtk::Orientation::Horizontal);
    paneles.set_vexpand(true);
    paneles.set_position(560);
    let lista_bib = gtk::ListBox::new();
    lista_bib.set_selection_mode(gtk::SelectionMode::None);
    let lista_ipod = gtk::ListBox::new();
    lista_ipod.set_selection_mode(gtk::SelectionMode::None);
    for (lista, titulo, panel_start) in [
        (&lista_bib, gettext("Library"), true),
        (&lista_ipod, gettext("On This iPod"), false),
    ] {
        let caja = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let t = gtk::Label::new(Some(&titulo));
        t.add_css_class("heading");
        t.set_xalign(0.0);
        caja.append(&t);
        let sc = gtk::ScrolledWindow::new();
        sc.set_vexpand(true);
        sc.set_child(Some(lista));
        caja.append(&sc);
        if panel_start {
            paneles.set_start_child(Some(&caja));
        } else {
            paneles.set_end_child(Some(&caja));
        }
    }
    root.append(&paneles);

    let pie = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let estado_lbl = gtk::Label::new(None);
    estado_lbl.set_xalign(0.0);
    estado_lbl.set_hexpand(true);
    estado_lbl.set_wrap(true);
    let spinner = gtk::Spinner::new();
    let diagnosticar = gtk::Button::with_label(&gettext("Diagnose"));
    let iopenpod = gtk::Button::with_label(&gettext("Authorize with iOpenPod…"));
    iopenpod.set_tooltip_text(Some(&gettext(
        "Backs up the iPod's authorization and databases, then opens iOpenPod; the authorization itself is done and confirmed there.",
    )));
    let desinstalar = gtk::Button::with_label(&gettext("Remove from iPod"));
    let instalar = gtk::Button::with_label(&gettext("Install on iPod"));
    instalar.add_css_class("suggested-action");
    pie.append(&estado_lbl);
    pie.append(&spinner);
    pie.append(&diagnosticar);
    pie.append(&iopenpod);
    pie.append(&desinstalar);
    pie.append(&instalar);
    root.append(&pie);
    window.set_child(Some(&root));

    let estado = Rc::new(RefCell::new(Estado {
        raiz: mount.to_owned(),
        familia,
        biblioteca: Biblioteca::abrir(&data_dir()).ok(),
        dispositivo: dispositivo::escanear(mount).ok(),
        marcados: BTreeSet::new(),
        marcados_ipod: BTreeSet::new(),
    }));

    let ui = Rc::new(Ui {
        estado: estado.clone(),
        lista_bib,
        lista_ipod,
        buscar: buscar.clone(),
        compatibles: compatibles.clone(),
        estado_lbl,
        spinner,
        botones: vec![
            importar.clone(),
            importar_carpeta.clone(),
            respaldar.clone(),
            instalar.clone(),
            desinstalar.clone(),
            diagnosticar.clone(),
            iopenpod.clone(),
        ],
    });
    ui.refrescar();
    if desconocido {
        ui.aviso(&gettext(
            "Unknown iPod model (no readable FamilyID): nothing will be installed.",
        ));
    } else if !puede_escribir() {
        ui.aviso(&gettext(
            "Read-only: writing to the iPod is disabled (SUSTAIN300E_PERMITIR_ESCRIBIR_IPOD).",
        ));
    } else if estado
        .borrow()
        .dispositivo
        .as_ref()
        .is_some_and(|d| d.autorizacion.is_none())
    {
        ui.aviso(&gettext(
            "This iPod has no IC-Info.sidb: installed games will not start until it is authorized for their accounts.",
        ));
    }

    {
        let ui = ui.clone();
        buscar.connect_search_changed(move |_| ui.refrescar());
    }
    {
        let ui = ui.clone();
        compatibles.connect_toggled(move |_| ui.refrescar());
    }
    {
        let ui = ui.clone();
        let w = window.clone();
        importar.connect_clicked(move |_| {
            let filtro = gtk::FileFilter::new();
            filtro.set_name(Some(&gettext("iPod games")));
            filtro.add_suffix("ipg");
            let filtros = gio::ListStore::new::<gtk::FileFilter>();
            filtros.append(&filtro);
            let d = gtk::FileDialog::builder()
                .title(gettext("Add Games…"))
                .modal(true)
                .filters(&filtros)
                .build();
            let ui = ui.clone();
            d.open_multiple(Some(&w), None::<&gio::Cancellable>, move |r| {
                let Ok(m) = r else { return };
                let rutas: Vec<PathBuf> = (0..m.n_items())
                    .filter_map(|i| m.item(i).and_downcast::<gio::File>().and_then(|f| f.path()))
                    .collect();
                ui.correr(Tarea::Importar(rutas));
            });
        });
    }
    {
        let ui = ui.clone();
        let w = window.clone();
        importar_carpeta.connect_clicked(move |_| {
            let d = gtk::FileDialog::builder()
                .title(gettext("Add Folder…"))
                .modal(true)
                .build();
            let ui = ui.clone();
            d.select_folder(Some(&w), None::<&gio::Cancellable>, move |r| {
                let Some(dir) = r.ok().and_then(|f| f.path()) else {
                    return;
                };
                // .ipg de la carpeta y juegos ya preparados (una carpeta Games_RO o la raíz de un iPod).
                let rutas = sustain_ipod_games::biblioteca::expandir(&dir).unwrap_or_default();
                ui.correr(Tarea::Importar(rutas));
            });
        });
    }
    {
        let ui = ui.clone();
        respaldar.connect_clicked(move |_| ui.correr(Tarea::Respaldar));
    }
    {
        let ui = ui.clone();
        diagnosticar.connect_clicked(move |_| ui.correr(Tarea::Diagnosticar));
    }
    {
        let ui = ui.clone();
        let w = window.clone();
        iopenpod.connect_clicked(move |_| {
            let ui = ui.clone();
            let dialogo = gtk::AlertDialog::builder()
                .message(gettext("Authorize games with iOpenPod?"))
                .detail(gettext(
                    "Sustain backs up IC-Info.sidb and the iPod databases first and then opens iOpenPod. iOpenPod writes the authorization after its own confirmation; Sustain does not create or change it. Afterwards, close iOpenPod and press Diagnose.",
                ))
                .buttons([gettext("Cancel"), gettext("Back Up and Open iOpenPod")])
                .cancel_button(0)
                .default_button(0)
                .build();
            dialogo.choose(Some(&w), None::<&gio::Cancellable>, move |r| {
                if r == Ok(1) {
                    ui.correr(Tarea::PrepararIopenpod);
                }
            });
        });
    }
    // Una desinstalación que se cortó: se ofrece terminarla o deshacerla (las dos verifican el respaldo antes).
    if let Some(p) = operaciones::pendientes(mount).into_iter().next() {
        let ui = ui.clone();
        let dialogo = gtk::AlertDialog::builder()
            .message(tr_format!(
                gettext("Removing {game} did not finish."),
                game = p.carpeta.clone()
            ))
            .detail(gettext(
                "Its files were backed up first. Put it back on the iPod, or finish removing it?",
            ))
            .buttons([
                gettext("Later"),
                gettext("Put It Back"),
                gettext("Finish Removing"),
            ])
            .cancel_button(0)
            .default_button(1)
            .build();
        dialogo.choose(Some(&window), None::<&gio::Cancellable>, move |r| match r {
            Ok(1) => ui.correr(Tarea::Recuperar(p.clone(), true)),
            Ok(2) => ui.correr(Tarea::Recuperar(p.clone(), false)),
            _ => {}
        });
    }
    {
        let ui = ui.clone();
        instalar.connect_clicked(move |_| {
            let rutas: Vec<PathBuf> = {
                let e = ui.estado.borrow();
                let Some(b) = e.biblioteca.as_ref() else {
                    return;
                };
                b.fichas
                    .iter()
                    .filter(|f| e.marcados.contains(&f.sha256))
                    .map(|f| b.ruta_paquete(f))
                    .collect()
            };
            if !rutas.is_empty() {
                ui.correr(Tarea::Instalar(rutas));
            }
        });
    }
    {
        let ui = ui.clone();
        let w = window.clone();
        desinstalar.connect_clicked(move |_| {
            let guids: Vec<String> = ui.estado.borrow().marcados_ipod.iter().cloned().collect();
            if guids.is_empty() {
                return;
            }
            let ui = ui.clone();
            let dialogo = gtk::AlertDialog::builder()
                .message(gettext("Remove the selected games from the iPod?"))
                .detail(gettext(
                    "A copy is kept on this computer first. Saved games stay on the iPod.",
                ))
                .buttons([gettext("Cancel"), gettext("Remove")])
                .cancel_button(0)
                .default_button(0)
                .build();
            dialogo.choose(Some(&w), None::<&gio::Cancellable>, move |r| {
                if r == Ok(1) {
                    ui.correr(Tarea::Desinstalar(guids.clone()));
                }
            });
        });
    }
    window.present();
}

struct Ui {
    estado: Rc<RefCell<Estado>>,
    lista_bib: gtk::ListBox,
    lista_ipod: gtk::ListBox,
    buscar: gtk::SearchEntry,
    compatibles: gtk::CheckButton,
    estado_lbl: gtk::Label,
    spinner: gtk::Spinner,
    botones: Vec<gtk::Button>,
}

fn vaciar(l: &gtk::ListBox) {
    while let Some(c) = l.first_child() {
        l.remove(&c);
    }
}

fn fila(titulo: &str, detalle: &str, imagen: Option<&Path>) -> (gtk::Box, gtk::CheckButton) {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    b.set_margin_top(4);
    b.set_margin_bottom(4);
    let check = gtk::CheckButton::new();
    b.append(&check);
    let pic = gtk::Picture::new();
    pic.set_size_request(64, 48);
    pic.set_content_fit(gtk::ContentFit::Contain);
    if let Some(p) = imagen {
        pic.set_filename(Some(p));
    }
    b.append(&pic);
    let textos = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let t = gtk::Label::new(Some(titulo));
    t.set_xalign(0.0);
    t.add_css_class("heading");
    let d = gtk::Label::new(Some(detalle));
    d.set_xalign(0.0);
    d.set_wrap(true);
    d.add_css_class("dim-label");
    textos.append(&t);
    textos.append(&d);
    b.append(&textos);
    (b, check)
}

impl Ui {
    fn aviso(&self, t: &str) {
        self.estado_lbl.set_text(t);
    }

    fn refrescar(self: &Rc<Self>) {
        vaciar(&self.lista_bib);
        vaciar(&self.lista_ipod);
        let e = self.estado.borrow();
        let instalados: BTreeSet<String> = e
            .dispositivo
            .iter()
            .flat_map(|d| d.juegos.iter().filter_map(|j| j.guid.clone()))
            .collect();
        if let Some(b) = e.biblioteca.as_ref() {
            let texto = self.buscar.text();
            let filtro = Filtro {
                texto: (!texto.is_empty()).then_some(texto.as_str()),
                familia: Some(e.familia),
                solo_compatibles: self.compatibles.is_active(),
            };
            for f in b.buscar(&filtro) {
                let v = veredicto(e.familia, &f.plataformas);
                let compat = match v {
                    Veredicto::Compatible => gettext("compatible"),
                    Veredicto::Dudoso => gettext("compatibility not verified"),
                    Veredicto::Incompatible => gettext("not for this iPod"),
                };
                let mut detalle = format!(
                    "{} · {} · {} · {compat}",
                    f.version,
                    f.editor.clone().unwrap_or_default(),
                    tamano(f.tamano_instalado)
                );
                let ya = instalados.contains(&f.guid);
                if ya {
                    detalle.push_str(&format!(" · {}", gettext("on the iPod")));
                }
                let (w, check) = fila(&f.nombre, &detalle, b.ruta_caratula(f).as_deref());
                check.set_sensitive(!ya && v == Veredicto::Compatible && puede_escribir());
                check.set_active(e.marcados.contains(&f.sha256));
                let sha = f.sha256.clone();
                let estado = self.estado.clone();
                check.connect_toggled(move |c| {
                    let mut e = estado.borrow_mut();
                    if c.is_active() {
                        e.marcados.insert(sha.clone());
                    } else {
                        e.marcados.remove(&sha);
                    }
                });
                self.lista_bib.append(&w);
            }
        }
        if let Some(d) = e.dispositivo.as_ref() {
            for j in &d.juegos {
                let mut detalle = format!(
                    "{} · {} · {}",
                    j.version.clone().unwrap_or_default(),
                    j.carpeta,
                    tamano(j.bytes)
                );
                if j.tiene_partidas {
                    detalle.push_str(&format!(" · {}", gettext("has saved games")));
                }
                if let Some(p) = &j.problema {
                    detalle.push_str(&format!(" · ⚠ {p}"));
                }
                let art = e
                    .raiz
                    .join(sustain_ipod_games::GAMES_RO)
                    .join(&j.carpeta)
                    .join("iTunesArtwork");
                let (w, check) = fila(
                    j.nombre.as_deref().unwrap_or(&j.carpeta),
                    &detalle,
                    art.is_file().then_some(art.as_path()),
                );
                check.set_sensitive(puede_escribir());
                let guid = j.guid.clone().unwrap_or_else(|| j.carpeta.clone());
                let estado = self.estado.clone();
                check.connect_toggled(move |c| {
                    let mut e = estado.borrow_mut();
                    if c.is_active() {
                        e.marcados_ipod.insert(guid.clone());
                    } else {
                        e.marcados_ipod.remove(&guid);
                    }
                });
                self.lista_ipod.append(&w);
            }
        }
    }

    fn ocupado(&self, si: bool) {
        self.spinner.set_spinning(si);
        for b in &self.botones {
            b.set_sensitive(!si);
        }
    }

    fn correr(self: &Rc<Self>, tarea: Tarea) {
        let escribe = matches!(
            tarea,
            Tarea::Instalar(_) | Tarea::Desinstalar(_) | Tarea::Recuperar(..)
        );
        if escribe && !puede_escribir() {
            return;
        }
        self.ocupado(true);
        self.aviso(&gettext("Working…"));
        let raiz = self.estado.borrow().raiz.clone();
        let familia = self.estado.borrow().familia;
        let (tx, rx) = async_channel::bounded::<String>(1);
        std::thread::spawn(move || {
            let informe = ejecutar(&raiz, familia, tarea);
            let _ = tx.send_blocking(informe);
        });
        let ui = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let informe = rx
                .recv()
                .await
                .unwrap_or_else(|_| gettext("The operation stopped unexpectedly."));
            {
                let mut e = ui.estado.borrow_mut();
                e.biblioteca = Biblioteca::abrir(&data_dir()).ok();
                e.dispositivo = dispositivo::escanear(&e.raiz).ok();
                e.marcados.clear();
                e.marcados_ipod.clear();
            }
            ui.ocupado(false);
            ui.refrescar();
            ui.aviso(&informe);
        });
    }
}

/// Corre en un hilo; devuelve un informe legible.
fn ejecutar(raiz: &Path, familia: Familia, tarea: Tarea) -> String {
    match tarea {
        Tarea::Diagnosticar => diagnostico(raiz, "diagnostico"),
        Tarea::PrepararIopenpod => preparar_iopenpod(raiz),
        Tarea::Recuperar(p, revertir) => match operaciones::recuperar(raiz, &p, revertir) {
            Ok(_) if revertir => {
                tr_format!(gettext("{game} is back on the iPod."), game = p.carpeta)
            }
            Ok(_) => tr_format!(gettext("{game} removed (copy kept)"), game = p.carpeta),
            Err(e) => e.to_string(),
        },
        Tarea::Importar(rutas) => {
            let mut bib = match Biblioteca::abrir(&data_dir()) {
                Ok(b) => b,
                Err(e) => return e.to_string(),
            };
            let (mut nuevos, mut duplicados, mut fallos) = (0, 0, Vec::new());
            for r in rutas {
                match bib.importar(&r) {
                    Ok((Importacion::Duplicado, _)) => duplicados += 1,
                    Ok(_) => nuevos += 1,
                    Err(e) => fallos.push(format!(
                        "{}: {e}",
                        r.file_name().unwrap_or_default().to_string_lossy()
                    )),
                }
            }
            let mut t = tr_format!(
                gettext("{new} added, {dup} already in the library."),
                new = nuevos,
                dup = duplicados
            );
            if !fallos.is_empty() {
                t.push(' ');
                t.push_str(&fallos.join("; "));
            }
            t
        }
        Tarea::Respaldar => {
            let destino = data_dir()
                .join("respaldos")
                .join(format!("{}-completo", sello()));
            match operaciones::respaldar(raiz, &destino, None) {
                Ok(m) => tr_format!(
                    gettext("Backed up {count} files to {path}."),
                    count = m.archivos.len(),
                    path = destino.display().to_string()
                ),
                Err(e) => e.to_string(),
            }
        }
        Tarea::Instalar(rutas) => {
            if let Err(e) = respaldo_previo(raiz) {
                return tr_format!(
                    gettext("Nothing was written: the backup failed ({error})."),
                    error = e
                );
            }
            let _ = operaciones::limpiar_preparacion(raiz);
            let mut hechos = Vec::new();
            let mut fallos = Vec::new();
            for r in rutas {
                let op = operaciones::Opciones {
                    familia: Some(familia),
                    espacio_libre: espacio_libre(raiz),
                    ..Default::default()
                };
                match operaciones::instalar(raiz, &r, &op) {
                    Ok(i) => hechos.push(i.nombre),
                    Err(e) => fallos.push(e.to_string()),
                }
            }
            let mut t = tr_format!(gettext("Installed: {list}."), list = hechos.join(", "));
            if !fallos.is_empty() {
                t.push(' ');
                t.push_str(&fallos.join("; "));
            }
            t
        }
        Tarea::Desinstalar(guids) => {
            if let Err(e) = respaldo_previo(raiz) {
                return tr_format!(
                    gettext("Nothing was written: the backup failed ({error})."),
                    error = e
                );
            }
            let destino = data_dir()
                .join("respaldos")
                .join(format!("{}-desinstalados", sello()));
            let mut t = Vec::new();
            for g in guids {
                match operaciones::desinstalar(raiz, &g, &destino) {
                    Ok(d) => t.push(tr_format!(
                        gettext("{game} removed (copy kept)"),
                        game = d.guid
                    )),
                    Err(e) => t.push(e.to_string()),
                }
            }
            t.join("; ")
        }
    }
}

fn base_iopenpod() -> PathBuf {
    std::env::var_os("SUSTAIN300E_IOPENPOD")
        .map(PathBuf::from)
        .unwrap_or_else(|| glib::user_data_dir().join("iopenpod/iOpenPod"))
}

/// Diagnóstico de solo lectura; deja una línea en `juegos/registro.jsonl` (sin datos personales ni de llaves).
fn diagnostico(raiz: &Path, evento: &str) -> String {
    let catalogo = autorizacion::ruta_catalogo_iopenpod(&base_iopenpod())
        .and_then(|p| autorizacion::catalogo_iopenpod(&p));
    let d = match autorizacion::diagnosticar(raiz, catalogo.as_ref()) {
        Ok(d) => d,
        Err(e) => return e.to_string(),
    };
    let _ = autorizacion::registrar(&data_dir().join("registro.jsonl"), evento, &d, "");
    let mut t = d.conclusiones.join(" · ");
    let id = &d.identidad;
    t.push_str(&format!(
        " · FamilyID {} · firmware {} · {} {}",
        id.updater_family_id
            .or(id.family_id)
            .map_or_else(|| "?".into(), |n| n.to_string()),
        id.firmware.clone().unwrap_or_else(|| "?".into()),
        id.modelo.clone().unwrap_or_default(),
        id.guid_final.clone().unwrap_or_default(),
    ));
    if catalogo.is_some() {
        let en_coleccion = d
            .juegos
            .iter()
            .filter(|j| j.en_coleccion_iopenpod == Some(true))
            .count();
        t.push_str(&format!(
            " · {en_coleccion}/{} {}",
            d.juegos.len(),
            gettext("installed games match iOpenPod's collection")
        ));
    }
    for (cuenta, juegos) in &d.cuentas_requeridas {
        t.push_str(&format!("\n{cuenta}: {}", juegos.join(", ")));
    }
    t
}

/// Respalda `IC-Info.sidb` y las bases (`iPod_Control/iTunes`), registra el estado y abre iOpenPod.
fn preparar_iopenpod(raiz: &Path) -> String {
    let destino = data_dir()
        .join("respaldos")
        .join(format!("{}-antes-de-iopenpod", sello()));
    if let Err(e) = operaciones::respaldar(
        raiz,
        &destino,
        Some(&[
            "iPod_Control/iTunes",
            sustain_ipod_games::GAMEDATA_RW,
            sustain_ipod_games::GAMESTATS_WO,
        ]),
    ) {
        return tr_format!(
            gettext("Nothing was written: the backup failed ({error})."),
            error = e.to_string()
        );
    }
    let informe = diagnostico(raiz, "antes-de-iopenpod");
    let ejecutable = base_iopenpod().join("iOpenPod");
    match std::process::Command::new(&ejecutable).spawn() {
        Ok(_) => tr_format!(
            gettext(
                "Backup in {path}. iOpenPod is open: authorize there, close it and press Diagnose. {report}"
            ),
            path = destino.display().to_string(),
            report = informe
        ),
        Err(e) => tr_format!(
            gettext("Backup in {path}, but iOpenPod could not be opened ({error})."),
            path = destino.display().to_string(),
            error = e.to_string()
        ),
    }
}
