// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: datos sintéticos, interacción, tamaños y capturas reproducibles.
use super::*;
use std::time::Duration;
fn fixture(id: i64, count: usize) -> PodcastSubscription {
    PodcastSubscription{id,oldest_first:false,keep_limit:0,last_checked:Some(1_796_000_000),artwork_path:None,feed_url:format!("https://example.org/{id}/rss"),auto_download:3,delete_after_days:None,
        feed:sustain_domain::PodcastFeed{title:format!("Programa de prueba {id}"),author:"Autor de prueba".into(),description:"Un programa sobre música, tecnología y conversaciones. Cada semana compartimos historias y recomendaciones para escuchar en cualquier lugar.".into(),artwork_url:None,youtube:false,
            episodes:(0..count).map(|index|PodcastEpisode{checked:true,explicit:Some(index%2==0),downloaded_bytes:0,id:index as i64+1,guid:format!("{index}"),title:format!("Episodio {index}: historias, música y conversaciones"),description:"Una conversación sobre los discos y las historias que recordamos. Descubrimos nuevas canciones y escuchamos a sus autores.".into(),media_url:format!("https://example.org/{index}.mp3"),published:"2026-11-26T12:00:00Z".into(),duration_seconds:6995,position_seconds:if index==0{120}else{0},listened:index%3==2,downloaded_path:None,artwork_url:None,artwork_path:None}).collect()}}
}
fn page() -> Rc<PodcastPage> {
    let store = std::sync::Arc::new(
        sustain_library_store::SqliteLibraryStore::open_in_memory().expect("base temporal"),
    );
    let directory = std::env::temp_dir().join("sustain-podcasts-layout-test");
    let (worker, _) = PodcastWorker::start_with_preferences(
        store,
        directory.clone(),
        sustain_domain::PodcastDefaults {
            refresh_minutes: 0,
            ..Default::default()
        },
    )
    .expect("trabajador de prueba");
    PodcastPage::new(
        worker,
        Rc::new(RefCell::new(sustain_app_runtime::ApplicationRuntime::new())),
        Rc::new(|| {}),
        directory,
    )
}
#[test]
fn dates_and_durations_use_local_calendar() {
    let zone = chrono::FixedOffset::west_opt(6 * 3600).expect("zona");
    let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 27).expect("fecha");
    assert_eq!(
        format_date("2026-11-28T02:00:00Z", today, &zone),
        gettext("Today")
    );
    assert_eq!(
        format_date("2026-11-27T02:00:00Z", today, &zone),
        gettext("Yesterday")
    );
    assert_eq!(
        format_date("Thu, 26 Nov 2026 02:16:24 +0000", today, &zone),
        format!("25 {} 2026", gettext("Nov"))
    );
    assert_eq!(
        format_date("invalid", today, &zone),
        gettext("Unknown date")
    );
    assert_eq!(format_duration(6995), "1:56:35");
    assert_eq!(format_duration(59), "0:59");
    assert_eq!(format_duration(360000), "100:00:00");
}

