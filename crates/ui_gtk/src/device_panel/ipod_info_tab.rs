// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: pestaña «Info» del panel del iPod Classic estilo iTunes
//! (Contactos, Calendarios y Notas desde carpetas locales, con vista previa
//! antes de sincronizar).

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;

use sustain_app_runtime::{
    ConnectedDevice, DeviceSyncOptions, IpodInfoAction, IpodInfoCategory, IpodInfoPlan,
    IpodInfoSyncConfig, plan_ipod_info_sync,
};
use sustain_i18n::{gettext, ngettext, plural_count, tr_format};

use super::{DeviceSyncPanel, folder_display_label, section_label};

impl DeviceSyncPanel {
    /// Sustain300e: pestaña Info para iPod Classic (Contactos, Calendarios y Notas).
    pub(super) fn build_ipod_info_tab(
        &self,
        device: &ConnectedDevice,
        mount_path: Option<&Path>,
    ) -> gtk::ScrolledWindow {
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        page.add_css_class("ipod-tab-page");
        page.set_margin_top(14);
        page.set_margin_bottom(14);
        page.set_margin_start(22);
        page.set_margin_end(22);
        page.set_hexpand(true);

        let intro = gtk::Label::new(Some(&gettext(
            "Sync contacts (vCard), calendars (ICS/VCS), and notes (TXT, up to 4 KB) from local folders to your iPod Classic. Sustain only manages files it writes and never deletes other files.",
        )));
        intro.add_css_class("dim-label");
        intro.set_xalign(0.0);
        intro.set_wrap(true);
        page.append(&intro);

        let opts = self.runtime.borrow().device_sync_options(&device.id);

        // Tarjeta de carpetas locales por categoría
        let folders_card = gtk::Box::new(gtk::Orientation::Vertical, 10);
        folders_card.add_css_class("ipod-summary-card");
        folders_card.add_css_class("ipod-options-card");

        // Contenedor de vista previa y botón de sincronizar (se refrescan al cambiar opciones)
        let preview_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let status_label = gtk::Label::new(None);
        status_label.add_css_class("dim-label");
        status_label.set_xalign(0.0);
        status_label.set_wrap(true);

        let sync_button = gtk::Button::with_label(&gettext("Sync Info"));
        sync_button.add_css_class("suggested-action");
        sync_button.add_css_class("ipod-action-button");
        sync_button.set_valign(gtk::Align::Center);

        let mount_buf = mount_path.map(Path::to_path_buf);

        let preview_generation = Rc::new(Cell::new(0u64));
        let refresh_preview: Rc<dyn Fn()> = {
            let preview_generation = preview_generation.clone();
            let runtime = self.runtime.clone();
            let device_id = device.id.clone();
            let mount_buf = mount_buf.clone();
            let preview_box = preview_box.clone();
            let sync_button = sync_button.clone();
            Rc::new(move || {
                while let Some(child) = preview_box.first_child() {
                    preview_box.remove(&child);
                }
                let opts = runtime.borrow().device_sync_options(&device_id);
                let config = info_config_from_options(&opts);
                let Some(root) = mount_buf.as_deref() else {
                    let msg = gtk::Label::new(Some(&gettext(
                        "Connect the iPod as a disk to preview and sync contacts, calendars, and notes.",
                    )));
                    msg.add_css_class("dim-label");
                    msg.set_xalign(0.0);
                    msg.set_wrap(true);
                    preview_box.append(&msg);
                    sync_button.set_sensitive(false);
                    return;
                };
                let root = root.to_path_buf();
                let generation = preview_generation.get().wrapping_add(1);
                preview_generation.set(generation);
                sync_button.set_sensitive(false);
                let work = gtk::gio::spawn_blocking(move || plan_ipod_info_sync(&root, &config));
                let preview_box = preview_box.clone();
                let sync_button = sync_button.clone();
                let preview_generation = preview_generation.clone();
                gtk::glib::MainContext::default().spawn_local(async move {
                    let result = work.await;
                    if preview_generation.get() != generation {
                        return;
                    }
                    while let Some(child) = preview_box.first_child() {
                        preview_box.remove(&child);
                    }
                    match result {
                        Ok(Ok(plan)) => {
                            populate_preview(&preview_box, &plan);
                            sync_button.set_sensitive(plan.has_changes());
                        }
                        result => {
                            let error = match result {
                                Ok(Err(error)) => error.to_string(),
                                _ => gettext("Info worker stopped unexpectedly."),
                            };
                            let msg = gtk::Label::new(Some(&tr_format!(
                                gettext("Could not build preview: {error}"),
                                error = error
                            )));
                            msg.set_xalign(0.0);
                            msg.set_wrap(true);
                            preview_box.append(&msg);
                        }
                    }
                });
            })
        };

        folders_card.append(&self.build_info_category_row(
            device,
            IpodInfoCategory::Contacts,
            &gettext("Sync contacts from"),
            &gettext("Choose Contacts Folder"),
            opts.sync_contacts,
            opts.contacts_folder.clone(),
            refresh_preview.clone(),
        ));
        folders_card.append(&self.build_info_category_row(
            device,
            IpodInfoCategory::Calendars,
            &gettext("Sync calendars from"),
            &gettext("Choose Calendars Folder"),
            opts.sync_calendars,
            opts.calendars_folder.clone(),
            refresh_preview.clone(),
        ));
        folders_card.append(&self.build_info_category_row(
            device,
            IpodInfoCategory::Notes,
            &gettext("Sync notes from"),
            &gettext("Choose Notes Folder"),
            opts.sync_notes,
            opts.notes_folder.clone(),
            refresh_preview.clone(),
        ));
        page.append(&folders_card);

        // Tarjeta de vista previa antes de sincronizar
        page.append(&section_label(&gettext("Preview before syncing")));
        let preview_card = gtk::Box::new(gtk::Orientation::Vertical, 10);
        preview_card.add_css_class("ipod-summary-card");
        preview_card.append(&preview_box);

        let actions_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        actions_row.set_valign(gtk::Align::Center);
        status_label.set_hexpand(true);
        actions_row.append(&status_label);
        actions_row.append(&sync_button);
        preview_card.append(&actions_row);
        page.append(&preview_card);

        {
            let runtime = self.runtime.clone();
            let device_id = device.id.clone();
            let mount_buf = mount_buf.clone();
            let status_label = status_label.clone();
            let refresh_preview = refresh_preview.clone();
            let preview_generation = preview_generation.clone();
            sync_button.connect_clicked(move |button| {
                let Some(root) = mount_buf.clone() else {
                    return;
                };
                let opts = runtime.borrow().device_sync_options(&device_id);
                let config = info_config_from_options(&opts);
                let result =
                    runtime
                        .borrow_mut()
                        .start_ipod_info_sync(device_id.clone(), root, config);
                let receiver = match result {
                    Ok(receiver) => receiver,
                    Err(error) => {
                        status_label.set_text(&tr_format!(
                            gettext("Info sync failed: {error}"),
                            error = error
                        ));
                        return;
                    }
                };
                preview_generation.set(preview_generation.get().wrapping_add(1));
                button.set_sensitive(false);
                let status_label = status_label.clone();
                let refresh_preview = refresh_preview.clone();
                let folders_card = folders_card.clone();
                folders_card.set_sensitive(false);
                gtk::glib::MainContext::default().spawn_local(async move {
                    let message = match receiver.recv().await {
                        Ok(Ok(outcome)) => tr_format!(
                            gettext("Synced: {added} added, {updated} updated, {removed} removed."),
                            added = outcome.added,
                            updated = outcome.updated,
                            removed = outcome.removed
                        ),
                        result => {
                            let error = match result {
                                Ok(Err(error)) => error.to_string(),
                                _ => gettext("Info worker stopped unexpectedly."),
                            };
                            tr_format!(gettext("Info sync failed: {error}"), error = error)
                        }
                    };
                    status_label.set_text(&message);
                    folders_card.set_sensitive(true);
                    refresh_preview();
                });
            });
        }

        refresh_preview();

        gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .child(&page)
            .build()
    }

