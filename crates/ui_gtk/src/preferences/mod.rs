// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use std::cell::RefCell;
use std::path::PathBuf;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use sustain_i18n::gettext;

use super::{
    PREFERENCES_WIDTH, WINDOW_SHADOW_MARGIN, command_controller::SharedCommandController,
    library_consolidation::LibraryConsolidationRequestedCallback,
    library_scan::LibraryScanRequestedCallback, shortcuts::register_preferences_accelerator,
};

mod about_tab;
mod playback_tab;
pub(crate) use about_tab::open_documentation;
mod analysis_tab;
mod encoding_tab;
mod lastfm_section;
mod library_tab;
mod online_tab;
mod setting_scale;
mod sharing_tab;
mod shuffle_tab;
mod switch_row;
mod views_tab;

thread_local! {
    /// The open Preferences window, if any. Preferences is one window:
    /// its tabs install the runtime's single-slot observers (library task,
    /// Smart Shuffle state), so a second window would take them over from
    /// the first. Cleared when the window closes.
    static OPEN_PREFERENCES: RefCell<Option<OpenPreferences>> = const { RefCell::new(None) };
}

/// The open Preferences window and the tab strip that switches its pages.
#[derive(Clone)]
struct OpenPreferences {
    window: gtk::Window,
    tabs: PreferencesTabs,
}

