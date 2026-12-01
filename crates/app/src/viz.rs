//! Dashboard visualizations, following the dataviz method:
//!
//! * **Meter**: the fill carries severity (accent → warning → critical); the track is a light
//!   step of the same color; a warning or critical state also shows an icon and a word.
//! * **Tall segmented bar**: one whole split into parts, 28 px, 2 px gaps between blocks, 4 px
//!   corners, the share printed inside each block that fits, and a legend in block order.
//!   Colors follow the entity (an app keeps its color while it stays in the top five).
//! * **Heatmap**: one-hue sequential ramp; every cell also prints its value.
//!
//! Each widget sets an accessible label and a tooltip so no value is available only as color.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{cairo, pango};

use crate::theme;

type Rgb = (f64, f64, f64);

fn set(cr: &cairo::Context, c: Rgb, a: f64) {
    cr.set_source_rgba(c.0, c.1, c.2, a);
}

fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

/// Severity of a percentage for meters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Normal,
    Warning,
    Critical,
}

impl Level {
    pub fn of(pct: f64, warn: f64, crit: f64) -> Self {
        if pct >= crit {
            Self::Critical
        } else if pct >= warn {
            Self::Warning
        } else {
            Self::Normal
        }
    }

    fn color(self) -> Rgb {
        match self {
            Self::Normal => theme::accent(),
            Self::Warning => theme::hex(theme::STATUS_WARNING),
            Self::Critical => theme::hex(theme::STATUS_CRITICAL),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Meter

#[derive(Debug, Clone)]
pub struct Meter {
    pub widget: gtk::DrawingArea,
    state: Rc<RefCell<(f64, Level)>>,
}

impl Meter {
    pub fn new(height: i32) -> Self {
        let state = Rc::new(RefCell::new((0.0_f64, Level::Normal)));
        let widget = gtk::DrawingArea::builder()
            .content_height(height)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        let st = state.clone();
        widget.set_draw_func(move |_, cr, w, h| {
            let (frac, level) = *st.borrow();
            let (w, h) = (f64::from(w), f64::from(h));
            let c = level.color();
            rounded_rect(cr, 0.0, 0.0, w, h, h / 2.0);
            set(cr, c, 0.22); // lighter step of the same color
            let _ = cr.fill();
            let fw = (w * frac.clamp(0.0, 1.0)).max(if frac > 0.0 { h } else { 0.0 });
            if fw > 0.0 {
                rounded_rect(cr, 0.0, 0.0, fw, h, h / 2.0);
                set(cr, c, 1.0);
                let _ = cr.fill();
            }
        });
        theme::register_redraw(&widget);
        Self { widget, state }
    }

    pub fn set(&self, frac: f64, level: Level) {
        let new = (frac, level);
        if *self.state.borrow() != new {
            self.state.replace(new);
            if self.widget.is_mapped() {
                self.widget.queue_draw();
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Stat tile: title, value, meter, status

#[derive(Debug, Clone)]
pub struct StatTile {
    pub root: gtk::Box,
    value: gtk::Label,
    detail: gtk::Label,
    meter: Meter,
    status_icon: gtk::Image,
    status: gtk::Label,
    title: String,
}

impl StatTile {
    pub fn new(title: &str) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.add_css_class("card");
        root.add_css_class("stat-tile");
        let t = gtk::Label::builder().label(title).xalign(0.0).build();
        t.add_css_class("heading");
        t.add_css_class("dim-label");
        let value = gtk::Label::builder().xalign(0.0).build();
        value.add_css_class("title-1");
        value.add_css_class("numeric");
        // Capped natural width so four tiles fit on one line; the full text is in the tooltip.
        let detail = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .max_width_chars(16)
            .build();
        detail.add_css_class("caption");
        detail.add_css_class("dim-label");
        let meter = Meter::new(8);
        let status_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let status_icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
        let status = gtk::Label::builder().xalign(0.0).build();
        status.add_css_class("caption-heading");
        status_row.append(&status_icon);
        status_row.append(&status);
        status_row.set_visible(false);
        root.append(&t);
        root.append(&value);
        root.append(&meter.widget);
        root.append(&detail);
        root.append(&status_row);
        Self {
            root,
            value,
            detail,
            meter,
            status_icon,
            status,
            title: title.to_owned(),
        }
    }

    pub fn set(&self, value: &str, detail: &str, frac: f64, level: Level, status_text: &str) {
        if self.value.label() == value && self.detail.label() == detail {
            self.meter.set(frac, level);
            return;
        }
        self.value.set_label(value);
        self.detail.set_label(detail);
        self.detail.set_tooltip_text(Some(detail));
        self.meter.set(frac, level);
        let row = self.status.parent();
        match level {
            Level::Normal => {
                if let Some(r) = row {
                    r.set_visible(false);
                }
            }
            Level::Warning | Level::Critical => {
                if let Some(r) = row {
                    r.set_visible(true);
                }
                self.status.set_label(status_text);
                let (icon, class) = if level == Level::Critical {
                    ("dialog-error-symbolic", "error")
                } else {
                    ("dialog-warning-symbolic", "warning")
                };
                self.status_icon.set_icon_name(Some(icon));
                for c in ["error", "warning"] {
                    self.status_icon.remove_css_class(c);
                    self.status.remove_css_class(c);
                }
                self.status_icon.add_css_class(class);
                self.status.add_css_class(class);
            }
        }
        let a11y = format!("{}: {value}. {detail}. {status_text}", self.title);
        self.root
            .update_property(&[gtk::accessible::Property::Label(&a11y)]);
    }
}

// ---------------------------------------------------------------------------------------------
// Meter list: name | bar | figure per row

#[derive(Debug)]
pub struct MeterList {
    pub root: gtk::Grid,
    rows: RefCell<Vec<(gtk::Label, Meter, gtk::Label)>>,
}

impl MeterList {
    pub fn new() -> Self {
        let root = gtk::Grid::builder()
            .column_spacing(12)
            .row_spacing(10)
            .build();
        Self {
            root,
            rows: RefCell::default(),
        }
    }

    /// `items`: `(name, fraction 0..1, figure text, level)`.
    pub fn set(&self, items: &[(String, f64, String, Level)]) {
        let mut rows = self.rows.borrow_mut();
        while rows.len() < items.len() {
            let i = i32::try_from(rows.len()).unwrap_or(0);
            let name = gtk::Label::builder()
                .xalign(0.0)
                .width_chars(14)
                .max_width_chars(22)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            let meter = Meter::new(10);
            let fig = gtk::Label::builder().xalign(1.0).width_chars(7).build();
            fig.add_css_class("numeric");
            self.root.attach(&name, 0, i, 1, 1);
            self.root.attach(&meter.widget, 1, i, 1, 1);
            self.root.attach(&fig, 2, i, 1, 1);
            rows.push((name, meter, fig));
        }
        for (i, (name, meter, fig)) in rows.iter().enumerate() {
            let item = items.get(i);
            for w in [
                name.upcast_ref::<gtk::Widget>(),
                meter.widget.upcast_ref(),
                fig.upcast_ref(),
            ] {
                w.set_visible(item.is_some());
            }
            if let Some((n, frac, f, level)) = item {
                name.set_label(n);
                meter.set(*frac, *level);
                fig.set_label(f);
                let tip = format!("{n}: {f}");
                meter.widget.set_tooltip_text(Some(&tip));
                meter
                    .widget
                    .update_property(&[gtk::accessible::Property::Label(&tip)]);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Tall segmented bar with legend

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// Stable identity for color assignment; `None` = neutral (other / available).
    pub key: Option<String>,
    pub name: String,
    pub value: f64,
    pub amount: String,
    /// Draw as the unfilled remainder (e.g. available memory).
    pub remainder: bool,
}

#[derive(Debug, Default)]
struct SegState {
    parts: Vec<Part>,
    total: f64,
    /// Entity → categorical slot; colors follow the app, not its rank.
    slots: HashMap<String, usize>,
    /// Hit rectangles (x0, x1) per part, for tooltips.
    hits: Vec<(f64, f64)>,
}

impl SegState {
    fn assign_slots(&mut self) {
        let present: Vec<String> = self.parts.iter().filter_map(|p| p.key.clone()).collect();
        self.slots.retain(|k, _| present.contains(k));
        for k in present {
            if !self.slots.contains_key(&k) {
                let used: Vec<usize> = self.slots.values().copied().collect();
                if let Some(free) = (0..5).find(|s| !used.contains(s)) {
                    self.slots.insert(k, free);
                }
            }
        }
    }

    fn color(&self, p: &Part, fg: Rgb) -> (Rgb, f64) {
        match &p.key {
            Some(k) => (
                theme::categorical(self.slots.get(k).copied().unwrap_or(0)),
                1.0,
            ),
            None if p.remainder => (fg, 0.10),
            None => (fg, 0.38),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SegmentedBar {
    pub root: gtk::Box,
    area: gtk::DrawingArea,
    legend: gtk::FlowBox,
    /// Reused legend rows: (swatch, name, amount). Rebuilt only when the number of parts
    /// changes, so a refresh never creates widgets.
    legend_rows: Rc<RefCell<Vec<(gtk::DrawingArea, gtk::Label, gtk::Label)>>>,
    state: Rc<RefCell<SegState>>,
}

impl SegmentedBar {
    pub fn new() -> Self {
        let state: Rc<RefCell<SegState>> = Rc::default();
        let area = gtk::DrawingArea::builder()
            .content_height(28)
            .hexpand(true)
            .has_tooltip(true)
            .build();
        area.set_accessible_role(gtk::AccessibleRole::Img);
        let st = state.clone();
        area.set_draw_func(move |a, cr, w, h| {
            let mut s = st.borrow_mut();
            let (w, h) = (f64::from(w), f64::from(h));
            let fg = a.color();
            let fg = (
                f64::from(fg.red()),
                f64::from(fg.green()),
                f64::from(fg.blue()),
            );
            let gap = 2.0;
            let n = s.parts.iter().filter(|p| p.value > 0.0).count();
            let usable = (w - gap * n.saturating_sub(1) as f64).max(0.0);
            let total = s.total.max(1.0);
            let mut x = 0.0;
            let mut hits = Vec::with_capacity(s.parts.len());
            for p in &s.parts {
                if p.value <= 0.0 {
                    hits.push((x, x));
                    continue;
                }
                let pw = (p.value / total * usable).max(1.0);
                let (c, alpha) = s.color(p, fg);
                rounded_rect(cr, x, 0.0, pw, h, 4.0);
                set(cr, c, alpha);
                let _ = cr.fill();
                // Share inside the block, if it fits.
                let share = format!("{:.0}%", p.value / total * 100.0);
                let layout = a.create_pango_layout(Some(&share));
                let (tw, th) = layout.pixel_size();
                if f64::from(tw) + 12.0 <= pw {
                    let ink = if alpha < 1.0 { fg } else { theme::ink_on(c) };
                    set(cr, ink, if alpha < 1.0 { 0.8 } else { 1.0 });
                    cr.move_to(x + 6.0, (h - f64::from(th)) / 2.0);
                    pangocairo::functions::show_layout(cr, &layout);
                }
                hits.push((x, x + pw));
                x += pw + gap;
            }
            s.hits = hits;
        });
        let st = state.clone();
        area.connect_query_tooltip(move |_, x, _, _, tip| {
            let s = st.borrow();
            let x = f64::from(x);
            let Some(i) = s.hits.iter().position(|(a, b)| x >= *a && x < *b) else {
                return false;
            };
            let p = &s.parts[i];
            tip.set_text(Some(&format!(
                "{}: {} ({:.0}%)",
                p.name,
                p.amount,
                p.value / s.total.max(1.0) * 100.0
            )));
            true
        });
        theme::register_redraw(&area);

        let legend = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(4)
            .min_children_per_line(1)
            .column_spacing(16)
            .row_spacing(4)
            .build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
        root.append(&area);
        root.append(&legend);
        Self {
            root,
            area,
            legend,
            legend_rows: Rc::default(),
            state,
        }
    }

    pub fn set(&self, parts: Vec<Part>, total: f64) {
        {
            let mut s = self.state.borrow_mut();
            if s.parts == parts && s.total == total {
                return;
            }
            s.parts = parts;
            s.total = total;
            s.assign_slots();
        }
        let s = self.state.borrow();
        let mut rows = self.legend_rows.borrow_mut();
        if rows.len() != s.parts.len() {
            while let Some(c) = self.legend.first_child() {
                self.legend.remove(&c);
            }
            rows.clear();
            for i in 0..s.parts.len() {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                let sw = gtk::DrawingArea::builder()
                    .content_width(10)
                    .content_height(10)
                    .valign(gtk::Align::Center)
                    .build();
                let st = self.state.clone();
                // Looks up the part by position at draw time, so the closure never goes stale.
                sw.set_draw_func(move |a, cr, w, h| {
                    let st = st.borrow();
                    let Some(part) = st.parts.get(i) else { return };
                    let fg = a.color();
                    let fg = (
                        f64::from(fg.red()),
                        f64::from(fg.green()),
                        f64::from(fg.blue()),
                    );
                    let (c, alpha) = st.color(part, fg);
                    rounded_rect(cr, 0.0, 0.0, f64::from(w), f64::from(h), 3.0);
                    set(cr, c, if part.remainder { 0.25 } else { alpha });
                    let _ = cr.fill();
                });
                theme::register_redraw(&sw);
                let name = gtk::Label::new(None);
                name.set_ellipsize(pango::EllipsizeMode::End);
                name.set_max_width_chars(20);
                let amount = gtk::Label::new(None);
                amount.add_css_class("dim-label");
                amount.add_css_class("numeric");
                row.append(&sw);
                row.append(&name);
                row.append(&amount);
                self.legend.append(&row);
                if let Some(c) = row.parent() {
                    c.set_focusable(false);
                }
                rows.push((sw, name, amount));
            }
        }
        let mut a11y = Vec::with_capacity(s.parts.len());
        for ((sw, name, amount), p) in rows.iter().zip(&s.parts) {
            if name.label() != p.name {
                name.set_label(&p.name);
                sw.queue_draw();
            }
            if amount.label() != p.amount {
                amount.set_label(&p.amount);
            }
            a11y.push(format!("{} {}", p.name, p.amount));
        }
        self.area
            .update_property(&[gtk::accessible::Property::Label(&a11y.join(", "))]);
        if self.area.is_mapped() {
            self.area.queue_draw();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Heatmap of per-core usage

const MAX_COLS: usize = 8;
const CELL_H: f64 = 40.0;
const CELL_GAP: f64 = 4.0;

/// Up to eight cells per row, stretched to the available width. The height depends only on the
/// number of cores, so layout never depends on drawing (no resize feedback loop).
fn grid(n: usize, width: f64) -> (usize, f64) {
    let cols = n.clamp(1, MAX_COLS);
    let cell_w = ((width - CELL_GAP * (cols - 1) as f64) / cols as f64).max(24.0);
    (cols, cell_w)
}

#[derive(Debug, Clone)]
pub struct CoreHeatmap {
    pub widget: gtk::DrawingArea,
    values: Rc<RefCell<Vec<f32>>>,
}

impl CoreHeatmap {
    pub fn new() -> Self {
        let values: Rc<RefCell<Vec<f32>>> = Rc::default();
        let widget = gtk::DrawingArea::builder()
            .hexpand(true)
            .has_tooltip(true)
            .content_height(CELL_H as i32)
            .build();
        widget.set_accessible_role(gtk::AccessibleRole::Img);
        let v = values.clone();
        widget.set_draw_func(move |a, cr, w, _| {
            let v = v.borrow();
            let (cols, cell_w) = grid(v.len(), f64::from(w));
            let small = pango::FontDescription::from_string("Sans 7");
            let bold = pango::FontDescription::from_string("Sans Bold 10");
            for (i, val) in v.iter().enumerate() {
                let (cx, cy) = ((i % cols) as f64, (i / cols) as f64);
                let (x, y) = (cx * (cell_w + CELL_GAP), cy * (CELL_H + CELL_GAP));
                let c = theme::sequential(f64::from(*val) / 100.0);
                rounded_rect(cr, x, y, cell_w, CELL_H, 4.0);
                set(cr, c, 1.0);
                let _ = cr.fill();
                set(cr, theme::ink_on(c), 1.0);
                let label = a.create_pango_layout(Some(&format!("{}", i + 1)));
                label.set_font_description(Some(&small));
                cr.move_to(x + 5.0, y + 3.0);
                pangocairo::functions::show_layout(cr, &label);
                let pct = a.create_pango_layout(Some(&format!("{val:.0}%")));
                pct.set_font_description(Some(&bold));
                let (tw, th) = pct.pixel_size();
                cr.move_to(
                    x + cell_w - f64::from(tw) - 5.0,
                    y + CELL_H - f64::from(th) - 3.0,
                );
                pangocairo::functions::show_layout(cr, &pct);
            }
        });
        let v = values.clone();
        widget.connect_query_tooltip(move |a, x, y, _, tip| {
            let v = v.borrow();
            let (cols, cell_w) = grid(v.len(), f64::from(a.width()));
            let cx = (f64::from(x) / (cell_w + CELL_GAP)) as usize;
            let cy = (f64::from(y) / (CELL_H + CELL_GAP)) as usize;
            let i = cy * cols + cx;
            match v.get(i) {
                Some(val) if cx < cols => {
                    tip.set_text(Some(&format!("Core {}: {val:.0}%", i + 1)));
                    true
                }
                _ => false,
            }
        });
        theme::register_redraw(&widget);
        Self { widget, values }
    }

    pub fn set(&self, values: &[f32]) {
        if self.values.borrow().len() != values.len() {
            let rows = values.len().div_ceil(MAX_COLS).max(1) as f64;
            self.widget
                .set_content_height((rows * (CELL_H + CELL_GAP) - CELL_GAP) as i32);
        }
        self.values.replace(values.to_vec());
        if self.widget.is_mapped() {
            self.widget.queue_draw();
        }
    }

    /// Text alternative, refreshed only while visible.
    pub fn describe(&self) {
        let v = self.values.borrow();
        let avg = v.iter().copied().sum::<f32>() / v.len().max(1) as f32;
        let busiest = v.iter().copied().fold(0.0_f32, f32::max);
        self.widget
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "{} cores, average {avg:.0}%, busiest {busiest:.0}%",
                v.len()
            ))]);
    }
}