    #[allow(clippy::too_many_arguments)]
    fn build_info_category_row(
        &self,
        device: &ConnectedDevice,
        category: IpodInfoCategory,
        check_label: &str,
        dialog_title: &str,
        enabled_init: bool,
        saved_folder: Option<String>,
        refresh_preview: Rc<dyn Fn()>,
    ) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.set_valign(gtk::Align::Center);

        let check = gtk::CheckButton::with_label(check_label);
        check.add_css_class("ipod-option-check");
        check.set_active(enabled_init);
        row.append(&check);

        let chosen = Rc::new(RefCell::new(saved_folder));
        let initial_label = chosen
            .borrow()
            .as_deref()
            .map(folder_display_label)
            .unwrap_or_else(|| gettext("Select local folder…"));

        let folder_btn = gtk::Button::with_label(&initial_label);
        folder_btn.add_css_class("ipod-action-button");
        folder_btn.set_valign(gtk::Align::Center);
        folder_btn.set_sensitive(enabled_init);
        if let Some(path) = chosen.borrow().as_deref() {
            folder_btn.set_tooltip_text(Some(path));
        }
        row.append(&folder_btn);

        {
            let runtime = self.runtime.clone();
            let command_controller = self.command_controller.clone();
            let device_id = device.id.clone();
            let folder_btn = folder_btn.clone();
            let refresh_preview = refresh_preview.clone();
            check.connect_toggled(move |button| {
                let active = button.is_active();
                folder_btn.set_sensitive(active);
                let result = runtime
                    .borrow_mut()
                    .update_device_sync_options(&device_id, |opts| match category {
                        IpodInfoCategory::Contacts => opts.sync_contacts = active,
                        IpodInfoCategory::Calendars => opts.sync_calendars = active,
                        IpodInfoCategory::Notes => opts.sync_notes = active,
                    });
                if let Err(error) = result {
                    command_controller.report_command_error(&error);
                } else {
                    refresh_preview();
                }
            });
        }