/// The grouped tab buttons, by the page each shows.
#[derive(Clone)]
struct PreferencesTabs {
    buttons: Vec<(&'static str, gtk::ToggleButton)>,
    stack: gtk::Stack,
    scroll: gtk::ScrolledWindow,
}

impl PreferencesTabs {
    /// Show the page named `tab`, or General for a name that is not a
    /// tab. Activating the grouped toggle fires its handler, which sets
    /// the visible stack page.
    fn show(&self, tab: &str) {
        // Sustain300e: estructura de pestañas estilo iTunes 10-12 conservando
        // los destinos públicos anteriores (General agrupa Vistas e Importación
        // de CD; Reproducción agrupa Audio y Smart Shuffle; Avanzado agrupa
        // Biblioteca, Análisis y Acerca de).
        let category = match tab {
            TAB_VIEWS | TAB_LIBRARY | TAB_ENCODING => TAB_LIBRARY,
            TAB_PLAYBACK | TAB_SHUFFLE => TAB_PLAYBACK,
            TAB_ANALYSIS | TAB_ABOUT | TAB_ADVANCED => TAB_ADVANCED,
            TAB_SHARING | TAB_ONLINE | TAB_DEVICES => tab,
            _ => TAB_LIBRARY,
        };
        if let Some((_, button)) = self.buttons.iter().find(|(name, _)| *name == category) {
            button.set_active(true);
            self.stack.set_visible_child_name(category);
            self.scroll.vadjustment().set_value(0.0);
        }
    }
}

/// Re-applies the Views preferences to the live UI (sidebar rows, Now
/// Playing chips) the moment a toggle changes, so the user doesn't have
/// to relaunch. Created in the main window where those widgets live and
/// threaded down to the Views tab.
pub(crate) type ViewSettingsChangedCallback = std::rc::Rc<dyn Fn()>;

/// Re-files the library lists the moment the sort-tag preference
/// changes, so the switch shows its effect while Preferences is open.
pub(crate) type SortTagsChangedCallback = std::rc::Rc<dyn Fn()>;

/// What Preferences asks of the main window, where the widgets a
/// preference acts on live.
#[derive(Clone)]
pub(crate) struct PreferencesHooks {
    pub(crate) scan_requested: LibraryScanRequestedCallback,
    pub(crate) consolidation_requested: LibraryConsolidationRequestedCallback,
    pub(crate) view_settings_changed: ViewSettingsChangedCallback,
    pub(crate) sort_tags_changed: SortTagsChangedCallback,
}

/// Pixel size of the icon stacked above each tab label. The strip is
/// intentionally taller than the GTK default chrome — matching the
/// integrated top bar convention noted in CLAUDE.md and giving the
/// dominant icon room to breathe.
const TAB_ICON_SIZE: i32 = 28;

/// Wrap-width budget (in average character widths) for muted helper text
/// and any wrapping label inside the Preferences window. Picked so the
/// helper text wraps within the pinned `PREFERENCES_WIDTH` panel rather
/// than pushing the window wider — labels with `wrap = true` request
/// their natural width otherwise, and the stack's `hhomogeneous = true`
/// would propagate that to every tab.
pub(super) const HELPER_MAX_WIDTH_CHARS: i32 = 56;

/// Baseline width-in-characters target for wrapping labels. Required
/// alongside `max_width_chars`: GTK4's `Label::max-width-chars` only
/// bounds the *natural* width request once `width-chars` is set,
/// otherwise it behaves as a ceiling for ellipsize-mode only and the
/// label requests its full unwrapped single-line width — silently
/// widening the Stack page and the whole window. A low value (10) lets
/// the label minimum stay tiny while the ceiling kicks in for wrapping.
pub(super) const HELPER_MIN_WIDTH_CHARS: i32 = 10;

/// Semantic visual width of the library-path entry, in average character
/// widths. The entry remains editable for arbitrarily long paths —
/// `gtk::Text` scrolls horizontally inside the field — but the field's
/// natural-width request is bounded to this many chars, so a long
/// path does not push the Library page (and therefore the window)
/// wider than the panel.
pub(super) const PATH_ENTRY_VISIBLE_CHARS: i32 = 36;

const TAB_ADVANCED: &str = "advanced";
const TAB_DEVICES: &str = "devices";

const TAB_PLAYBACK: &str = "playback";
const TAB_LIBRARY: &str = "library";
const TAB_ENCODING: &str = "encoding";
const TAB_ANALYSIS: &str = "analysis";
const TAB_SHARING: &str = "sharing";
const TAB_ONLINE: &str = "online";
const TAB_SHUFFLE: &str = "shuffle";
const TAB_VIEWS: &str = "views";
const TAB_ABOUT: &str = "about";

pub(crate) fn install_preferences_action(
    app: &gtk::Application,
    window: &gtk::ApplicationWindow,
    command_controller: SharedCommandController,
    database_path: PathBuf,
    hooks: PreferencesHooks,
) {
    if app.lookup_action("preferences").is_some() {
        return;
    }

    // The action carries the tab to land on as a string target, so any
    // widget can open Preferences at a specific page (e.g. the CD page's
    // "Encoding Settings" button → the Encoding tab). Ctrl+, lands on the
    // Library tab.
    let preferences = gio::SimpleAction::new("preferences", Some(glib::VariantTy::STRING));
    let window = window.clone();
    let command_controller = command_controller.clone();
    preferences.connect_activate(move |_action, parameter| {
        let initial_tab = parameter
            .and_then(glib::Variant::str)
            .filter(|tab| TABS.contains(tab))
            .unwrap_or(TAB_LIBRARY);
        open_preferences_window(
            &window,
            command_controller.clone(),
            database_path.clone(),
            hooks.clone(),
            initial_tab,
        );
    });
    app.add_action(&preferences);
    register_preferences_accelerator(app);
}

/// Every valid Preferences tab id, so an action target naming an unknown tab
/// falls back to the Library landing rather than a blank stack page.
const TABS: [&str; 11] = [
    TAB_LIBRARY,
    TAB_PLAYBACK,
    TAB_DEVICES,
    TAB_ADVANCED,
    TAB_ENCODING,
    TAB_ANALYSIS,
    TAB_ONLINE,
    TAB_SHARING,
    TAB_SHUFFLE,
    TAB_VIEWS,
    TAB_ABOUT,
];

/// Build the status bar's "cog + Settings" entry.
///
/// Lives in the status bar's bottom-left cluster, to the right of the
/// sidebar collapse toggle (#164). Icon-plus-label so a user with no
/// iTunes muscle memory can find Preferences without hunting; power
/// users still have the Ctrl+, accelerator registered by
/// [`install_preferences_action`]. Flat chrome — no border or button
/// background until `:hover` / `:active` — so it reads as status-bar
/// furniture rather than a primary action.
pub(crate) fn settings_button(
    window: &gtk::ApplicationWindow,
    command_controller: SharedCommandController,
    database_path: PathBuf,
    hooks: PreferencesHooks,
) -> gtk::Button {
    let icon = gtk::Image::from_icon_name("preferences-system-symbolic");
    icon.set_pixel_size(14);
    icon.add_css_class("status-bar-settings-icon");

    let label = gtk::Label::new(Some(&gettext("Settings")));
    label.set_xalign(0.0);

    let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    content.append(&icon);
    content.append(&label);

    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("status-bar-settings-button");
    button.set_child(Some(&content));
    button.set_tooltip_text(Some(&gettext("Preferences (Ctrl+,)")));

    let window = window.clone();
    let command_controller = command_controller.clone();
    button.connect_clicked(move |_| {
        open_preferences_window(
            &window,
            command_controller.clone(),
            database_path.clone(),
            hooks.clone(),
            TAB_LIBRARY,
        );
    });

    button
}

fn open_preferences_window(
    parent: &impl IsA<gtk::Window>,
    command_controller: SharedCommandController,
    database_path: PathBuf,
    hooks: PreferencesHooks,
    initial_tab: &str,
) {
    // Another request while Preferences is open (it is modal, so only the
    // exported action can make one) brings the open window forward, on
    // the tab it asks for.
    if let Some(open) = OPEN_PREFERENCES.with_borrow(Clone::clone) {
        open.tabs.show(initial_tab);
        open.window.present();
        return;
    }
    let window = gtk::Window::builder()
        .title(gettext("Preferences"))
        .decorated(false)
        .transient_for(parent)
        .modal(true)
        .default_width(PREFERENCES_WIDTH + WINDOW_SHADOW_MARGIN * 2)
        .resizable(false)
        .build();
    window.add_css_class("app-window");

    let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
    frame.add_css_class("preferences-frame");
    frame.set_hexpand(true);
    frame.set_vexpand(true);
    frame.set_margin_top(WINDOW_SHADOW_MARGIN);
    frame.set_margin_end(WINDOW_SHADOW_MARGIN);
    frame.set_margin_bottom(WINDOW_SHADOW_MARGIN);
    frame.set_margin_start(WINDOW_SHADOW_MARGIN);
    // Width is pinned here, and this floor is the SOLE reason the chrome
    // stays a stable width across tab switches: every page is built to fit
    // within `PREFERENCES_WIDTH`, so this minimum dominates them all. The
    // stack is intentionally not `hhomogeneous` (see the warning below it),
    // so do not weaken or remove this floor without restoring some other
    // width pin. Height is free (`-1`) so the window auto-sizes to the
    // visible tab, per the issue #17 spec.
    frame.set_size_request(PREFERENCES_WIDTH, -1);

    let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
    panel.add_css_class("preferences-panel");
    panel.set_hexpand(true);
    panel.set_vexpand(true);
    panel.set_overflow(gtk::Overflow::Hidden);

    let stack = gtk::Stack::new();
    stack.add_css_class("preferences-stack");
    // Both dimensions are deliberately NON-homogeneous. Variable height
    // (`vhomogeneous = false`) lets the window snap to the visible page's
    // natural height (issue #17); stable width comes from the frame's
    // `PREFERENCES_WIDTH` floor above, not from the stack.
    //
    // ⚠ DO NOT set `hhomogeneous = true`. Combined with
    // `vhomogeneous = false` it drives a GTK4 `Stack` width-for-height
    // feedback that balloons this `resizable(false)` window to the full
    // monitor width when a page far shorter than the others (About)
    // becomes visible — but ONLY on a fractional-scaled (HiDPI) Wayland
    // surface. It is invisible at 1x, so `cargo test` and headless CI will
    // never catch a regression here: any change to the stack/frame sizing
    // must be checked on a real HiDPI display. See #53.
    stack.set_hhomogeneous(false);
    stack.set_vhomogeneous(false);
    stack.set_transition_type(gtk::StackTransitionType::None);

    // Sustain300e: seis categorías en el orden de iTunes 10-12:
    // General (Vistas + Importación de CD), Reproducción (Audio + Smart Shuffle),
    // Compartir, En línea (equivalente a Tienda), Dispositivos y Avanzado
    // (Biblioteca + Análisis de audio + Acerca de).
    let views_page = views_tab::build(command_controller.clone(), hooks.view_settings_changed);
    let encoding_page = encoding_tab::build(command_controller.clone());
    stack.add_named(
        &combined_page(vec![views_page, encoding_page]),
        Some(TAB_LIBRARY),
    );

    let playback_page = playback_tab::build(command_controller.clone());
    let shuffle_page = shuffle_tab::build(window.upcast_ref(), command_controller.clone());
    stack.add_named(
        &combined_page(vec![playback_page, shuffle_page]),
        Some(TAB_PLAYBACK),
    );

    stack.add_named(
        &sharing_tab::build(command_controller.clone()),
        Some(TAB_SHARING),
    );
    stack.add_named(
        &combined_page(vec![
            online_tab::build(command_controller.clone()),
            lastfm_section::build(command_controller.clone()),
        ]),
        Some(TAB_ONLINE),
    );
    stack.add_named(&devices_page(), Some(TAB_DEVICES));

    let library_page = library_tab::build(
        window.upcast_ref(),
        &database_path,
        command_controller.clone(),
        hooks.scan_requested,
        hooks.consolidation_requested,
        hooks.sort_tags_changed,
    );
    let analysis_page = analysis_tab::build(command_controller);
    let about_page = about_tab::build(&database_path);
    stack.add_named(
        &combined_page(vec![library_page, analysis_page, about_page]),
        Some(TAB_ADVANCED),
    );

    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(500)
        .child(&stack)
        .build();

    let (tab_strip, tabs) = build_tab_strip(&stack, &scroll, &window);
    tabs.show(initial_tab);

    panel.append(&tab_strip);
    panel.append(&scroll);
    frame.append(&panel);
    window.set_child(Some(&frame));

    // The controller belongs to the window and reaches it through itself,
    // not a capture (#370).
    let key_controller = gtk::EventControllerKey::new();
    key_controller.connect_key_pressed(move |controller, key, _keycode, _state| {
        if key != gdk::Key::Escape {
            return glib::Propagation::Proceed;
        }
        if let Some(window) = controller.widget().and_downcast::<gtk::Window>() {
            window.close();
        }
        glib::Propagation::Stop
    });
    window.add_controller(key_controller);

    OPEN_PREFERENCES.set(Some(OpenPreferences {
        window: window.clone(),
        tabs,
    }));
    window.connect_close_request(|_| {
        OPEN_PREFERENCES.set(None);
        glib::Propagation::Proceed
    });

    window.present();
    focus_visible_preferences_page(&stack);
}

/// Builds the headerless drag surface that combines the icon-above-label
/// tab buttons and the close button on the trailing end.
fn build_tab_strip(
    stack: &gtk::Stack,
    scroll: &gtk::ScrolledWindow,
    window: &gtk::Window,
) -> (gtk::Widget, PreferencesTabs) {
    let definitions = [
        (
            TAB_LIBRARY,
            "preferences-system-symbolic",
            gettext("General"),
        ),
        (
            TAB_PLAYBACK,
            "media-playback-start-symbolic",
            gettext("Playback"),
        ),
        (
            TAB_SHARING,
            "network-workgroup-symbolic",
            gettext("Sharing"),
        ),
        (
            TAB_ONLINE,
            "network-transmit-receive-symbolic",
            gettext("Online"),
        ),
        (
            TAB_DEVICES,
            "multimedia-player-symbolic",
            gettext("Devices"),
        ),
        (
            TAB_ADVANCED,
            "preferences-other-symbolic",
            gettext("Advanced"),
        ),
    ];
    let tab_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tab_box.add_css_class("preferences-tab-buttons");
    tab_box.set_halign(gtk::Align::Center);
    let mut buttons = Vec::new();
    for (name, icon, label) in definitions {
        let button = build_tab_button(icon, &label);
        if let Some((_, first)) = buttons.first() {
            button.set_group(Some(first));
        }
        wire_tab_button(&button, stack, scroll, name);
        tab_box.append(&button);
        buttons.push((name, button));
    }

    let close_icon = gtk::Image::from_icon_name("window-close-symbolic");
    close_icon.set_pixel_size(16);

    let close_button = gtk::Button::new();
    close_button.add_css_class("flat");
    close_button.add_css_class("preference-close-button");
    close_button.set_child(Some(&close_icon));
    close_button.set_tooltip_text(Some(&gettext("Close")));
    close_button.set_valign(gtk::Align::Center);
    close_button.set_margin_end(8);

    let window_for_close = window.downgrade();
    close_button.connect_clicked(move |_| {
        if let Some(window) = window_for_close.upgrade() {
            window.close();
        }
    });

    let strip = gtk::CenterBox::new();
    // `titlebar` is the same built-in GTK class the main window's top bar
    // uses (`Titlebar::widget`), so the strip's background follows the
    // theme's headerbar shade in both light and dark mode without us
    // hard-coding a colour.
    strip.add_css_class("titlebar");
    strip.add_css_class("preferences-tab-strip");
    strip.set_center_widget(Some(&tab_box));
    strip.set_end_widget(Some(&close_button));

    // Wrap in a WindowHandle so clicks on empty regions drag the window.
    // Clicks on the tab buttons and close button are consumed by those
    // widgets first, so they continue to work normally.
    let handle = gtk::WindowHandle::new();
    handle.set_child(Some(&strip));
    let tabs = PreferencesTabs {
        buttons,
        stack: stack.clone(),
        scroll: scroll.clone(),
    };
    (handle.upcast(), tabs)
}

/// Sustain300e: ancho fijo de la columna de etiquetas (alineadas a la derecha)
/// y separación con la columna de controles, al estilo de Preferencias de iTunes.
pub(super) const LABEL_COLUMN_WIDTH: i32 = 210;
pub(super) const FORM_COLUMN_SPACING: i32 = 20;

/// Sustain300e: fila de formulario de dos columnas estilo iTunes: etiqueta a la
/// izquierda alineada a la derecha y control a la derecha.
pub(super) fn form_row(label_text: &str, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, FORM_COLUMN_SPACING);
    let label = gtk::Label::new(Some(label_text));
    label.set_xalign(1.0);
    label.set_valign(gtk::Align::Start);
    label.set_margin_top(6);
    label.set_size_request(LABEL_COLUMN_WIDTH, -1);
    label.set_wrap(true);
    label.set_width_chars(22);
    label.set_max_width_chars(22);
    row.append(&label);
    row.append(control);
    row
}

