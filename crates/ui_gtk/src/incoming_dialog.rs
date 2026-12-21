// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: vigilancia por eventos y vista previa; los originales se conservan.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use sustain_app_runtime::incoming::{
    IncomingFile, IncomingVerdict, analyze_incoming_with_exclusions, backup_library_dir,
    copy_incoming, incoming_dir, new_track_destination, remove_duplicates_already_backed_up,
};
use sustain_app_runtime::{ApplicationCommand, Track, TrackId};
use sustain_i18n::{gettext, ngettext, tr_format};

use crate::{
    SharedRuntime, command_controller::SharedCommandController,
    library_import::LibraryImportRequestedCallback,
};

type VerdictFilter = Box<dyn Fn(&IncomingVerdict) -> bool>;

/// La revisión de la carpeta; `true` la abre aunque esté pospuesta.
type Review = Rc<dyn Fn(bool)>;

thread_local! {
    /// La revisión instalada, para abrirla a mano desde el menú.
    static WATCH: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
    static WATCH_GENERATION: Cell<u64> = const { Cell::new(0) };
    static MONITORS: RefCell<Vec<gtk::gio::FileMonitor>> = const { RefCell::new(Vec::new()) };
    static REVIEW: std::cell::RefCell<Option<Review>> =
        const { std::cell::RefCell::new(None) };
}

// Sustain300e: el cambio de preferencia reconstruye los monitores sin sondeo.
pub(crate) fn refresh_watch() {
    if let Some(watch) = WATCH.with_borrow(Clone::clone) {
        watch();
    }
}

fn watch_directory(
    path: &std::path::Path,
    check: &Review,
    pending: &Rc<Cell<bool>>,
    exclusions: sustain_metadata::ImportExclusions,
) {
    let Ok(monitor) = gtk::gio::File::for_path(path).monitor_directory(
        gtk::gio::FileMonitorFlags::WATCH_MOVES,
        None::<&gtk::gio::Cancellable>,
    ) else {
        return;
    };
    monitor.connect_changed({
        let check = check.clone();
        let pending = pending.clone();
        move |_, file, other, _| {
            if file.path().is_some_and(|path| exclusions.excludes(&path))
                && other
                    .and_then(|file| file.path())
                    .is_none_or(|path| exclusions.excludes(&path))
            {
                return;
            }
            if pending.replace(true) {
                return;
            }
            let check = check.clone();
            let pending = pending.clone();
            glib::timeout_add_local_once(Duration::from_secs(2), move || {
                pending.set(false);
                refresh_watch();
                check(false);
            });
        }
    });
    MONITORS.with_borrow_mut(|monitors| monitors.push(monitor));
}

/// Cada cuánto se compara la firma de la carpeta de entrada (segundos).
const POLL_SECONDS: u32 = 60;

/// Sustain300e: firma de lo que hay en las carpetas (nombre, tamaño y fecha de cada entrada).
/// Se usa porque en un disco de red (CIFS/SMB/NFS) el sistema no avisa de los archivos que otra
/// computadora agrega a la carpeta, y la vigilancia por eventos no se entera.
fn directories_signature(paths: &[PathBuf]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for path in paths {
        let mut entries: Vec<_> = std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| {
                let meta = entry.metadata().ok();
                (
                    entry.file_name(),
                    meta.as_ref().map(std::fs::Metadata::len),
                    meta.and_then(|m| m.modified().ok()),
                )
            })
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        path.hash(&mut hasher);
        entries.hash(&mut hasher);
    }
    hasher.finish()
}

/// Sustain300e: revisa cada minuto si cambió la carpeta y, si cambió, vuelve a analizarla.
/// El trabajo con el disco de red va en un hilo aparte; la interfaz no se toca.
fn poll_directories(paths: Vec<PathBuf>, check: Review, generation: u64) {
    let last = Rc::new(Cell::new(None::<u64>));
    glib::timeout_add_seconds_local(POLL_SECONDS, move || {
        if WATCH_GENERATION.with(Cell::get) != generation {
            return glib::ControlFlow::Break;
        }
        let paths = paths.clone();
        let check = check.clone();
        let last = last.clone();
        glib::MainContext::default().spawn_local(async move {
            let work = gtk::gio::spawn_blocking(move || directories_signature(&paths));
            if let Ok(signature) = work.await {
                let changed = last.get().is_some_and(|previous| previous != signature);
                last.set(Some(signature));
                if changed {
                    check(false);
                }
            }
        });
        glib::ControlFlow::Continue
    });
}

