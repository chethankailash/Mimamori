//! Column factories shared by the Apps (tree) and Details (flat) views.
//!
//! Cells bind to [`TaskRow`] properties with `GtkExpression`s in `setup`, so they follow the
//! row automatically when it is recycled or when its values change. No per-bind bookkeeping is
//! needed.

use gtk::glib;
use gtk::prelude::*;

use crate::model::TaskRow;

/// How a list item reaches its `TaskRow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// `ListItem.item` is the row.
    Flat,
    /// `ListItem.item` is a `GtkTreeListRow` whose `item` is the row.
    Tree,
}

fn row_expr(shape: Shape) -> gtk::Expression {
    let item = gtk::ListItem::this_expression("item");
    match shape {
        Shape::Flat => item.upcast(),
        Shape::Tree => item.chain_property::<gtk::TreeListRow>("item").upcast(),
    }
}

fn prop(shape: Shape, name: &str) -> gtk::PropertyExpression {
    gtk::PropertyExpression::new(TaskRow::static_type(), Some(row_expr(shape)), name)
}

/// Numeric sorter on a `TaskRow` property.
pub fn numeric_sorter(name: &str) -> gtk::Sorter {
    gtk::NumericSorter::new(Some(gtk::PropertyExpression::new(
        TaskRow::static_type(),
        gtk::Expression::NONE,
        name,
    )))
    .upcast()
}

pub fn string_sorter(name: &str) -> gtk::Sorter {
    let s = gtk::StringSorter::new(Some(gtk::PropertyExpression::new(
        TaskRow::static_type(),
        gtk::Expression::NONE,
        name,
    )));
    s.set_ignore_case(true);
    s.upcast()
}

/// A right- or left-aligned text column bound to a string property.
pub fn text_column(
    shape: Shape,
    title: &str,
    text_prop: &'static str,
    numeric: bool,
    sorter: Option<&gtk::Sorter>,
) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, obj| {
        let item = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
        let label = gtk::Inscription::builder()
            .xalign(if numeric { 1.0 } else { 0.0 })
            .min_chars(if numeric { 11 } else { 4 })
            .build();
        if numeric {
            label.add_css_class("numeric");
        }
        prop(shape, text_prop).bind(&label, "text", Some(item));
        item.set_child(Some(&label));
    });
    let col = gtk::ColumnViewColumn::new(Some(title), Some(factory));
    col.set_resizable(true);
    col.set_sorter(sorter);
    col
}

/// A numeric column with an inline usage bar behind the value (Windows-style heat cells).
/// `frac_prop` is a 0..=1 `TaskRow` property.
pub fn meter_column(
    shape: Shape,
    title: &str,
    text_prop: &'static str,
    frac_prop: &'static str,
    sorter: Option<&gtk::Sorter>,
) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, obj| {
        let item = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
        let bar = gtk::LevelBar::builder()
            .min_value(0.0)
            .max_value(1.0)
            .valign(gtk::Align::Fill)
            .build();
        for name in ["low", "high", "full"] {
            bar.remove_offset_value(Some(name));
        }
        bar.add_css_class("cell-meter");
        let label = gtk::Inscription::builder()
            .xalign(1.0)
            .min_chars(11)
            .margin_end(4)
            .build();
        label.add_css_class("numeric");
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&bar));
        overlay.add_overlay(&label);
        // The text, not the bar, decides the column width.
        overlay.set_measure_overlay(&label, true);
        prop(shape, frac_prop).bind(&bar, "value", Some(item));
        prop(shape, text_prop).bind(&label, "text", Some(item));
        item.set_child(Some(&overlay));
    });
    let col = gtk::ColumnViewColumn::new(Some(title), Some(factory));
    col.set_resizable(true);
    col.set_sorter(sorter);
    col
}

/// Name column: icon + name, with a tree expander in the Apps view.
pub fn name_column(shape: Shape, title: &str) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, obj| {
        let item = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
        let bx = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let image = gtk::Image::builder().pixel_size(16).build();
        let label = gtk::Inscription::builder()
            .hexpand(true)
            .min_chars(18)
            .build();
        bx.append(&image);
        bx.append(&label);
        prop(shape, "gicon").bind(&image, "gicon", Some(item));
        prop(shape, "name").bind(&label, "text", Some(item));
        match shape {
            Shape::Flat => item.set_child(Some(&bx)),
            Shape::Tree => {
                let expander = gtk::TreeExpander::new();
                expander.set_child(Some(&bx));
                gtk::ListItem::this_expression("item").bind(&expander, "list-row", Some(item));
                item.set_child(Some(&expander));
            }
        }
    });
    let col = gtk::ColumnViewColumn::new(Some(title), Some(factory));
    col.set_expand(true);
    col.set_resizable(true);
    col.set_sorter(Some(&string_sorter("name")));
    col
}

/// Status column: text plus a warning icon when the row needs attention.
pub fn status_column(shape: Shape, title: &str) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, obj| {
        let item = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
        let bx = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
        icon.add_css_class("warning");
        let label = gtk::Inscription::builder().min_chars(10).build();
        bx.append(&icon);
        bx.append(&label);
        prop(shape, "attention").bind(&icon, "visible", Some(item));
        prop(shape, "status-text").bind(&label, "text", Some(item));
        item.set_child(Some(&bx));
    });
    let col = gtk::ColumnViewColumn::new(Some(title), Some(factory));
    col.set_resizable(true);
    col.set_sorter(Some(&string_sorter("status-text")));
    col
}

/// Unwraps a list item (a `TaskRow` or a `GtkTreeListRow`) to the row.
pub fn row_of(obj: &glib::Object) -> Option<TaskRow> {
    if let Some(r) = obj.downcast_ref::<gtk::TreeListRow>() {
        return r.item().and_downcast::<TaskRow>();
    }
    obj.downcast_ref::<TaskRow>().cloned()
}