/// Sustain300e: encabezado discreto de sección dentro de una pestaña de Preferencias.
pub(super) fn section_heading(title: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(title));
    label.add_css_class("preferences-section-heading");
    label.set_xalign(0.0);
    label
}

/// Sustain300e: línea fina horizontal que separa secciones dentro de una página.
pub(super) fn section_separator() -> gtk::Separator {
    let sep = gtk::Separator::new(gtk::Orientation::Horizontal);
    sep.add_css_class("preferences-section-separator");
    sep
}

/// Sustain300e: apila varias secciones en una sola página separadas por líneas finas.
fn combined_page(sections: Vec<gtk::Widget>) -> gtk::Widget {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    for (index, section) in sections.into_iter().enumerate() {
        if index > 0 {
            let sep = section_separator();
            sep.set_margin_start(24);
            sep.set_margin_end(24);
            page.append(&sep);
        }
        page.append(&section);
    }
    page.upcast()
}

fn devices_page() -> gtk::Widget {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 16);
    page.set_margin_top(20);
    page.set_margin_bottom(24);
    page.set_margin_start(24);
    page.set_margin_end(24);

    // Sustain300e: cabecera estilo pestaña Dispositivos de iTunes.
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    header.add_css_class("sharing-header");
    let icon = gtk::Image::from_icon_name("multimedia-player-symbolic");
    icon.set_pixel_size(32);
    icon.add_css_class("sharing-header-icon");
    header.append(&icon);

    let header_text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    header_text.set_valign(gtk::Align::Center);
    let title = gtk::Label::new(Some(&gettext("iPod Devices")));
    title.set_xalign(0.0);
    title.add_css_class("sharing-header-title");
    let subtitle = gtk::Label::new(Some(&gettext(
        "Each connected iPod stores its own sync and conversion preferences.",
    )));
    subtitle.set_xalign(0.0);
    subtitle.set_wrap(true);
    subtitle.set_width_chars(HELPER_MIN_WIDTH_CHARS);
    subtitle.set_max_width_chars(HELPER_MAX_WIDTH_CHARS);
    subtitle.add_css_class("preference-helper");
    header_text.append(&title);
    header_text.append(&subtitle);
    header.append(&header_text);
    page.append(&header);

    page.append(&section_separator());

    let help = gtk::Label::new(Some(&gettext(
        "Select an iPod in the sidebar to configure music, playlists, conversion quality and manual management. Device settings are saved separately for each iPod.",
    )));
    help.add_css_class("preference-helper");
    help.set_wrap(true);
    help.set_xalign(0.0);
    help.set_hexpand(true);
    help.set_width_chars(HELPER_MIN_WIDTH_CHARS);
    help.set_max_width_chars(HELPER_MAX_WIDTH_CHARS.min(40));
    page.append(&form_row(&gettext("iPod settings"), &help));
    page.upcast()
}