/// Sustain300e: revisar ya la carpeta (menú de la barra lateral), aunque lo
/// que hay se haya pospuesto con "Ahora no".
pub(crate) fn review_now() {
    if let Some(review) = REVIEW.with_borrow(Clone::clone) {
        review(true);
    }
}

/// Lo que el usuario pospuso con "Ahora no": la revisión automática no vuelve a
/// abrir la ventana mientras la carpeta no tenga algo distinto.
fn postponed_path() -> PathBuf {
    std::env::var_os("SUSTAIN300E_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(sustain_domain::identity::auxiliary_data_dir)
        .join("canciones-descargadas-pospuestas.txt")
}

/// Sustain300e: registro de lo que se quitó de la entrada por estar ya en la biblioteca y respaldado.
fn log_cleanup(removed: &[PathBuf]) {
    use std::io::Write;
    let Some(dir) = postponed_path().parent().map(std::path::Path::to_path_buf) else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let Ok(mut log) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("canciones-descargadas-limpieza.log"))
    else {
        return;
    };
    let when = glib::DateTime::now_local()
        .ok()
        .and_then(|now| now.format("%F %T").ok())
        .map(|text| text.to_string())
        .unwrap_or_default();
    for path in removed {
        let _ = writeln!(log, "{when} borrado de la entrada: {}", path.display());
    }
}

fn postponed() -> std::collections::HashSet<String> {
    std::fs::read_to_string(postponed_path())
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

// Sustain300e: un archivo completado o reemplazado se vuelve a ofrecer.
fn fingerprint(file: &IncomingFile) -> String {
    let stamp = std::fs::metadata(&file.path)
        .ok()
        .map(|m| (m.len(), m.modified().ok()));
    format!("{} {stamp:?}", file.path.display())
}

fn postpone(found: &[IncomingFile]) {
    let _ = std::fs::create_dir_all(
        postponed_path()
            .parent()
            .unwrap_or(std::path::Path::new(".")),
    );
    let text: String = found
        .iter()
        .map(|file| format!("{}\n", fingerprint(file)))
        .collect();
    let _ = std::fs::write(postponed_path(), text);
}

/// Sustain300e: instala la vigilancia por eventos de la carpeta de entrada.
pub(crate) fn install_incoming_check(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    import_requested: LibraryImportRequestedCallback,
) {
    let busy = Rc::new(Cell::new(false));
    let check: Rc<dyn Fn(bool)> = {
        let parent = parent.downgrade();
        let runtime = runtime.clone();
        let command_controller = command_controller.clone();
        Rc::new(move |forced| {
            let Some(parent) = parent.upgrade() else {
                return;
            };
            // Sustain300e (modo sin red): nada del disco de red se toca en el hilo
            // de la interfaz; si no está, el hilo de trabajo devuelve vacío.
            if busy.get() {
                return;
            }
            busy.set(true);
            start_analysis(
                &parent,
                &runtime,
                &command_controller,
                &import_requested,
                &busy,
                forced,
            );
        })
    };
    REVIEW.with_borrow_mut(|review| *review = Some(check.clone()));
    WATCH.with_borrow_mut(|watch| {
        *watch = Some(Rc::new({
            let runtime = runtime.clone();
            let pending = Rc::new(Cell::new(false));
            move || {
                let generation = WATCH_GENERATION.with(|g| {
                    g.set(g.get().wrapping_add(1));
                    g.get()
                });
                MONITORS.with_borrow_mut(|monitors| {
                    for monitor in monitors.drain(..) {
                        monitor.cancel();
                    }
                });
                let dir = runtime
                    .borrow()
                    .settings()
                    .incoming_directory
                    .clone()
                    .unwrap_or_else(incoming_dir);
                let excluded_folders = runtime
                    .borrow()
                    .settings()
                    .library
                    .resolved_excluded_folders();
                // Sustain300e: descubrir subcarpetas fuera del hilo de GTK.
                let work = gtk::gio::spawn_blocking(move || {
                    fn directories(
                        path: &std::path::Path,
                        out: &mut Vec<PathBuf>,
                        exclusions: &sustain_metadata::ImportExclusions,
                    ) {
                        if exclusions.excludes(path) {
                            return;
                        }
                        out.push(path.to_owned());
                        if let Ok(entries) = std::fs::read_dir(path) {
                            for entry in entries.flatten() {
                                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                                    directories(&entry.path(), out, exclusions);
                                }
                            }
                        }
                    }
                    let exclusions =
                        sustain_metadata::ImportExclusions::new(excluded_folders, Vec::new());
                    let mut paths = Vec::new();
                    if dir.is_dir() {
                        directories(&dir, &mut paths, &exclusions);
                    } else {
                        let mut parent = dir.parent();
                        while let Some(path) = parent {
                            if path.is_dir() {
                                paths.push(path.to_owned());
                                break;
                            }
                            parent = path.parent();
                        }
                    }
                    (paths, exclusions)
                });
                let check = check.clone();
                let pending = pending.clone();
                glib::MainContext::default().spawn_local(async move {
                    if let Ok((paths, exclusions)) = work.await {
                        if WATCH_GENERATION.with(Cell::get) != generation {
                            return;
                        }
                        poll_directories(paths.clone(), check.clone(), generation);
                        for path in paths {
                            watch_directory(&path, &check, &pending, exclusions.clone());
                        }
                        check(false);
                    }
                });
            }
        }))
    });
    crate::startup_maintenance::defer("vigilante de canciones nuevas", refresh_watch);
}

