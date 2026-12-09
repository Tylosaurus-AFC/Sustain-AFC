// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: gráficas nativas con `gtk::Snapshot` para la vista Estadísticas
//! (minutos escuchados por mes y barra comparativa Laptop vs iPod).
//!
//! Usan los colores vivos del tema (`self.color()`, `categorical_color`) para
//! adaptarse automáticamente a tema claro/oscuro y al acento del sistema.

use std::cell::RefCell;

use gtk::gdk;
use gtk::glib;
use gtk::graphene;
use gtk::gsk;
use gtk::pango;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::chart::categorical_color;

const MONTHLY_CHART_HEIGHT: i32 = 164;
const COMPARISON_BAR_HEIGHT: i32 = 22;

mod monthly_imp {
    use super::*;

    #[derive(Default)]
    pub struct MonthlyMinutesChart {
        pub(super) minutes: RefCell<[u64; 12]>,
        pub(super) labels: RefCell<[String; 12]>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MonthlyMinutesChart {
        const NAME: &'static str = "SustainMonthlyMinutesChart";
        type Type = super::MonthlyMinutesChart;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for MonthlyMinutesChart {}

    impl WidgetImpl for MonthlyMinutesChart {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Horizontal => (280, 560, -1, -1),
                gtk::Orientation::Vertical => (MONTHLY_CHART_HEIGHT, MONTHLY_CHART_HEIGHT, -1, -1),
                _ => (0, 0, -1, -1),
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let width = f32::from(widget.width().max(1) as u16);
            let height = f32::from(widget.height().max(1) as u16);
            let accent = widget.color();
            let fg = widget
                .parent()
                .map(|p| p.color())
                .unwrap_or_else(|| gdk::RGBA::new(0.5, 0.5, 0.5, 1.0));

            let minutes = *self.minutes.borrow();
            let labels = self.labels.borrow();
            let max_min = minutes.iter().copied().max().unwrap_or(0);

            let top_pad: f32 = 22.0;
            let bottom_pad: f32 = 24.0;
            let side_pad: f32 = 6.0;
            let plot_h = (height - top_pad - bottom_pad).max(12.0);
            let plot_w = (width - side_pad * 2.0).max(24.0);
            let slot_w = plot_w / 12.0;
            let bar_w = (slot_w * 0.62).clamp(8.0, 44.0);

            // Línea base sutil.
            let base_y = top_pad + plot_h;
            let baseline_color = gdk::RGBA::new(fg.red(), fg.green(), fg.blue(), 0.22);
            snapshot.append_color(
                &baseline_color,
                &graphene::Rect::new(side_pad, base_y, plot_w, 1.0),
            );

            let (ar, ag, ab) = categorical_color(accent, 0.0);
            let bar_color = gdk::RGBA::new(ar as f32, ag as f32, ab as f32, 0.92);
            let empty_color = gdk::RGBA::new(fg.red(), fg.green(), fg.blue(), 0.10);
            let label_color = gdk::RGBA::new(fg.red(), fg.green(), fg.blue(), 0.78);
            let value_color = gdk::RGBA::new(fg.red(), fg.green(), fg.blue(), 0.88);

            let pango_ctx = widget.pango_context();

            for i in 0..12 {
                let x_center = side_pad + slot_w * (i as f32 + 0.5);
                let bar_x = x_center - bar_w * 0.5;
                let value = minutes[i];

                if max_min > 0 && value > 0 {
                    let frac = (value as f32 / max_min as f32).clamp(0.0, 1.0);
                    let bar_h = (plot_h * frac).max(4.0);
                    let bar_y = base_y - bar_h;
                    let rect = graphene::Rect::new(bar_x, bar_y, bar_w, bar_h);
                    let corner = graphene::Size::new(5.0, 5.0);
                    let zero = graphene::Size::new(0.0, 0.0);
                    let rounded = gsk::RoundedRect::new(rect, corner, corner, zero, zero);
                    snapshot.push_rounded_clip(&rounded);
                    snapshot.append_color(&bar_color, &rect);
                    snapshot.pop();

                    // Valor en minutos encima de la barra.
                    let layout = pango::Layout::new(&pango_ctx);
                    let mut font = pango_ctx
                        .font_description()
                        .unwrap_or_else(|| pango::FontDescription::from_string("Sans 9"));
                    font.set_size(9 * pango::SCALE);
                    layout.set_font_description(Some(&font));
                    layout.set_text(&value.to_string());
                    let (tw, th) = layout.pixel_size();
                    let tx = (x_center - tw as f32 * 0.5).clamp(0.0, (width - tw as f32).max(0.0));
                    let ty = (bar_y - th as f32 - 3.0).max(0.0);
                    snapshot.save();
                    snapshot.translate(&graphene::Point::new(tx, ty));
                    snapshot.append_layout(&layout, &value_color);
                    snapshot.restore();
                } else {
                    let stub = graphene::Rect::new(bar_x, base_y - 3.0, bar_w, 3.0);
                    snapshot.append_color(&empty_color, &stub);
                }

                // Etiqueta de mes debajo de la línea base.
                let layout = pango::Layout::new(&pango_ctx);
                let mut font = pango_ctx
                    .font_description()
                    .unwrap_or_else(|| pango::FontDescription::from_string("Sans 9"));
                font.set_size(9 * pango::SCALE);
                layout.set_font_description(Some(&font));
                layout.set_text(&labels[i]);
                let (tw, _) = layout.pixel_size();
                let tx = (x_center - tw as f32 * 0.5).clamp(0.0, (width - tw as f32).max(0.0));
                let ty = base_y + 5.0;
                snapshot.save();
                snapshot.translate(&graphene::Point::new(tx, ty));
                snapshot.append_layout(&layout, &label_color);
                snapshot.restore();
            }
        }
    }
}

glib::wrapper! {
    pub struct MonthlyMinutesChart(ObjectSubclass<monthly_imp::MonthlyMinutesChart>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl MonthlyMinutesChart {
    pub(crate) fn new(minutes: [u64; 12], labels: [String; 12]) -> Self {
        let obj: Self = glib::Object::new();
        obj.add_css_class("statistics-chart");
        obj.set_hexpand(true);
        *obj.imp().minutes.borrow_mut() = minutes;
        *obj.imp().labels.borrow_mut() = labels;
        obj
    }
}

mod comparison_imp {
    use super::*;

    #[derive(Default)]
    pub struct DeviceComparisonBar {
        pub(super) laptop: RefCell<u64>,
        pub(super) ipod: RefCell<u64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DeviceComparisonBar {
        const NAME: &'static str = "SustainDeviceComparisonBar";
        type Type = super::DeviceComparisonBar;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for DeviceComparisonBar {}

    impl WidgetImpl for DeviceComparisonBar {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Horizontal => (140, 320, -1, -1),
                gtk::Orientation::Vertical => {
                    (COMPARISON_BAR_HEIGHT, COMPARISON_BAR_HEIGHT, -1, -1)
                }
                _ => (0, 0, -1, -1),
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let width = f32::from(widget.width().max(1) as u16);
            let height = f32::from(widget.height().max(1) as u16);
            let accent = widget.color();
            let fg = widget
                .parent()
                .map(|p| p.color())
                .unwrap_or_else(|| gdk::RGBA::new(0.5, 0.5, 0.5, 1.0));

            let full = graphene::Rect::new(0.0, 0.0, width, height);
            let radius = (height * 0.5).min(10.0);
            let rounded = gsk::RoundedRect::from_rect(full, radius);
            snapshot.push_rounded_clip(&rounded);

            let track_bg = gdk::RGBA::new(fg.red(), fg.green(), fg.blue(), 0.12);
            snapshot.append_color(&track_bg, &full);

            let laptop = *self.laptop.borrow();
            let ipod = *self.ipod.borrow();
            let total = laptop.saturating_add(ipod);

            if total > 0 {
                let (lr, lg, lb) = categorical_color(accent, 0.0);
                let (ir, ig, ib) = categorical_color(accent, 145.0);
                let laptop_color = gdk::RGBA::new(lr as f32, lg as f32, lb as f32, 0.95);
                let ipod_color = gdk::RGBA::new(ir as f32, ig as f32, ib as f32, 0.95);

                let laptop_w = width * (laptop as f32 / total as f32);
                if laptop > 0 {
                    snapshot.append_color(
                        &laptop_color,
                        &graphene::Rect::new(0.0, 0.0, laptop_w, height),
                    );
                }
                if ipod > 0 {
                    let gap = if laptop > 0 { 2.0 } else { 0.0 };
                    let ipod_x = (laptop_w + gap).min(width);
                    let ipod_w = (width - ipod_x).max(0.0);
                    snapshot.append_color(
                        &ipod_color,
                        &graphene::Rect::new(ipod_x, 0.0, ipod_w, height),
                    );
                }
            }

            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct DeviceComparisonBar(ObjectSubclass<comparison_imp::DeviceComparisonBar>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl DeviceComparisonBar {
    pub(crate) fn new(laptop_plays: u64, ipod_plays: u64) -> Self {
        let obj: Self = glib::Object::new();
        obj.add_css_class("statistics-chart");
        obj.set_hexpand(true);
        *obj.imp().laptop.borrow_mut() = laptop_plays;
        *obj.imp().ipod.borrow_mut() = ipod_plays;
        obj
    }
}