fn build_tab_button(icon_name: &str, label_text: &str) -> gtk::ToggleButton {
    let icon = gtk::Image::from_icon_name(icon_name);
    icon.set_pixel_size(TAB_ICON_SIZE);
    icon.add_css_class("preferences-tab-icon");

    let label = gtk::Label::new(Some(label_text));
    label.add_css_class("preferences-tab-label");

    let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
    content.set_halign(gtk::Align::Center);
    content.append(&icon);
    content.append(&label);

    let button = gtk::ToggleButton::new();
    button.add_css_class("flat");
    button.add_css_class("preferences-tab-button");
    button.set_focus_on_click(false);
    button.set_child(Some(&content));
    button
}

fn focus_visible_preferences_page(stack: &gtk::Stack) {
    // Weak: a window closed before the idle runs has released its stack,
    // and there is nothing left to focus.
    let stack = stack.downgrade();
    glib::idle_add_local_once(move || {
        if let Some(page) = stack.upgrade().and_then(|stack| stack.visible_child()) {
            let _focused = page.child_focus(gtk::DirectionType::TabForward);
        }
    });
}

fn wire_tab_button(
    button: &gtk::ToggleButton,
    stack: &gtk::Stack,
    scroll: &gtk::ScrolledWindow,
    page_name: &'static str,
) {
    let stack = stack.downgrade();
    let scroll = scroll.downgrade();
    button.connect_toggled(move |btn| {
        // Only the newly-activated radio fires this callback with
        // `is_active() == true`; the previously-active one fires with
        // `false` and we ignore it so we don't switch pages twice.
        if btn.is_active()
            && let Some(stack) = stack.upgrade()
        {
            stack.set_visible_child_name(page_name);
            if let Some(scroll) = scroll.upgrade() {
                scroll.vadjustment().set_value(0.0);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;

    use sustain_app_runtime::ApplicationRuntime;

    use super::*;
    use crate::command_controller::UiCommandController;

    fn descendants(widget: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut found = Vec::new();
        let mut child = widget.first_child();
        while let Some(current) = child {
            found.push(current.clone());
            found.extend(descendants(&current));
            child = current.next_sibling();
        }
        found
    }

    fn open_windows_titled(title: &str) -> Vec<gtk::Window> {
        gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk::Window>().ok())
            .filter(|window| window.is_visible() && window.title().as_deref() == Some(title))
            .collect()
    }

    #[test]
    fn the_closed_preferences_window_is_released() {
        crate::test_support::with_gtk(|| {
            let runtime = Rc::new(RefCell::new(ApplicationRuntime::new()));
            let command_controller: SharedCommandController =
                Rc::new(UiCommandController::new(runtime));
            let hooks = PreferencesHooks {
                scan_requested: Rc::new(|_| Ok(())),
                consolidation_requested: Rc::new(|| Ok(())),
                view_settings_changed: Rc::new(|| {}),
                sort_tags_changed: Rc::new(|| {}),
            };
            let parent = gtk::Window::new();
            open_preferences_window(
                &parent,
                command_controller,
                PathBuf::from("/nonexistent/library.sqlite3"),
                hooks,
                TAB_LIBRARY,
            );
            crate::test_support::assert_closes_and_disposes("Preferences");
            parent.destroy();
        });
    }

    #[test]
    fn a_second_request_brings_the_open_preferences_window_forward() {
        crate::test_support::with_gtk(|| {
            let runtime = Rc::new(RefCell::new(ApplicationRuntime::new()));
            let command_controller: SharedCommandController =
                Rc::new(UiCommandController::new(runtime));
            let hooks = PreferencesHooks {
                scan_requested: Rc::new(|_| Ok(())),
                consolidation_requested: Rc::new(|| Ok(())),
                view_settings_changed: Rc::new(|| {}),
                sort_tags_changed: Rc::new(|| {}),
            };
            let parent = gtk::Window::new();
            let open = |tab| {
                open_preferences_window(
                    &parent,
                    command_controller.clone(),
                    PathBuf::from("/nonexistent/library.sqlite3"),
                    hooks.clone(),
                    tab,
                );
            };

            open(TAB_LIBRARY);
            open(TAB_ENCODING);
            let windows = open_windows_titled("Preferences");
            assert_eq!(windows.len(), 1);
            let stack = descendants(windows[0].upcast_ref())
                .into_iter()
                .find_map(|widget| widget.downcast::<gtk::Stack>().ok())
                .expect("the window holds its pages in a stack");
            assert_eq!(
                stack.visible_child_name().as_deref(),
                Some(TAB_LIBRARY),
                "encoding settings live under General, as in iTunes"
            );
            // Sustain300e: los destinos antiguos deben activar su categoría principal
            // según la estructura de iTunes (General, Reproducción, Compartir, En línea,
            // Dispositivos y Avanzado).
            for (target, category) in [
                (TAB_PLAYBACK, TAB_PLAYBACK),
                (TAB_SHUFFLE, TAB_PLAYBACK),
                (TAB_VIEWS, TAB_LIBRARY),
                (TAB_ENCODING, TAB_LIBRARY),
                (TAB_ANALYSIS, TAB_ADVANCED),
                (TAB_ABOUT, TAB_ADVANCED),
                (TAB_ADVANCED, TAB_ADVANCED),
                (TAB_SHARING, TAB_SHARING),
                (TAB_ONLINE, TAB_ONLINE),
                (TAB_DEVICES, TAB_DEVICES),
            ] {
                open(target);
                assert_eq!(stack.visible_child_name().as_deref(), Some(category));
                let (_, width, _, _) = windows[0].measure(gtk::Orientation::Horizontal, -1);
                let (_, height, _, _) = windows[0].measure(gtk::Orientation::Vertical, width);
                assert!(width <= 1000, "{target}: width {width}");
                assert!(height <= 700, "{target}: height {height}");
            }

            // Once closed, the next request opens a fresh window.
            windows[0].close();
            open(TAB_LIBRARY);
            let reopened = open_windows_titled("Preferences");
            assert_eq!(reopened.len(), 1);
            assert_ne!(reopened[0], windows[0]);
            reopened[0].close();
            parent.destroy();
        });
    }

    #[test]
    fn preferences_tab_strip_matches_itunes_order_and_touch_targets() {
        crate::test_support::with_gtk(|| {
            let runtime = Rc::new(RefCell::new(ApplicationRuntime::new()));
            let command_controller: SharedCommandController =
                Rc::new(UiCommandController::new(runtime));
            let hooks = PreferencesHooks {
                scan_requested: Rc::new(|_| Ok(())),
                consolidation_requested: Rc::new(|| Ok(())),
                view_settings_changed: Rc::new(|| {}),
                sort_tags_changed: Rc::new(|| {}),
            };
            let parent = gtk::Window::new();
            open_preferences_window(
                &parent,
                command_controller,
                PathBuf::from("/nonexistent/library.sqlite3"),
                hooks,
                TAB_LIBRARY,
            );
            let windows = open_windows_titled("Preferences");
            assert_eq!(windows.len(), 1);
            let all = descendants(windows[0].upcast_ref());
            let tab_labels: Vec<String> = all
                .iter()
                .filter_map(|w| w.downcast_ref::<gtk::Label>())
                .filter(|l| l.has_css_class("preferences-tab-label"))
                .map(|l| l.text().to_string())
                .collect();
            assert_eq!(
                tab_labels,
                vec![
                    "General", "Playback", "Sharing", "Online", "Devices", "Advanced"
                ]
            );
            let tab_buttons: Vec<gtk::ToggleButton> = all
                .iter()
                .filter_map(|w| w.downcast_ref::<gtk::ToggleButton>().cloned())
                .filter(|b| b.has_css_class("preferences-tab-button"))
                .collect();
            assert_eq!(tab_buttons.len(), 6);
            windows[0].close();
            parent.destroy();
        });
    }
}