fn start_analysis(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    import_requested: &LibraryImportRequestedCallback,
    busy: &Rc<Cell<bool>>,
    forced: bool,
) {
    let (tracks, root, service, dir, excluded_folders, store) = {
        let runtime = runtime.borrow();
        (
            runtime.library_tracks().to_vec(),
            runtime.settings().library_path().map(PathBuf::from),
            runtime.metadata_service(),
            runtime
                .settings()
                .incoming_directory
                .clone()
                .unwrap_or_else(incoming_dir),
            runtime.settings().library.resolved_excluded_folders(),
            runtime.podcast_library_store(),
        )
    };
    let Some(service) = service else {
        busy.set(false);
        return;
    };
    // Sustain300e: esperar el resultado sin despertar GTK mientras se revisa la entrada.
    let work = gtk::gio::spawn_blocking(move || {
        let _trace = sustain_app_runtime::startup_trace::task("revisar canciones nuevas");
        if dir.is_dir() {
            let Some(store) = store else {
                return Vec::new();
            };
            let Ok(files) = store.podcast_downloaded_paths() else {
                return Vec::new();
            };
            let exclusions = sustain_metadata::ImportExclusions::new(excluded_folders, files);
            let mut found = analyze_incoming_with_exclusions(
                &dir,
                &tracks,
                root.as_deref(),
                service.as_ref(),
                &exclusions,
            );
            // Sustain300e: automatización privada opcional; en público solo se borra
            // después de seleccionar las canciones en la vista previa y pulsar Aplicar.
            if std::env::var_os("SUSTAIN300E_LIMPIAR_ENTRADA").is_some_and(|v| v == "1") {
                let removed = remove_duplicates_already_backed_up(
                    &found,
                    &tracks,
                    root.as_deref(),
                    &backup_library_dir(),
                );
                if !removed.is_empty() {
                    log_cleanup(&removed);
                    found.retain(|file| !removed.contains(&file.path));
                }
            }
            found
        } else {
            Vec::new()
        }
    });
    let parent = parent.clone();
    let command_controller = command_controller.clone();
    let import_requested = import_requested.clone();
    let runtime = runtime.clone();
    let busy = busy.clone();
    glib::MainContext::default().spawn_local(async move {
        match work.await {
            Ok(found) if !found.is_empty() => {
                let postponed = !forced && {
                    let seen = postponed();
                    found.iter().all(|file| seen.contains(&fingerprint(file)))
                };
                if postponed {
                    busy.set(false);
                } else {
                    show_preview(
                        &parent,
                        &runtime,
                        &command_controller,
                        &import_requested,
                        found,
                        &busy,
                    );
                }
            }
            _ => busy.set(false),
        }
    });
}