        {
            let runtime = self.runtime.clone();
            let command_controller = self.command_controller.clone();
            let device_id = device.id.clone();
            let chosen = chosen.clone();
            let dialog_title = dialog_title.to_owned();
            folder_btn.connect_clicked(move |button| {
                let dialog = gtk::FileDialog::builder()
                    .title(&dialog_title)
                    .modal(true)
                    .build();
                if let Some(current) = chosen.borrow().as_deref() {
                    let path = PathBuf::from(current);
                    dialog.set_initial_folder(Some(&gtk::gio::File::for_path(&path)));
                }
                let parent = button
                    .root()
                    .and_then(|root| root.downcast::<gtk::Window>().ok());
                let runtime = runtime.clone();
                let command_controller = command_controller.clone();
                let device_id = device_id.clone();
                let chosen = chosen.clone();
                let button = button.clone();
                let refresh_preview = refresh_preview.clone();
                dialog.select_folder(
                    parent.as_ref(),
                    None::<&gtk::gio::Cancellable>,
                    move |result| {
                        let Some(path) = result.ok().and_then(|file| file.path()) else {
                            return;
                        };
                        let path_str = path.to_string_lossy().into_owned();
                        button.set_label(&folder_display_label(&path_str));
                        button.set_tooltip_text(Some(&path_str));
                        *chosen.borrow_mut() = Some(path_str.clone());
                        let res =
                            runtime
                                .borrow_mut()
                                .update_device_sync_options(&device_id, |opts| match category {
                                    IpodInfoCategory::Contacts => {
                                        opts.contacts_folder = Some(path_str.clone());
                                    }
                                    IpodInfoCategory::Calendars => {
                                        opts.calendars_folder = Some(path_str.clone());
                                    }
                                    IpodInfoCategory::Notes => {
                                        opts.notes_folder = Some(path_str.clone());
                                    }
                                });
                        if let Err(error) = res {
                            command_controller.report_command_error(&error);
                        } else {
                            refresh_preview();
                        }
                    },
                );
            });
        }

        row
    }
}

