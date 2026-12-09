// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: diálogo de iTunes para valores por omisión y ajustes por programa.
use super::*;
const INTERVALS: [u32; 5] = [60, 180, 1440, 10080, 0];
const DOWNLOADS: [i32; 5] = [-1, 1, 3, 5, 0];
pub(super) fn open(
    page: &Rc<PodcastPage>,
    button: &gtk::Button,
    item: Option<&Rc<PodcastSubscription>>,
) {
    let preferences = page.runtime.borrow().settings().podcast_defaults.clone();
    let window = gtk::Window::builder()
        .title(if item.is_some() {
            gettext("Podcast settings")
        } else {
            gettext("Podcast Defaults")
        })
        .modal(true)
        .resizable(false)
        .default_width(470)
        .default_height(if item.is_some() { 420 } else { 320 })
        .build();
    if let Some(parent) = button.root().and_downcast::<gtk::Window>() {
        window.set_transient_for(Some(&parent));
    }
    window.add_css_class("podcast-options-window");
    let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
    content.add_css_class("podcast-options");
    content.set_margin_start(24);
    content.set_margin_end(24);
    content.set_margin_top(24);
    content.set_margin_bottom(20);
    let grid = gtk::Grid::new();
    grid.set_row_spacing(12);
    grid.set_column_spacing(18);
    let interval = gtk::DropDown::from_strings(&[
        &gettext("Every hour"),
        &gettext("Every 3 hours"),
        &gettext("Every day"),
        &gettext("Every week"),
        &gettext("Manually"),
    ]);
    interval.set_selected(
        INTERVALS
            .iter()
            .position(|i| *i == preferences.refresh_minutes)
            .unwrap_or(1) as u32,
    );
    let download = gtk::DropDown::from_strings(&[
        &gettext("All"),
        &gettext("Most recent"),
        &gettext("Last 3"),
        &gettext("Last 5"),
        &gettext("None"),
    ]);
    let auto = item.map_or(preferences.auto_download, |item| item.auto_download);
    download.set_selected(DOWNLOADS.iter().position(|i| *i == auto).unwrap_or(4) as u32);
    let keep = gtk::DropDown::from_strings(&[
        &gettext("All"),
        &gettext("Unplayed"),
        &gettext("Last N episodes"),
    ]);
    let limit = item.map_or(preferences.keep_limit, |item| item.keep_limit);
    keep.set_selected(if limit == 0 {
        0
    } else if limit == -1 {
        1
    } else {
        2
    });
    let count = gtk::SpinButton::with_range(1.0, 1000.0, 1.0);
    count.set_value(f64::from(if limit > 0 { limit } else { 5 }));
    count.set_visible(keep.selected() == 2);
    keep.connect_selected_notify({
        let count = count.clone();
        move |keep| count.set_visible(keep.selected() == 2)
    });
    let keep_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    keep_row.append(&keep);
    keep_row.append(&count);
    let mut row = 0;
    if item.is_none() {
        attach(&grid, row, &gettext("Check for new episodes:"), &interval);
        row += 1;
    }
    attach(&grid, row, &gettext("Automatically download:"), &download);
    row += 1;
    attach(&grid, row, &gettext("Episodes to keep:"), &keep_row);
    row += 1;
    let order = gtk::DropDown::from_strings(&[&gettext("Newest first"), &gettext("Oldest first")]);
    order.set_selected(u32::from(item.is_some_and(|item| item.oldest_first)));
    let days = gtk::SpinButton::with_range(0.0, 365.0, 1.0);
    days.set_value(f64::from(
        item.and_then(|item| item.delete_after_days).unwrap_or(0),
    ));
    if item.is_some() {
        attach(&grid, row, &gettext("Episode order:"), &order);
        row += 1;
        attach(
            &grid,
            row,
            &gettext("Delete played after days (0: keep)"),
            &days,
        );
    }
    content.append(&grid);
    if item.is_none() {
        let help = gtk::Label::new(Some(&gettext(
            "Download and retention defaults apply to new subscriptions.",
        )));
        help.set_wrap(true);
        help.set_max_width_chars(48);
        help.add_css_class("podcast-secondary");
        content.append(&help);
    }
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(&gettext("Cancel"));
    let ok = gtk::Button::with_label(&gettext("OK"));
    ok.add_css_class("suggested-action");
    actions.append(&cancel);
    actions.append(&ok);
    content.append(&actions);
    cancel.connect_clicked({
        let window = window.downgrade();
        move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    ok.connect_clicked({
        let weak = Rc::downgrade(page);
        let window = window.downgrade();
        let item = item.cloned();
        move |_| {
            let Some(page) = weak.upgrade() else {
                return;
            };
            let keep_limit = match keep.selected() {
                0 => 0,
                1 => -1,
                _ => count.value_as_int(),
            };
            let latest = DOWNLOADS[download.selected() as usize];
            if let Some(item) = &item {
                let days = days.value_as_int() as u32;
                page.worker
                    .send(PodcastCommand::Store(PodcastStoreCommand::Configure {
                        id: item.id,
                        latest,
                        delete_days: (days > 0).then_some(days),
                        oldest_first: order.selected() == 1,
                        keep_limit,
                    }));
                page.worker.send(PodcastCommand::RefreshProgram(item.id));
            } else {
                let mut settings = page.runtime.borrow().settings().clone();
                settings.podcast_defaults = sustain_domain::PodcastDefaults {
                    refresh_minutes: INTERVALS[interval.selected() as usize],
                    auto_download: latest,
                    keep_limit,
                };
                let result = page.runtime.borrow_mut().handle_command(
                    sustain_app_runtime::ApplicationCommand::UpdateSettings(settings),
                );
                if let Err(error) = result {
                    page.error(sustain_app_runtime::runtime_error_text(&error));
                    return;
                }
            }
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    window.set_child(Some(&content));
    window.set_default_widget(Some(&ok));
    window.present();
}
fn attach(grid: &gtk::Grid, row: i32, text: &str, widget: &impl IsA<gtk::Widget>) {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(1.0);
    label.set_wrap(true);
    label.set_max_width_chars(28);
    grid.attach(&label, 0, row, 1, 1);
    grid.attach(widget, 1, row, 1, 1);
}

pub(crate) fn download_folder_preferences(
    controller: crate::command_controller::SharedCommandController,
) -> gtk::Box {
    let group = gtk::Box::new(gtk::Orientation::Vertical, 8);
    group.set_margin_top(12);
    let title = gtk::Label::new(Some(&gettext("Podcast download folder")));
    title.set_xalign(0.0);
    group.append(&title);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let entry = gtk::Entry::new();
    entry.set_hexpand(true);
    entry.set_width_chars(24);
    entry.set_max_width_chars(36);
    if let Some(path) = controller
        .runtime()
        .borrow()
        .settings()
        .podcast_download_directory
        .clone()
        .or_else(default_download_directory)
    {
        entry.set_text(&path.to_string_lossy());
    }
    let commit: Rc<dyn Fn(&gtk::Entry)> = Rc::new({
        let controller = controller.clone();
        move |entry| {
            let path = PathBuf::from(entry.text().trim());
            if !path.is_absolute() {
                controller
                    .runtime()
                    .borrow_mut()
                    .push_ephemeral_notification(
                        NotificationCategory::Settings,
                        NotificationSeverity::Warning,
                        gettext("Choose an absolute download folder."),
                    );
                return;
            }
            let mut settings = controller.runtime().borrow().settings().clone();
            settings.podcast_download_directory = Some(path);
            let _ = controller.dispatch(sustain_app_runtime::ApplicationCommand::UpdateSettings(
                settings,
            ));
        }
    });
    let apply = gtk::Button::with_label(&gettext("Apply"));
    apply.connect_clicked({
        let entry = entry.clone();
        let commit = commit.clone();
        move |_| commit(&entry)
    });
    entry.connect_activate({
        let commit = commit.clone();
        move |entry| commit(entry)
    });
    let browse = icon_button("folder-open-symbolic", &gettext("Choose folder"));
    browse.connect_clicked({
        let entry = entry.downgrade();
        move |button| {
            let parent = button.root().and_downcast::<gtk::Window>();
            let entry = entry.clone();
            let commit = commit.clone();
            gtk::FileDialog::builder()
                .title(gettext("Podcast download folder"))
                .build()
                .select_folder(parent.as_ref(), None::<&gio::Cancellable>, move |result| {
                    if let Ok(folder) = result
                        && let (Some(path), Some(entry)) = (folder.path(), entry.upgrade())
                    {
                        entry.set_text(&path.to_string_lossy());
                        commit(&entry);
                    }
                });
        }
    });
    row.append(&entry);
    row.append(&browse);
    row.append(&apply);
    group.append(&row);
    let help = gtk::Label::new(Some(&gettext(
        "Changing this folder affects new downloads. Existing downloads stay in their current folder.",
    )));
    help.set_wrap(true);
    help.set_width_chars(10);
    help.set_max_width_chars(56);
    help.set_xalign(0.0);
    help.add_css_class("preference-helper");
    group.append(&help);
    group
}
