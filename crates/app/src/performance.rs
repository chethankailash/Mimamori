//! Performance view: CPU, memory, disk and network charts, pressure, and per-core usage
//! (SRS FR-030..FR-033).

use gettextrs::gettext;
use gtk::prelude::*;
use mimamori_core::protocol::{PressureSnapshot, Sample};

use crate::chart::Chart;
use crate::format;

const WINDOW_SECS: u32 = 60;

#[derive(Debug)]
struct Card {
    root: gtk::Box,
    value: gtk::Label,
    chart: Option<Chart>,
}

fn card(title: &str, chart: Option<Chart>, legend: Option<&str>) -> Card {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    root.add_css_class("card");
    root.add_css_class("perf-card");
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let t = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .hexpand(true)
        .build();
    t.add_css_class("heading");
    let value = gtk::Label::builder().xalign(1.0).build();
    value.add_css_class("numeric");
    head.append(&t);
    head.append(&value);
    root.append(&head);
    if let Some(c) = &chart {
        root.append(&c.widget);
    }
    if let Some(l) = legend {
        let legend = gtk::Label::builder().label(l).xalign(0.0).build();
        legend.add_css_class("dim-label");
        legend.add_css_class("caption");
        root.append(&legend);
    }
    Card { root, value, chart }
}

#[derive(Debug)]
struct PressureRow {
    bar: gtk::LevelBar,
    value: gtk::Label,
}

#[derive(Debug)]
pub struct PerformancePage {
    pub root: gtk::ScrolledWindow,
    cpu: Card,
    mem: Card,
    disk: Card,
    net: Card,
    swap: gtk::Label,
    pressure: [PressureRow; 3],
    pressure_note: gtk::Label,
    cores: gtk::FlowBox,
    core_bars: std::cell::RefCell<Vec<(gtk::LevelBar, gtk::Label)>>,
    window_label: gtk::Label,
}

impl PerformancePage {
    pub fn new() -> Self {
        let window_label = gtk::Label::builder().xalign(0.0).build();
        window_label.add_css_class("dim-label");

        let cpu = card(&gettext("CPU"), Some(Chart::new(1, Some(100.0))), None);
        let mem = card(&gettext("Memory"), Some(Chart::new(1, Some(100.0))), None);
        let solid_dashed = |a: &str, b: &str| format!("━ {a}    ┅ {b}");
        let disk = card(
            &gettext("Disk"),
            Some(Chart::new(2, None)),
            Some(&solid_dashed(&gettext("Read"), &gettext("Write"))),
        );
        let net = card(
            &gettext("Network"),
            Some(Chart::new(2, None)),
            Some(&solid_dashed(&gettext("Received"), &gettext("Sent"))),
        );

        // Swap and pressure.
        let pcard = gtk::Box::new(gtk::Orientation::Vertical, 8);
        pcard.add_css_class("card");
        pcard.add_css_class("perf-card");
        let ptitle = gtk::Label::builder()
            .label(gettext("Swap and Pressure"))
            .xalign(0.0)
            .build();
        ptitle.add_css_class("heading");
        pcard.append(&ptitle);
        let grid = gtk::Grid::builder()
            .column_spacing(12)
            .row_spacing(6)
            .build();
        let swap_l = gtk::Label::builder()
            .label(gettext("Swap used"))
            .xalign(0.0)
            .build();
        let swap = gtk::Label::builder().xalign(1.0).hexpand(true).build();
        swap.add_css_class("numeric");
        grid.attach(&swap_l, 0, 0, 1, 1);
        grid.attach(&swap, 1, 0, 2, 1);
        let mk = |row: i32, name: String| {
            let l = gtk::Label::builder().label(&name).xalign(0.0).build();
            let bar = gtk::LevelBar::builder()
                .min_value(0.0)
                .max_value(100.0)
                .hexpand(true)
                .valign(gtk::Align::Center)
                .build();
            bar.update_property(&[gtk::accessible::Property::Label(&name)]);
            let value = gtk::Label::builder().xalign(1.0).width_chars(7).build();
            value.add_css_class("numeric");
            grid.attach(&l, 0, row, 1, 1);
            grid.attach(&bar, 1, row, 1, 1);
            grid.attach(&value, 2, row, 1, 1);
            PressureRow { bar, value }
        };
        let pressure = [
            mk(1, gettext("CPU pressure")),
            mk(2, gettext("Memory pressure")),
            mk(3, gettext("I/O pressure")),
        ];
        pcard.append(&grid);
        let pressure_note = gtk::Label::builder()
            .label(gettext(
                "Pressure is the share of the last 10 seconds in which programs had to wait for a resource.",
            ))
            .wrap(true)
            .xalign(0.0)
            .build();
        pressure_note.add_css_class("dim-label");
        pressure_note.add_css_class("caption");
        pcard.append(&pressure_note);

        // Per-core.
        let cores_card = gtk::Box::new(gtk::Orientation::Vertical, 8);
        cores_card.add_css_class("card");
        cores_card.add_css_class("perf-card");
        let ctitle = gtk::Label::builder()
            .label(gettext("CPU Cores"))
            .xalign(0.0)
            .build();
        ctitle.add_css_class("heading");
        let cores = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(4)
            .max_children_per_line(16)
            .homogeneous(true)
            .column_spacing(6)
            .row_spacing(6)
            .build();
        cores_card.append(&ctitle);
        cores_card.append(&cores);

        let flow = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(1)
            .max_children_per_line(2)
            .homogeneous(true)
            .column_spacing(12)
            .row_spacing(12)
            .build();
        for w in [&cpu.root, &mem.root, &disk.root, &net.root] {
            flow.append(w);
        }
        flow.append(&pcard);
        flow.append(&cores_card);
        // Cards are not interactive; keep them out of the keyboard focus chain.
        let mut child = flow.first_child();
        while let Some(c) = child {
            c.set_focusable(false);
            child = c.next_sibling();
        }

        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        content.set_margin_top(12);
        content.set_margin_bottom(12);
        content.set_margin_start(12);
        content.set_margin_end(12);
        content.append(&window_label);
        content.append(&flow);
        let clamp = adw::Clamp::builder()
            .maximum_size(1200)
            .child(&content)
            .build();
        let root = gtk::ScrolledWindow::builder()
            .child(&clamp)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();

        let page = Self {
            root,
            cpu,
            mem,
            disk,
            net,
            swap,
            pressure,
            pressure_note,
            cores,
            core_bars: std::cell::RefCell::default(),
            window_label,
        };
        page.set_interval(1000);
        page
    }