fn info_config_from_options(opts: &DeviceSyncOptions) -> IpodInfoSyncConfig {
    let active_path = |enabled: bool, path: &Option<String>| {
        if enabled {
            // Sustain300e: activado sin carpeta no equivale a desactivar y borrar.
            Some(
                path.as_deref()
                    .filter(|p| !p.trim().is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_default(),
            )
        } else {
            None
        }
    };
    IpodInfoSyncConfig {
        contacts_folder: active_path(opts.sync_contacts, &opts.contacts_folder),
        calendars_folder: active_path(opts.sync_calendars, &opts.calendars_folder),
        notes_folder: active_path(opts.sync_notes, &opts.notes_folder),
    }
}

fn populate_preview(container: &gtk::Box, plan: &IpodInfoPlan) {
    let summary_text = if plan.has_changes() {
        tr_format!(
            gettext(
                "{add} to add · {update} to update · {remove} to remove · {unchanged} unchanged"
            ),
            add = plan.to_add(),
            update = plan.to_update(),
            remove = plan.to_remove(),
            unchanged = plan.unchanged
        )
    } else if plan.unchanged > 0 {
        tr_format!(
            ngettext(
                "{count} file already up to date.",
                "{count} files already up to date.",
                plural_count(plan.unchanged)
            ),
            count = plan.unchanged
        )
    } else {
        gettext("No changes to sync.")
    };

    let summary = gtk::Label::new(Some(&summary_text));
    summary.set_xalign(0.0);
    summary.set_wrap(true);
    container.append(&summary);

    if plan.foreign_preserved > 0 {
        let foreign = gtk::Label::new(Some(&tr_format!(
            ngettext(
                "{count} existing file on the iPod was not created by Sustain and will be left untouched.",
                "{count} existing files on the iPod were not created by Sustain and will be left untouched.",
                plural_count(plan.foreign_preserved)
            ),
            count = plan.foreign_preserved
        )));
        foreign.add_css_class("dim-label");
        foreign.add_css_class("caption");
        foreign.set_xalign(0.0);
        foreign.set_wrap(true);
        container.append(&foreign);
    }

    for (category, path) in &plan.missing_source_folders {
        let warn = gtk::Label::new(Some(&tr_format!(
            gettext("Folder not found for {category}: {path}"),
            category = match category {
                IpodInfoCategory::Contacts => gettext("Contacts"),
                IpodInfoCategory::Calendars => gettext("Calendars"),
                IpodInfoCategory::Notes => gettext("Notes"),
            },
            path = path.display().to_string()
        )));
        warn.add_css_class("dim-label");
        warn.add_css_class("caption");
        warn.set_xalign(0.0);
        warn.set_wrap(true);
        container.append(&warn);
    }

    if !plan.truncated_notes.is_empty() {
        let note_warn = gtk::Label::new(Some(&tr_format!(
            ngettext(
                "{count} note exceeds the iPod 4 KB limit and will be truncated.",
                "{count} notes exceed the iPod 4 KB limit and will be truncated.",
                plural_count(plan.truncated_notes.len())
            ),
            count = plan.truncated_notes.len()
        )));
        note_warn.add_css_class("dim-label");
        note_warn.add_css_class("caption");
        note_warn.set_xalign(0.0);
        note_warn.set_wrap(true);
        container.append(&note_warn);
    }

    // Mostrar hasta 12 elementos concretos en la vista previa para que quepa bien en 1366×768.
    const MAX_PREVIEW_ROWS: usize = 12;
    for item in plan.items.iter().take(MAX_PREVIEW_ROWS) {
        let prefix = match item.action {
            IpodInfoAction::Add => "+",
            IpodInfoAction::Update => "~",
            IpodInfoAction::Remove => "−",
        };
        let suffix = if item.truncated { " (4 KB)" } else { "" };
        let line = gtk::Label::new(Some(&format!("{prefix} {}{suffix}", item.device_path)));
        line.add_css_class("caption");
        line.add_css_class("dim-label");
        line.set_xalign(0.0);
        line.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        container.append(&line);
    }
    if plan.items.len() > MAX_PREVIEW_ROWS {
        let more = gtk::Label::new(Some(&tr_format!(
            gettext("…and {count} more"),
            count = plan.items.len() - MAX_PREVIEW_ROWS
        )));
        more.add_css_class("caption");
        more.add_css_class("dim-label");
        more.set_xalign(0.0);
        container.append(&more);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabled_without_folder_preserves_previous_files() {
        let mut options = DeviceSyncOptions::default();
        assert!(info_config_from_options(&options).notes_folder.is_none());
        options.sync_notes = true;
        assert_eq!(
            info_config_from_options(&options).notes_folder,
            Some(PathBuf::new())
        );
        options.notes_folder = Some("   ".into());
        assert_eq!(
            info_config_from_options(&options).notes_folder,
            Some(PathBuf::new())
        );
    }
}
