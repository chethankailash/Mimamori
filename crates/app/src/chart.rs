//! A small rolling line chart drawn with Cairo (SRS FR-030, FR-033).
//!
//! Series are told apart by line style (solid or dashed) as well as color (SRS NFR-042). Only
//! this widget redraws on each sample.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use gtk::prelude::*;

#[derive(Debug, Default)]
struct Data {
    series: Vec<VecDeque<f64>>,
    capacity: usize,
    /// Fixed maximum (for example 100 for percentages); `None` scales to the data.
    max: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Chart {
    pub widget: gtk::DrawingArea,
    data: Rc<RefCell<Data>>,
}

impl Chart {
    pub fn new(series: usize, max: Option<f64>) -> Self {
        let data = Rc::new(RefCell::new(Data {
            series: vec![VecDeque::new(); series],
            capacity: 60,
            max,
        }));
        let widget = gtk::DrawingArea::builder()
            .content_height(110)
            .hexpand(true)
            .build();
        widget.set_accessible_role(gtk::AccessibleRole::Img);
        crate::theme::register_redraw(&widget);
        let d = data.clone();
        widget.set_draw_func(move |area, cr, w, h| {
            let d = d.borrow();
            let (w, h) = (f64::from(w), f64::from(h));
            let fg = area.color();
            let (r, g, b) = (
                f64::from(fg.red()),
                f64::from(fg.green()),
                f64::from(fg.blue()),
            );

            // Frame and grid.
            cr.set_line_width(1.0);
            cr.set_source_rgba(r, g, b, 0.12);
            for i in 0..=4 {
                let y = (h - 1.0) * f64::from(i) / 4.0 + 0.5;
                cr.move_to(0.0, y);
                cr.line_to(w, y);
            }
            let _ = cr.stroke();

            let max = d.max.unwrap_or_else(|| {
                d.series
                    .iter()
                    .flatten()
                    .copied()
                    .fold(0.0_f64, f64::max)
                    .max(1.0)
                    * 1.15
            });
            let cap = d.capacity.max(2);
            #[allow(clippy::cast_precision_loss)]
            let step = w / (cap - 1) as f64;
            for (si, s) in d.series.iter().enumerate() {
                if s.len() < 2 {
                    continue;
                }
                let colors = crate::theme::chart_colors();
                let (cr_, cg, cb) = colors[si % colors.len()];
                #[allow(clippy::cast_precision_loss)]
                let x0 = w - (s.len() - 1) as f64 * step;
                let y_of = |v: f64| h - (v / max).clamp(0.0, 1.0) * (h - 2.0) - 1.0;
                cr.move_to(x0, y_of(s[0]));
                for (i, v) in s.iter().enumerate().skip(1) {
                    #[allow(clippy::cast_precision_loss)]
                    cr.line_to(x0 + i as f64 * step, y_of(*v));
                }
                if si == 0 {
                    // Fill under the primary series.
                    let path = cr.copy_path();
                    cr.line_to(w, h);
                    cr.line_to(x0, h);
                    cr.close_path();
                    cr.set_source_rgba(cr_, cg, cb, 0.18);
                    let _ = cr.fill();
                    if let Ok(p) = path {
                        cr.append_path(&p);
                    }
                    cr.set_dash(&[], 0.0);
                } else {
                    cr.set_dash(&[5.0, 3.0], 0.0);
                }
                cr.set_source_rgb(cr_, cg, cb);
                cr.set_line_width(2.0);
                let _ = cr.stroke();
                cr.set_dash(&[], 0.0);
            }
        });
        Self { widget, data }
    }

    /// Number of points kept (the time window divided by the refresh interval).
    pub fn set_capacity(&self, n: usize) {
        let mut d = self.data.borrow_mut();
        d.capacity = n.max(2);
        let cap = d.capacity;
        for s in &mut d.series {
            while s.len() > cap {
                s.pop_front();
            }
        }
    }

    pub fn push(&self, values: &[f64]) {
        {
            let mut d = self.data.borrow_mut();
            let cap = d.capacity;
            for (s, v) in d.series.iter_mut().zip(values) {
                s.push_back(*v);
                while s.len() > cap {
                    s.pop_front();
                }
            }
        }
        // Hidden charts draw when they are shown again.
        if self.widget.is_mapped() {
            self.widget.queue_draw();
        }
    }

    /// The chart's text alternative for screen readers (SRS NFR-040).
    pub fn set_description(&self, text: &str) {
        self.widget
            .update_property(&[gtk::accessible::Property::Label(text)]);
    }
}