    pub fn set_interval(&self, ms: u32) {
        let n = (WINDOW_SECS * 1000 / ms.max(1)) as usize + 1;
        for c in [&self.cpu, &self.mem, &self.disk, &self.net] {
            if let Some(ch) = &c.chart {
                ch.set_capacity(n);
            }
        }
        self.window_label.set_label(
            &gettext("Charts show the last {} seconds.").replace("{}", &WINDOW_SECS.to_string()),
        );
    }

    fn set_pressure(row: &PressureRow, p: Option<PressureSnapshot>) {
        if let Some(p) = p {
            row.bar.set_value(f64::from(p.some_avg10).min(100.0));
            row.value
                .set_label(&format::percent(f64::from(p.some_avg10)));
        } else {
            row.bar.set_value(0.0);
            row.value.set_label("—");
        }
    }

    pub fn update(&self, s: &Sample) {
        let sys = &s.system;
        let cpu = f64::from(sys.cpu_percent.unwrap_or(0.0));
        self.cpu.value.set_label(&format::percent(cpu));
        if let Some(ch) = &self.cpu.chart {
            ch.push(&[cpu]);
            ch.set_description(&gettext("CPU usage {}").replace("{}", &format::percent(cpu)));
        }

        #[allow(clippy::cast_precision_loss)]
        let mem_pct = if sys.mem_total > 0 {
            sys.mem_used as f64 / sys.mem_total as f64 * 100.0
        } else {
            0.0
        };
        let mem_text = gettext("{used} of {total}")
            .replace("{used}", &format::bytes(sys.mem_used))
            .replace("{total}", &format::bytes(sys.mem_total));
        self.mem.value.set_label(&mem_text);
        if let Some(ch) = &self.mem.chart {
            ch.push(&[mem_pct]);
            ch.set_description(&gettext("Memory in use {}").replace("{}", &mem_text));
        }

        let both =
            |a: Option<f64>, b: Option<f64>| format!("{} / {}", format::rate(a), format::rate(b));
        self.disk
            .value
            .set_label(&both(sys.disk_read_bps, sys.disk_write_bps));
        if let Some(ch) = &self.disk.chart {
            ch.push(&[
                sys.disk_read_bps.unwrap_or(0.0),
                sys.disk_write_bps.unwrap_or(0.0),
            ]);
            ch.set_description(
                &gettext("Disk read and write {}")
                    .replace("{}", &both(sys.disk_read_bps, sys.disk_write_bps)),
            );
        }
        self.net
            .value
            .set_label(&both(sys.net_rx_bps, sys.net_tx_bps));
        if let Some(ch) = &self.net.chart {
            ch.push(&[sys.net_rx_bps.unwrap_or(0.0), sys.net_tx_bps.unwrap_or(0.0)]);
            ch.set_description(
                &gettext("Network received and sent {}")
                    .replace("{}", &both(sys.net_rx_bps, sys.net_tx_bps)),
            );
        }

        self.swap.set_label(
            &gettext("{used} of {total}")
                .replace("{used}", &format::bytes(sys.swap_used))
                .replace("{total}", &format::bytes(sys.swap_total)),
        );
        Self::set_pressure(&self.pressure[0], sys.pressure_cpu);
        Self::set_pressure(&self.pressure[1], sys.pressure_memory);
        Self::set_pressure(&self.pressure[2], sys.pressure_io);
        if sys.pressure_cpu.is_none() {
            self.pressure_note.set_label(&gettext(
                "Pressure information is not available on this system (the kernel does not provide PSI).",
            ));
        }

        let mut bars = self.core_bars.borrow_mut();
        if bars.len() != sys.per_core_percent.len() {
            while let Some(c) = self.cores.first_child() {
                self.cores.remove(&c);
            }
            bars.clear();
            for i in 0..sys.per_core_percent.len() {
                let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
                let bar = gtk::LevelBar::builder()
                    .orientation(gtk::Orientation::Vertical)
                    .inverted(true)
                    .min_value(0.0)
                    .max_value(100.0)
                    .height_request(48)
                    .halign(gtk::Align::Center)
                    .build();
                let name = gettext("Core {}").replace("{}", &(i + 1).to_string());
                bar.update_property(&[gtk::accessible::Property::Label(&name)]);
                let l = gtk::Label::new(None);
                l.add_css_class("caption");
                l.add_css_class("numeric");
                b.append(&bar);
                b.append(&l);
                b.set_tooltip_text(Some(&name));
                self.cores.append(&b);
                bars.push((bar, l));
            }
        }
        for ((bar, l), v) in bars.iter().zip(&sys.per_core_percent) {
            bar.set_value(f64::from(*v));
            l.set_label(&format::percent(f64::from(*v)));
        }
    }
}