#[test]
fn episode_cover_prefers_episode_artwork_and_falls_back_to_program() {
    let dir = std::env::temp_dir().join(format!("sustain-podcast-cover-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("carpeta temporal");
    let program_art = dir.join("program.jpg");
    let episode_art = dir.join("episode.jpg");
    std::fs::write(&program_art, b"program").expect("escribir portada programa");
    std::fs::write(&episode_art, b"episode").expect("escribir portada episodio");

    let mut sub = fixture(1, 2);
    sub.artwork_path = Some(program_art.clone());
    sub.feed.episodes[0].artwork_path = Some(episode_art.clone());
    sub.feed.episodes[1].artwork_path = None;

    assert_eq!(
        views::episode_cover(&sub, &sub.feed.episodes[0]),
        Some(episode_art.as_path())
    );
    assert_eq!(
        views::episode_cover(&sub, &sub.feed.episodes[1]),
        Some(program_art.as_path())
    );
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn filters_and_order_preserve_episode_identity() {
    let mut item = fixture(1, 6);
    assert_eq!(views::ordered_indices(&item, true), vec![0, 1, 3, 4]);
    item.oldest_first = true;
    assert_eq!(views::ordered_indices(&item, true), vec![4, 3, 1, 0]);
    assert_eq!(views::ordered_indices(&item, false), vec![5, 4, 3, 2, 1, 0]);
}
#[test]
fn three_views_fit_with_sidebar_and_download_state_is_live() {
    crate::test_support::with_gtk(|| {
        let page = page();
        assert_eq!(
            page.content.visible_child_name().as_deref(),
            Some("catalog")
        );
        page.update(vec![fixture(1, 772), fixture(2, 10)]);
        assert_eq!(
            page.content.visible_child_name().as_deref(),
            Some("programs"),
            "abre los programas guardados"
        );
        for mode in [View::Unplayed, View::Programs, View::List] {
            page.mode.set(mode);
            page.show_current();
            assert_eq!(
                page.content.visible_child_name().as_deref(),
                Some(mode.name())
            );
            assert!(
                page.widget.measure(gtk::Orientation::Horizontal, -1).0 <= 1100,
                "cabe junto a la barra lateral"
            );
        }
        page.mode.set(View::Programs);
        page.show_current();
        // Sustain300e: las filas virtuales se enlazan al mostrar la ventana.
        let window = gtk::Window::builder()
            .default_width(1100)
            .default_height(650)
            .child(&page.widget)
            .build();
        window.present();
        for _ in 0..20 {
            while glib::MainContext::default().pending() {
                glib::MainContext::default().iteration(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let key = (1, "0".into());
        page.event(PodcastEvent::DownloadState {
            id: 1,
            guid: "0".into(),
            active: true,
        });
        assert!(page.pending.borrow().contains(&key));
        assert!(
            page.download_widgets.borrow()[&key]
                .iter()
                .filter_map(glib::WeakRef::upgrade)
                .all(|widget| widget.visible_child_name().as_deref() == Some("busy"))
        );
        page.event(PodcastEvent::DownloadState {
            id: 1,
            guid: "0".into(),
            active: false,
        });
        assert!(!page.pending.borrow().contains(&key));
        window.set_child(None::<&gtk::Widget>);
        window.destroy();
        let weak = page.widget.downgrade();
        drop(page);
        drop(window);
        for _ in 0..20 {
            while glib::MainContext::default().pending() {
                glib::MainContext::default().iteration(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            weak.upgrade().is_none(),
            "las señales no retienen la página"
        );
    });
}
#[test]
fn synthetic_previews_render_in_light_and_dark() {
    crate::test_support::with_gtk(|| {
        let Some(directory) = std::env::var_os("SUSTAIN_PODCAST_PREVIEW_DIR").map(PathBuf::from)
        else {
            return;
        };
        std::fs::create_dir_all(&directory).expect("carpeta de capturas de prueba");
        let _ = sustain_i18n::init();
        let art = directory.join("cover.png");
        let mut pixels = Vec::with_capacity(300 * 300 * 4);
        for y in 0i32..300 {
            for x in 0i32..300 {
                let circle = (x - 150).pow(2) + (y - 140).pow(2) < 85 * 85;
                let mic = (142..158).contains(&x) && (85..180).contains(&y)
                    || (110..190).contains(&x) && (195..205).contains(&y);
                pixels.extend_from_slice(if mic {
                    &[245, 250, 250, 255]
                } else if circle {
                    &[24, 127, 137, 255]
                } else {
                    &[22, 66, 79, 255]
                });
            }
        }
        gtk::gdk::MemoryTexture::new(
            300,
            300,
            gtk::gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_owned(pixels),
            1200,
        )
        .save_to_png(&art)
        .expect("portada sintética");
        let mut items = vec![fixture(1, 772), fixture(2, 10), fixture(3, 20)];
        for item in &mut items {
            item.artwork_path = Some(art.clone());
        }
        let page = page();
        page.catalog_open.set(false);
        page.update(items);
        let window = gtk::Window::builder()
            .default_width(1100)
            .default_height(620)
            .decorated(false)
            .child(&page.widget)
            .build();
        window.present();
        for dark in [false, true] {
            if let Some(settings) = gtk::Settings::default() {
                settings.set_gtk_application_prefer_dark_theme(dark);
            }
            for mode in [View::Unplayed, View::Programs, View::List] {
                page.mode.set(mode);
                page.expanded.borrow_mut().insert(1);
                page.show_current();
                snapshot(
                    &window,
                    &page.widget,
                    &directory.join(format!(
                        "{}-{}.png",
                        mode.name(),
                        if dark { "dark" } else { "light" }
                    )),
                );
            }
            let mut preview = fixture(1, 60);
            preview.artwork_path = Some(art.clone());
            page.preview(Rc::new(preview));
            snapshot(
                &window,
                &page.widget,
                &directory.join(format!(
                    "preview-{}.png",
                    if dark { "dark" } else { "light" }
                )),
            );
        }
        let button = gtk::Button::new();
        options::open(&page, &button, None);
        for window in gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Window>().ok())
        {
            if window.title().as_deref() == Some(gettext("Podcast Defaults").as_str())
                && let Some(child) = window.child().and_downcast::<gtk::Box>()
            {
                snapshot(&window, &child, &directory.join("defaults.png"));
                window.close();
            }
        }
        window.close();
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_application_prefer_dark_theme(false);
        }
    });
}
fn snapshot(window: &gtk::Window, widget: &gtk::Box, path: &std::path::Path) {
    let context = glib::MainContext::default();
    let until = std::time::Instant::now() + Duration::from_millis(200);
    while std::time::Instant::now() < until {
        while context.pending() {
            context.iteration(false);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(
        &snapshot,
        f64::from(widget.width()),
        f64::from(widget.height()),
    );
    let node = snapshot.to_node().expect("nodo de renderizado");
    let texture = window
        .renderer()
        .expect("renderizador")
        .render_texture(&node, None);
    texture.save_to_png(path).expect("captura PNG");
}

// Sustain300e: abrir una suscripcion grande mantiene acotados los widgets.
#[test]
fn opening_3600_episodes_builds_at_most_32_rows() {
    crate::test_support::with_gtk(|| {
        let page = page();
        let items = vec![fixture(1, 3600)];
        // Sustain300e: calienta GTK con la pagina vacia antes de medir la apertura de datos.
        let window = gtk::Window::builder()
            .default_width(1100)
            .default_height(650)
            .child(&page.widget)
            .build();
        window.present();
        for _ in 0..20 {
            while glib::MainContext::default().pending() {
                glib::MainContext::default().iteration(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let before = synthetic_usage();
        let started = std::time::Instant::now();
        page.update(items);
        let update_elapsed = started.elapsed();
        for _ in 0..20 {
            while glib::MainContext::default().pending() {
                glib::MainContext::default().iteration(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let after = synthetic_usage();
        let count = page.episode_rows_built.get();
        assert!(count > 0 && count <= 32, "filas construidas: {count}");
        println!(
            "test apertura sintetica: {count} filas; preparar {:?}; ventana {:?} (incluye espera GTK de 100 ms); CPU {} ticks; RSS +{} KiB",
            update_elapsed,
            started.elapsed(),
            after.0.saturating_sub(before.0),
            after.1.saturating_sub(before.1)
        );
        let scroll = page
            .detail
            .last_child()
            .expect("lista")
            .downcast::<gtk::ScrolledWindow>()
            .expect("desplazamiento");
        let adjustment = scroll.vadjustment();
        adjustment.set_value(adjustment.upper() - adjustment.page_size());
        for _ in 0..20 {
            while glib::MainContext::default().pending() {
                glib::MainContext::default().iteration(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            page.download_widgets
                .borrow()
                .get(&(1, "3598".into()))
                .is_some_and(|widgets| widgets.iter().any(|widget| widget.upgrade().is_some())),
            "carga el ultimo episodio pendiente al desplazarse"
        );
        window.destroy();
    });
}

// Sustain300e: medicion local con datos sinteticos; ticks segun CLK_TCK del chroot.
fn synthetic_usage() -> (u64, u64) {
    let stat = std::fs::read_to_string("/proc/self/stat").expect("estadisticas del proceso");
    let fields: Vec<_> = stat
        .rsplit_once(") ")
        .expect("campos del proceso")
        .1
        .split_whitespace()
        .collect();
    let cpu = fields[11].parse::<u64>().expect("tiempo de usuario")
        + fields[12].parse::<u64>().expect("tiempo de sistema");
    let status = std::fs::read_to_string("/proc/self/status").expect("memoria del proceso");
    let rss = status
        .lines()
        .find(|line| line.starts_with("VmRSS:"))
        .expect("RSS")
        .split_whitespace()
        .nth(1)
        .expect("valor RSS")
        .parse()
        .expect("RSS numerico");
    (cpu, rss)
}

// Sustain300e: la lista muestra estados y abre los ajustes del programa seleccionado.
#[test]
fn list_has_unplayed_markers_and_program_settings() {
    crate::test_support::with_gtk(|| {
        fn descendants(widget: &gtk::Widget) -> Vec<gtk::Widget> {
            let mut result = vec![widget.clone()];
            let mut child = widget.first_child();
            while let Some(current) = child {
                result.extend(descendants(&current));
                child = current.next_sibling();
            }
            result
        }
        let page = page();
        page.update(vec![fixture(1, 3)]);
        page.expanded.borrow_mut().insert(1);
        page.mode.set(View::List);
        page.show_current();
        let window = gtk::Window::builder()
            .default_width(1100)
            .default_height(650)
            .child(&page.widget)
            .build();
        window.present();
        for _ in 0..20 {
            while glib::MainContext::default().pending() {
                glib::MainContext::default().iteration(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let widgets = descendants(page.table.upcast_ref());
        for marker in ["●", "◐"] {
            assert!(
                widgets
                    .iter()
                    .filter_map(|w| w.downcast_ref::<gtk::Label>())
                    .any(|label| label.text() == marker),
                "indicador {marker}"
            );
        }
        let list = widgets
            .iter()
            .find_map(|w| w.downcast_ref::<gtk::ListView>())
            .expect("lista");
        let selection = list
            .model()
            .and_downcast::<gtk::SingleSelection>()
            .expect("selección");
        selection.set_selected(1);
        widgets
            .iter()
            .filter_map(|w| w.downcast_ref::<gtk::Button>())
            .find(|b| b.label().as_deref() == Some(gettext("Settings…").as_str()))
            .expect("ajustes")
            .emit_clicked();
        let dialogs: Vec<_> = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Window>().ok())
            .filter(|w| w != &window)
            .collect();
        assert!(
            dialogs
                .iter()
                .any(|w| w.title().as_deref() == Some(gettext("Podcast settings").as_str())),
            "abre los ajustes del programa desde una fila de episodio"
        );
        for dialog in dialogs {
            dialog.close();
        }
        window.destroy();
    });
}