fn show_preview(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    import_requested: &LibraryImportRequestedCallback,
    found: Vec<IncomingFile>,
    busy: &Rc<Cell<bool>>,
) {
    let window = gtk::Window::builder()
        .title(gettext("New Songs"))
        .transient_for(parent)
        .modal(true)
        .default_width(640)
        .default_height(480)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);

    let heading = gtk::Label::new(Some(&tr_format!(
        ngettext(
            "{count} new song",
            "{count} new songs",
            u32::try_from(found.len()).unwrap_or(u32::MAX)
        ),
        count = found.len()
    )));
    heading.add_css_class("title-3");
    heading.set_xalign(0.0);
    content.append(&heading);

    let artwork_loader = runtime.borrow().metadata_service().map(|service| {
        crate::artwork_loader::ArtworkLoader::new(
            service,
            glib::user_cache_dir().join("sustain/incoming-artwork"),
        )
    });
    let selections = Rc::new(RefCell::new(Vec::new()));
    let list = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let library_label = |track_id: &TrackId| {
        runtime
            .borrow()
            .library_tracks()
            .iter()
            .find(|track| track.id == *track_id)
            .map(|track| {
                let ext = track
                    .location
                    .relative_path
                    .as_path()
                    .extension()
                    .map(|e| e.to_string_lossy().to_ascii_uppercase())
                    .unwrap_or_default();
                match track.metadata.bitrate_kbps {
                    Some(kbps) => format!("{ext} \u{b7} {kbps} kbps"),
                    None => ext,
                }
            })
            .unwrap_or_default()
    };
    let groups: [(&str, VerdictFilter); 6] = [
        (
            "Will be added to the library",
            Box::new(|v| matches!(v, IncomingVerdict::New)),
        ),
        (
            "Better than the one you have: will replace it (plays, rating and playlists are kept; the old file is deleted)",
            Box::new(|v| matches!(v, IncomingVerdict::Better(_))),
        ),
        (
            "Already in equal or better quality: select to delete the incoming copy after verifying the library and its backup",
            Box::new(|v| matches!(v, IncomingVerdict::NotBetter(_))),
        ),
        (
            "Cannot be read: left in the folder",
            Box::new(|v| matches!(v, IncomingVerdict::Unreadable)),
        ),
        (
            "Video versions (intro, pauses or spoken parts): left in the folder",
            Box::new(|v| matches!(v, IncomingVerdict::VideoVersion)),
        ),
        (
            "Repeated in the folder in better quality: left in the folder",
            Box::new(|v| matches!(v, IncomingVerdict::RepeatedInFolder)),
        ),
    ];
    for (title, belongs) in &groups {
        let members: Vec<&IncomingFile> = found.iter().filter(|f| belongs(&f.verdict)).collect();
        if members.is_empty() {
            continue;
        }
        let header = gtk::Label::new(Some(&format!("{} ({})", gettext(*title), members.len())));
        header.add_css_class("heading");
        header.set_xalign(0.0);
        header.set_wrap(true);
        header.set_margin_top(8);
        list.append(&header);
        // Sustain300e: dos líneas por canción (nombre arriba; formato y lo
        // que ya tienes abajo, atenuado) para leerla de un vistazo.
        for file in members {
            let row = gtk::Box::new(gtk::Orientation::Vertical, 1);
            row.set_margin_start(12);
            row.set_margin_top(3);
            let name = gtk::Label::new(Some(&file.label()));
            name.set_xalign(0.0);
            name.set_hexpand(true);
            name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            name.set_tooltip_text(Some(&format!("{}\n{}", file.label(), file.path.display())));
            let select = gtk::CheckButton::new();
            let eligible = matches!(
                file.verdict,
                IncomingVerdict::New | IncomingVerdict::Better(_)
            );
            // Sustain300e: reemplazar audio o borrar una copia exige marcarla a propósito.
            select.set_active(matches!(file.verdict, IncomingVerdict::New));
            select.set_sensitive(eligible || matches!(file.verdict, IncomingVerdict::NotBetter(_)));
            let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            top.append(&select);
            let cover = gtk::Image::from_icon_name("audio-x-generic-symbolic");
            cover.set_pixel_size(48);
            cover.set_size_request(48, 48);
            top.append(&cover);
            if let Some(loader) = &artwork_loader {
                let cover = cover.downgrade();
                loader.request_thumbnail(
                    crate::artwork_loader::ArtworkSource::embedded_track(
                        file.path.clone(),
                        file.path.clone(),
                    ),
                    Box::new(move |artwork| {
                        if let Some(cover) = cover.upgrade()
                            && let Some(texture) = artwork.tile_texture.as_ref()
                        {
                            cover.set_paintable(Some(texture));
                        }
                    }),
                );
            }
            top.append(&name);
            row.append(&top);
            selections.borrow_mut().push((file.path.clone(), select));
            if let Some(metadata) = &file.metadata {
                let album = gtk::Label::new(metadata.album.as_deref());
                album.set_xalign(0.0);
                album.set_ellipsize(gtk::pango::EllipsizeMode::End);
                row.append(&album);
            }
            let mut detail = file.quality_label();
            if let IncomingVerdict::Better(id) | IncomingVerdict::NotBetter(id) = &file.verdict {
                detail.push_str(&tr_format!(
                    gettext("  (you have: {current})"),
                    current = library_label(id)
                ));
            }
            let detail = gtk::Label::new(Some(&detail));
            detail.set_xalign(0.0);
            detail.set_wrap(true);
            detail.add_css_class("dim-label");
            detail.add_css_class("caption");
            row.append(&detail);
            list.append(&row);
        }
    }
    let scroller = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    content.append(&scroller);

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_halign(gtk::Align::End);
    let later = gtk::Button::with_label(&gettext("Not Now"));
    let apply = gtk::Button::with_label(&gettext("Apply"));
    apply.add_css_class("suggested-action");
    actions.append(&later);
    actions.append(&apply);
    content.append(&actions);
    window.set_child(Some(&content));

    let found = Rc::new(found);
    window.connect_close_request({
        let artwork_loader = artwork_loader.clone();
        let found = found.clone();
        let busy = busy.clone();
        move |_| {
            let _ = &artwork_loader;
            postpone(&found);
            busy.set(false);
            glib::idle_add_local_once(|| {
                if let Some(review) = REVIEW.with_borrow(Clone::clone) {
                    review(false);
                }
            });
            glib::Propagation::Proceed
        }
    });
    later.connect_clicked({
        let window = window.downgrade();
        let found = found.clone();
        move |_| {
            postpone(&found);
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    apply.connect_clicked({
        let window = window.downgrade();
        let runtime = runtime.clone();
        let command_controller = command_controller.clone();
        let import_requested = import_requested.clone();
        let found = found.clone();
        move |button| {
            button.set_sensitive(false);
            let selected: Vec<_> = found
                .iter()
                .filter(|file| {
                    selections
                        .borrow()
                        .iter()
                        .any(|(path, check)| *path == file.path && check.is_active())
                })
                .cloned()
                .collect();
            postpone(&found);
            if let Some(window) = window.upgrade() {
                apply_changes(
                    &runtime,
                    &command_controller,
                    &import_requested,
                    &selected,
                    &window,
                );
                window.close();
            }
        }
    });
    window.present();
}

/// Sustain300e: copia sin quitar originales en un hilo (puede ser lento por la red) y luego, en el hilo
/// principal, importa las nuevas y pide los reemplazos.
fn apply_changes(
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    import_requested: &LibraryImportRequestedCallback,
    found: &[IncomingFile],
    parent: &gtk::Window,
) {
    let Some(root) = runtime
        .borrow()
        .settings()
        .library_path()
        .map(PathBuf::from)
    else {
        return;
    };
    let found = found.to_vec();
    let staging = sustain_domain::identity::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("incoming");
    let tracks = runtime.borrow().library_tracks().to_vec();
    let work = gtk::gio::spawn_blocking(move || {
        let date = glib::DateTime::now_local()
            .ok()
            .and_then(|now| now.format("%F-%H%M%S").ok())
            .map_or_else(|| "sin-fecha".to_owned(), |text| text.to_string());
        let mut new_paths = Vec::new();
        let mut named = Vec::new();
        let mut replacements = Vec::new();
        let mut errors = Vec::new();
        let _ = std::fs::create_dir_all(&staging);
        for (n, file) in found.iter().enumerate() {
            let result: std::io::Result<()> = (|| {
                match &file.verdict {
                    IncomingVerdict::New => {
                        let target = new_track_destination(&root, file);
                        if let Some(parent) = target.parent() {
                            std::fs::create_dir_all(parent)?;
                        }
                        copy_incoming(&file.path, &target)?;
                        // Sustain300e: conservar siempre el original.
                        if let Some(metadata) = &file.metadata {
                            let genre = library_genre(
                                &tracks,
                                metadata.artist.as_deref(),
                                metadata.genre.as_deref(),
                            );
                            let names = file.named_from_file;
                            if names || genre.is_some() {
                                named.push((
                                    target.clone(),
                                    metadata.artist.clone().filter(|_| names),
                                    metadata.title.clone().filter(|_| names),
                                    genre,
                                ));
                            }
                        }
                        new_paths.push(target);
                    }
                    IncomingVerdict::Better(track_id) => {
                        let ext = file
                            .path
                            .extension()
                            .map(|e| e.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let staged = staging.join(format!("{date}-{n}.{ext}"));
                        copy_incoming(&file.path, &staged)?;
                        replacements.push((*track_id, staged));
                    }
                    // Sustain300e: los descartes permanecen en la entrada.
                    IncomingVerdict::NotBetter(_) => {
                        let removed = remove_duplicates_already_backed_up(
                            std::slice::from_ref(file),
                            &tracks,
                            Some(&root),
                            &backup_library_dir(),
                        );
                        if removed.is_empty() {
                            return Err(std::io::Error::other(gettext(
                                "The incoming copy was kept because the library file or its verified backup is unavailable.",
                            )));
                        }
                        log_cleanup(&removed);
                    }
                    IncomingVerdict::VideoVersion | IncomingVerdict::RepeatedInFolder => {}
                    // Ilegible: quizá aún se está descargando; se queda.
                    IncomingVerdict::Unreadable => {}
                }
                Ok(())
            })();
            if let Err(error) = result {
                errors.push(format!("{}: {error}", file.path.display()));
            }
        }
        (new_paths, named, replacements, errors)
    });
    let parent = parent.transient_for().unwrap_or_else(|| parent.clone());
    let command_controller = command_controller.clone();
    let import_requested = import_requested.clone();
    let runtime = runtime.clone();
    glib::MainContext::default().spawn_local(async move {
        if let Ok((new_paths, named, replacements, errors)) = work.await {
            if !errors.is_empty() {
                gtk::AlertDialog::builder()
                    .message(gettext("Some songs could not be copied"))
                    .detail(errors.join("\n"))
                    .build()
                    .show(Some(&parent));
            }
            for error in &errors {
                eprintln!("Sustain300e: canciones nuevas: {error}");
            }
            for (track_id, path) in replacements {
                command_controller.dispatch_succeeded(
                    ApplicationCommand::ReplaceTrackAudioFromFile { track_id, path },
                );
            }
            // La importación espera a que terminen los reemplazos: Sustain no
            // importa mientras hay archivos de canciones cambiando.
            if !new_paths.is_empty() {
                let runtime = runtime.clone();
                let import_requested = import_requested.clone();
                let mut new_paths = Some(new_paths);
                let command_controller = command_controller.clone();
                glib::timeout_add_local(Duration::from_millis(500), move || {
                    if runtime.borrow().track_file_replacements_pending() {
                        return glib::ControlFlow::Continue;
                    }
                    if let Some(paths) = new_paths.take() {
                        let _ = import_requested(paths);
                        // Sustain300e: las que no traían artista/título reciben los del nombre del archivo en la
                        // base cuando la importación las registre.
                        apply_names_when_imported(&runtime, &command_controller, named.clone());
                    }
                    glib::ControlFlow::Break
                });
            }
        }
    });
}

/// Sustain300e: ruta importada, artista, título y género que se anotan en la base.
type NewTrackData = (PathBuf, Option<String>, Option<String>, Option<String>);

/// Sustain300e: una canción nueva sin género útil ("Music", "Latin Music" o uno que la
/// biblioteca no usa) toma el género más frecuente de su artista.
fn library_genre(tracks: &[Track], artist: Option<&str>, genre: Option<&str>) -> Option<String> {
    let generic =
        |g: &str| g.eq_ignore_ascii_case("music") || g.eq_ignore_ascii_case("latin music");
    let known = |g: &str| {
        tracks
            .iter()
            .any(|t| t.metadata.genre.as_deref() == Some(g))
    };
    if genre.is_some_and(|g| !generic(g) && known(g)) {
        return None;
    }
    let artist = artist?.to_lowercase();
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    for track in tracks {
        if track
            .metadata
            .artist
            .as_deref()
            .is_some_and(|a| a.to_lowercase() == artist)
            && let Some(g) = track.metadata.genre.as_deref()
            && !generic(g)
        {
            *counts.entry(g).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map(|(g, _)| g.to_owned())
}

/// Sustain300e: espera (hasta 2 min) a que cada archivo importado tenga su pista y le pone artista y título.
fn apply_names_when_imported(
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    mut pending: Vec<NewTrackData>,
) {
    if pending.is_empty() {
        return;
    }
    let runtime = runtime.clone();
    let command_controller = command_controller.clone();
    let mut tries = 0;
    glib::timeout_add_local(Duration::from_secs(2), move || {
        tries += 1;
        let root = runtime
            .borrow()
            .settings()
            .library_path()
            .map(PathBuf::from);
        let Some(root) = root else {
            return glib::ControlFlow::Break;
        };
        let found: Vec<_> = {
            let runtime = runtime.borrow();
            pending
                .iter()
                .filter_map(|(path, artist, title, genre)| {
                    runtime
                        .library_tracks()
                        .iter()
                        .find(|t| t.location.relative_path.resolve(&root) == *path)
                        .map(|t| (t.id, artist.clone(), title.clone(), genre.clone()))
                })
                .collect()
        };
        for (track_id, artist, title, genre) in &found {
            let mut change = sustain_app_runtime::MetadataChange::default();
            if let Some(artist) = artist {
                change.artist = sustain_app_runtime::FieldChange::Set(artist.clone());
            }
            if let Some(title) = title {
                change.title = sustain_app_runtime::FieldChange::Set(title.clone());
            }
            if let Some(genre) = genre {
                change.genre = sustain_app_runtime::FieldChange::Set(genre.clone());
            }
            command_controller.dispatch_succeeded(ApplicationCommand::UpdateMetadata {
                track_id: *track_id,
                change: Box::new(change),
            });
        }
        let done: Vec<PathBuf> = {
            let runtime = runtime.borrow();
            runtime
                .library_tracks()
                .iter()
                .map(|t| t.location.relative_path.resolve(&root))
                .filter(|p| pending.iter().any(|(q, ..)| q == p))
                .collect()
        };
        pending.retain(|(p, ..)| !done.contains(p));
        if pending.is_empty() || tries >= 60 {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firma_cambia_al_entrar_un_archivo_sin_avisos_del_sistema() {
        let dir =
            std::env::temp_dir().join(format!("sustain-incoming-firma-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("datos de prueba");
        let paths = vec![dir.clone()];
        let vacia = directories_signature(&paths);
        assert_eq!(vacia, directories_signature(&paths));
        std::fs::write(dir.join("nueva.flac"), b"abc").expect("datos de prueba");
        let con_archivo = directories_signature(&paths);
        assert_ne!(vacia, con_archivo);
        std::fs::write(dir.join("nueva.flac"), b"abcdef").expect("datos de prueba");
        assert_ne!(con_archivo, directories_signature(&paths));
        std::fs::remove_dir_all(dir).expect("datos de prueba");
    }

    #[test]
    fn monitor_detecta_archivo_nuevo_sin_sondeo() {
        crate::test_support::with_gtk(|| {
            let dir = std::env::temp_dir()
                .join(format!("sustain-incoming-monitor-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("datos de prueba");
            let calls = Rc::new(Cell::new(0));
            let observed = calls.clone();
            let check: Review = Rc::new(move |_| observed.set(observed.get() + 1));
            watch_directory(&dir, &check, &Rc::new(Cell::new(false)), Default::default());
            std::fs::write(dir.join("test.mp3"), b"test").expect("datos de prueba");
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while calls.get() == 0 && std::time::Instant::now() < deadline {
                glib::MainContext::default().iteration(false);
                std::thread::sleep(Duration::from_millis(10));
            }
            MONITORS.with_borrow_mut(|monitors| {
                for monitor in monitors.drain(..) {
                    monitor.cancel();
                }
            });
            assert!(calls.get() > 0);
            std::fs::remove_dir_all(dir).expect("datos de prueba");
        });
    }
}
