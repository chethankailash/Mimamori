//! "Select Color Theme" dialog: arrow keys preview, Enter/click keeps, Escape reverts.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::gdk;

use crate::theme::{self, THEMES, Theme};

fn swatch(t: &'static Theme) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(72)
        .content_height(36)
        .valign(gtk::Align::Center)
        .build();
    area.set_draw_func(move |_, cr, w, h| {
        let (w, h) = (f64::from(w), f64::from(h));
        let parse = |s: &str| gdk::RGBA::parse(s).unwrap_or(gdk::RGBA::BLACK);
        let (bg, fg, accent, c1, c2) = match &t.palette {
            Some(p) => (
                parse(p.window_bg),
                parse(p.fg),
                parse(p.accent),
                parse(p.chart[0]),
                parse(p.chart[1]),
            ),
            None => {
                // System: half light, half dark.
                (
                    parse("#fafafb"),
                    parse("#3d3846"),
                    parse("#3584e4"),
                    parse("#3584e4"),
                    parse("#e66100"),
                )
            }
        };
        let set = |c: &gdk::RGBA| {
            cr.set_source_rgba(
                f64::from(c.red()),
                f64::from(c.green()),
                f64::from(c.blue()),
                f64::from(c.alpha()),
            );
        };
        // Rounded background.
        let r = 6.0;
        cr.new_sub_path();
        cr.arc(w - r, r, r, -std::f64::consts::FRAC_PI_2, 0.0);
        cr.arc(w - r, h - r, r, 0.0, std::f64::consts::FRAC_PI_2);
        cr.arc(
            r,
            h - r,
            r,
            std::f64::consts::FRAC_PI_2,
            std::f64::consts::PI,
        );
        cr.arc(r, r, r, std::f64::consts::PI, 1.5 * std::f64::consts::PI);
        cr.close_path();
        set(&bg);
        let _ = cr.fill_preserve();
        if t.palette.is_none() {
            cr.save().ok();
            cr.clip();
            cr.rectangle(w / 2.0, 0.0, w / 2.0, h);
            cr.set_source_rgb(0.14, 0.14, 0.15);
            let _ = cr.fill();
            cr.restore().ok();
        } else {
            cr.new_path();
        }
        // "Text" bars, accent pill and a tiny chart.
        set(&fg);
        cr.rectangle(8.0, 8.0, 22.0, 3.0);
        cr.rectangle(8.0, 15.0, 16.0, 3.0);
        let _ = cr.fill();
        set(&accent);
        cr.rectangle(8.0, 23.0, 18.0, 6.0);
        let _ = cr.fill();
        cr.set_line_width(2.0);
        set(&c1);
        cr.move_to(36.0, 28.0);
        cr.line_to(46.0, 16.0);
        cr.line_to(54.0, 22.0);
        cr.line_to(64.0, 9.0);
        let _ = cr.stroke();
        set(&c2);
        cr.set_dash(&[3.0, 2.0], 0.0);
        cr.move_to(36.0, 22.0);
        cr.line_to(48.0, 26.0);
        cr.line_to(64.0, 20.0);
        let _ = cr.stroke();
    });
    area
}

/// Shows the picker. `on_commit` is called with the chosen theme ID.
pub fn show(parent: &impl IsA<gtk::Widget>, current: &str, on_commit: impl Fn(&str) + 'static) {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["boxed-list"])
        .build();
    let mut selected_row = None;
    for t in THEMES {
        let row = adw::ActionRow::builder()
            .title(if t.id == theme::SYSTEM {
                gettext("System")
            } else {
                t.name.to_owned()
            })
            .subtitle(match (t.palette.is_some(), t.dark) {
                (false, _) => gettext("Follows your desktop's light or dark style"),
                (true, true) => gettext("Dark"),
                (true, false) => gettext("Light"),
            })
            .activatable(true)
            .build();
        row.add_prefix(&swatch(t));
        list.append(&row);
        if t.id == current {
            selected_row = Some(row);
        }
    }

    let hint = gtk::Label::builder()
        .label(gettext(
            "Use the arrow keys to preview, Enter to keep, Escape to cancel.",
        ))
        .wrap(true)
        .build();
    hint.add_css_class("dim-label");
    hint.add_css_class("caption");
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(12);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    content.append(&list);
    content.append(&hint);
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&content)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&scrolled));
    let dialog = adw::Dialog::builder()
        .title(gettext("Select Color Theme"))
        .content_width(420)
        .content_height(640)
        .child(&toolbar)
        .build();

    let committed = Rc::new(Cell::new(false));
    let original = current.to_owned();
    // Live preview while moving through the list.
    list.connect_row_selected(|_, row| {
        if let Some(row) = row
            && let Some(t) = usize::try_from(row.index())
                .ok()
                .and_then(|i| THEMES.get(i))
        {
            theme::apply(t.id);
        }
    });
    {
        let committed = committed.clone();
        let dialog = dialog.clone();
        list.connect_row_activated(move |_, row| {
            if let Some(t) = usize::try_from(row.index())
                .ok()
                .and_then(|i| THEMES.get(i))
            {
                theme::apply(t.id);
                committed.set(true);
                on_commit(t.id);
            }
            dialog.close();
        });
    }
    dialog.connect_closed(move |_| {
        if !committed.get() {
            theme::apply(&original);
        }
    });

    if let Some(row) = &selected_row {
        list.select_row(Some(row));
    }
    dialog.present(Some(parent));
    if let Some(row) = selected_row {
        row.grab_focus();
    }
}
