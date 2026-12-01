//! Performance view: a graphical dashboard (SRS FR-030..FR-033).
//!
//! Stat tiles with meters lead, followed by history charts, memory by app (a segmented bar),
//! the top apps by CPU and the waiting-for-resources meters, disk and network history, and a
//! per-core heatmap. Forms follow the dataviz method: meters for ratios against a limit, a
//! segmented bar for one whole, a one-hue heatmap for many magnitudes, and lines for time.

use gettextrs::gettext;
use gtk::prelude::*;
use mimamori_core::protocol::{PressureSnapshot, Sample};

use crate::chart::Chart;
use crate::format;
use crate::viz::{CoreHeatmap, Level, MeterList, Part, SegmentedBar, StatTile};

const WINDOW_SECS: u32 = 60;

fn card(
    title: &str,
    subtitle: Option<&str>,
    body: &impl IsA<gtk::Widget>,
) -> (gtk::Box, gtk::Label) {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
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
    if let Some(s) = subtitle {
        let l = gtk::Label::builder()
            .label(s)
            .xalign(0.0)
            .wrap(true)
            .build();
        l.add_css_class("dim-label");
        l.add_css_class("caption");
        root.append(&l);
    }
    root.append(body);
    (root, value)
}

fn legend(items: &[&str]) -> gtk::Label {
    let l = gtk::Label::builder()
        .label(items.join("    "))
        .xalign(0.0)
        .build();
    l.add_css_class("dim-label");
    l.add_css_class("caption");
    l
}

fn section(min: u32, max: u32) -> gtk::FlowBox {
    gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .min_children_per_line(min)
        .max_children_per_line(max)
        .homogeneous(true)
        .column_spacing(12)
        .row_spacing(12)
        .build()
}

fn unfocusable(flow: &gtk::FlowBox) {
    let mut child = flow.first_child();
    while let Some(c) = child {
        c.set_focusable(false);
        child = c.next_sibling();
    }
}

fn rate_pair_formatter(a: String, b: String) -> impl Fn(&[f64]) -> String {
    move |v| {
        format!(
            "{a} {} · {b} {}",
            format::rate(v.first().copied()),
            format::rate(v.get(1).copied())
        )
    }
}

#[derive(Debug)]
pub struct PerformancePage {
    pub root: gtk::ScrolledWindow,
    cpu_tile: StatTile,
    mem_tile: StatTile,
    swap_tile: StatTile,
    wait_tile: StatTile,
    cpu_chart: Chart,
    cpu_value: gtk::Label,
    mem_chart: Chart,
    mem_value: gtk::Label,
    mem_bar: SegmentedBar,
    top_cpu: MeterList,
    waiting: MeterList,
    disk_chart: Chart,
    disk_value: gtk::Label,
    net_chart: Chart,
    net_value: gtk::Label,
    cores: CoreHeatmap,
    window_label: gtk::Label,
}

impl PerformancePage {
    pub fn new() -> Self {
        let window_label = gtk::Label::builder().xalign(0.0).build();
        window_label.add_css_class("dim-label");

        // Stat tiles.
        let cpu_tile = StatTile::new(&gettext("CPU"));
        let mem_tile = StatTile::new(&gettext("Memory"));
        let swap_tile = StatTile::new(&gettext("Swap"));
        let wait_tile = StatTile::new(&gettext("Waiting"));
        let tiles = section(2, 4);
        for t in [&cpu_tile, &mem_tile, &swap_tile, &wait_tile] {
            tiles.append(&t.root);
        }

        // History.
        let cpu_chart = Chart::new(1, Some(100.0));
        cpu_chart.set_formatter(|v| format::percent(v[0]));
        let mem_chart = Chart::new(1, Some(100.0));
        mem_chart.set_formatter(|v| gettext("{} in use").replace("{}", &format::percent(v[0])));
        let (cpu_card, cpu_value) = card(&gettext("CPU History"), None, &cpu_chart.widget);
        let (mem_card, mem_value) = card(&gettext("Memory History"), None, &mem_chart.widget);
        let history = section(1, 2);
        history.append(&cpu_card);
        history.append(&mem_card);

        // Memory by app.
        let mem_bar = SegmentedBar::new();
        let (mem_by_app, _) = card(
            &gettext("Memory by App"),
            Some(&gettext("How your memory is shared between apps right now")),
            &mem_bar.root,
        );

        // Top apps and waiting.
        let top_cpu = MeterList::new();
        let (top_card, _) = card(&gettext("Top Apps by CPU"), None, &top_cpu.root);
        let waiting = MeterList::new();
        let (wait_card, _) = card(
            &gettext("Waiting for Resources"),
            Some(&gettext(
                "Share of the last 10 seconds in which programs waited for each resource",
            )),
            &waiting.root,
        );
        let lists = section(1, 2);
        lists.append(&top_card);
        lists.append(&wait_card);

        // Disk and network.
        let disk_chart = Chart::new(2, None);
        disk_chart.set_formatter(rate_pair_formatter(gettext("Read"), gettext("Write")));
        let net_chart = Chart::new(2, None);
        net_chart.set_formatter(rate_pair_formatter(gettext("Received"), gettext("Sent")));
        let disk_body = gtk::Box::new(gtk::Orientation::Vertical, 6);
        disk_body.append(&disk_chart.widget);
        disk_body.append(&legend(&[
            &format!("━ {}", gettext("Read")),
            &format!("┅ {}", gettext("Write")),
        ]));
        let net_body = gtk::Box::new(gtk::Orientation::Vertical, 6);
        net_body.append(&net_chart.widget);
        net_body.append(&legend(&[
            &format!("━ {}", gettext("Received")),
            &format!("┅ {}", gettext("Sent")),
        ]));
        let (disk_card, disk_value) = card(&gettext("Disk"), None, &disk_body);
        let (net_card, net_value) = card(&gettext("Network"), None, &net_body);
        let io = section(1, 2);
        io.append(&disk_card);
        io.append(&net_card);

        // Cores.
        let cores = CoreHeatmap::new();
        let (cores_card, _) = card(
            &gettext("CPU Cores"),
            Some(&gettext("Darker tiles are busier")),
            &cores.widget,
        );

        for f in [&tiles, &history, &lists, &io] {
            unfocusable(f);
        }

        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        content.set_margin_top(12);
        content.set_margin_bottom(18);
        content.set_margin_start(12);
        content.set_margin_end(12);
        content.append(&tiles);
        content.append(&history);
        content.append(&mem_by_app);
        content.append(&lists);
        content.append(&io);
        content.append(&cores_card);
        content.append(&window_label);
        let clamp = adw::Clamp::builder()
            .maximum_size(1280)
            .child(&content)
            .build();
        let root = gtk::ScrolledWindow::builder()
            .child(&clamp)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();

        let page = Self {
            root,
            cpu_tile,
            mem_tile,
            swap_tile,
            wait_tile,
            cpu_chart,
            cpu_value,
            mem_chart,
            mem_value,
            mem_bar,
            top_cpu,
            waiting,
            disk_chart,
            disk_value,
            net_chart,
            net_value,
            cores,
            window_label,
        };
        page.set_interval(1000);
        page
    }

    pub fn set_interval(&self, ms: u32) {
        let n = (WINDOW_SECS * 1000 / ms.max(1)) as usize + 1;
        let secs = f64::from(ms) / 1000.0;
        for c in [
            &self.cpu_chart,
            &self.mem_chart,
            &self.disk_chart,
            &self.net_chart,
        ] {
            c.set_capacity(n, secs);
        }
        self.window_label.set_label(
            &gettext("Charts show the last {} seconds. Hover over a chart to see values.")
                .replace("{}", &WINDOW_SECS.to_string()),
        );
    }

    fn worst_pressure(p: [Option<PressureSnapshot>; 3]) -> Option<f64> {
        p.iter()
            .flatten()
            .map(|x| f64::from(x.some_avg10))
            .reduce(f64::max)
    }

    fn update_tiles(&self, s: &Sample) {
        let sys = &s.system;
        let cpu = f64::from(sys.cpu_percent.unwrap_or(0.0));
        let busiest = sys.per_core_percent.iter().copied().fold(0.0_f32, f32::max);
        let cpu_level = Level::of(cpu, 75.0, 90.0);
        self.cpu_tile.set(
            &format::percent(cpu),
            &gettext("{n} cores · busiest {b}")
                .replace("{n}", &sys.logical_cpus.to_string())
                .replace("{b}", &format::percent(f64::from(busiest))),
            cpu / 100.0,
            cpu_level,
            &if cpu_level == Level::Critical {
                gettext("Overloaded")
            } else {
                gettext("Busy")
            },
        );

        let mem_frac = if sys.mem_total > 0 {
            sys.mem_used as f64 / sys.mem_total as f64
        } else {
            0.0
        };
        let mem_level = Level::of(mem_frac * 100.0, 80.0, 95.0);
        self.mem_tile.set(
            &format::bytes(sys.mem_used),
            &gettext("of {total} · {pct} in use")
                .replace("{total}", &format::bytes(sys.mem_total))
                .replace("{pct}", &format::percent(mem_frac * 100.0)),
            mem_frac,
            mem_level,
            &if mem_level == Level::Critical {
                gettext("Almost full")
            } else {
                gettext("Running low")
            },
        );

        if sys.swap_total == 0 {
            self.swap_tile
                .set("—", &gettext("No swap configured"), 0.0, Level::Normal, "");
        } else {
            let f = sys.swap_used as f64 / sys.swap_total as f64;
            let level = Level::of(f * 100.0, 50.0, 80.0);
            self.swap_tile.set(
                &format::bytes(sys.swap_used),
                &gettext("of {}").replace("{}", &format::bytes(sys.swap_total)),
                f,
                level,
                &if level == Level::Critical {
                    gettext("Heavy swapping")
                } else {
                    gettext("In use")
                },
            );
        }

        match Self::worst_pressure([sys.pressure_cpu, sys.pressure_memory, sys.pressure_io]) {
            Some(w) => {
                let level = Level::of(w, 10.0, 25.0);
                self.wait_tile.set(
                    &format::percent(w),
                    &gettext("Programs waiting for a resource"),
                    w / 100.0,
                    level,
                    &if level == Level::Critical {
                        gettext("Slowed down")
                    } else {
                        gettext("Some delay")
                    },
                );
            }
            None => self.wait_tile.set(
                "—",
                &gettext("Not available on this system"),
                0.0,
                Level::Normal,
                "",
            ),
        }
    }

    fn update_memory_by_app(&self, s: &Sample) {
        let sys = &s.system;
        let mut apps: Vec<_> = s.apps.iter().collect();
        apps.sort_by_key(|a| std::cmp::Reverse(a.mem_bytes));
        apps.truncate(5);
        let mut parts: Vec<Part> = apps
            .iter()
            .map(|a| Part {
                key: Some(a.id.clone()),
                name: a.name.clone(),
                value: a.mem_bytes as f64,
                amount: format::bytes(a.mem_bytes),
                remainder: false,
            })
            .collect();
        let top: u64 = apps.iter().map(|a| a.mem_bytes).sum();
        let other = sys.mem_used.saturating_sub(top);
        parts.push(Part {
            key: None,
            name: gettext("Everything else"),
            value: other as f64,
            amount: format::bytes(other),
            remainder: false,
        });
        parts.push(Part {
            key: None,
            name: gettext("Available"),
            value: sys.mem_available as f64,
            amount: format::bytes(sys.mem_available),
            remainder: true,
        });
        // Work in MiB so the bar only redraws when something visibly changes.
        for p in &mut parts {
            p.value = (p.value / 1_048_576.0).round();
        }
        self.mem_bar
            .set(parts, (sys.mem_total as f64 / 1_048_576.0).round());
    }

    fn update_lists(&self, s: &Sample) {
        let sys = &s.system;
        let logical = f64::from(sys.logical_cpus.max(1));
        let mut by_cpu: Vec<_> = s.apps.iter().filter(|a| a.cpu_core_percent > 0.0).collect();
        by_cpu.sort_by(|a, b| b.cpu_core_percent.total_cmp(&a.cpu_core_percent));
        by_cpu.truncate(5);
        let items: Vec<(String, f64, String, Level)> = if by_cpu.is_empty() {
            vec![(
                gettext("All apps are idle"),
                0.0,
                "0%".to_owned(),
                Level::Normal,
            )]
        } else {
            by_cpu
                .iter()
                .map(|a| {
                    let pct = f64::from(a.cpu_core_percent) / logical;
                    (
                        a.name.clone(),
                        pct / 100.0,
                        format::percent(pct),
                        Level::of(pct, 75.0, 90.0),
                    )
                })
                .collect()
        };
        self.top_cpu.set(&items);

        let row = |name: String, p: Option<PressureSnapshot>| match p {
            Some(p) => {
                let v = f64::from(p.some_avg10);
                (
                    name,
                    v / 100.0,
                    format::percent(v),
                    Level::of(v, 10.0, 25.0),
                )
            }
            None => (name, 0.0, "—".to_owned(), Level::Normal),
        };
        self.waiting.set(&[
            row(gettext("CPU"), sys.pressure_cpu),
            row(gettext("Memory"), sys.pressure_memory),
            row(gettext("Disk I/O"), sys.pressure_io),
        ]);
    }

    fn mem_pct(s: &Sample) -> f64 {
        let sys = &s.system;
        if sys.mem_total > 0 {
            sys.mem_used as f64 / sys.mem_total as f64 * 100.0
        } else {
            0.0
        }
    }

    /// The values one sample adds to the charts.
    pub fn history_point(s: &Sample) -> [f64; 6] {
        let sys = &s.system;
        [
            f64::from(sys.cpu_percent.unwrap_or(0.0)),
            Self::mem_pct(s),
            sys.disk_read_bps.unwrap_or(0.0),
            sys.disk_write_bps.unwrap_or(0.0),
            sys.net_rx_bps.unwrap_or(0.0),
            sys.net_tx_bps.unwrap_or(0.0),
        ]
    }

    /// Adds one point to every chart.
    pub fn push_point(&self, v: &[f64; 6]) {
        self.cpu_chart.push(&[v[0]]);
        self.mem_chart.push(&[v[1]]);
        self.disk_chart.push(&[v[2], v[3]]);
        self.net_chart.push(&[v[4], v[5]]);
    }

    /// Updates everything else. Called only while the page is visible (and when it is shown).
    pub fn update(&self, s: &Sample) {
        let sys = &s.system;
        self.update_tiles(s);

        let cpu = f64::from(sys.cpu_percent.unwrap_or(0.0));
        self.cpu_chart
            .set_description(&gettext("CPU usage {}").replace("{}", &format::percent(cpu)));
        self.cpu_value.set_label(&format::percent(cpu));
        let mem_text = gettext("{used} of {total}")
            .replace("{used}", &format::bytes(sys.mem_used))
            .replace("{total}", &format::bytes(sys.mem_total));
        self.mem_chart
            .set_description(&gettext("Memory in use {}").replace("{}", &mem_text));
        self.mem_value.set_label(&mem_text);

        self.update_memory_by_app(s);
        self.update_lists(s);

        let both =
            |a: Option<f64>, b: Option<f64>| format!("{} / {}", format::rate(a), format::rate(b));
        let disk = both(sys.disk_read_bps, sys.disk_write_bps);
        self.disk_value.set_label(&disk);
        self.disk_chart
            .set_description(&gettext("Disk read and write {}").replace("{}", &disk));
        let net = both(sys.net_rx_bps, sys.net_tx_bps);
        self.net_value.set_label(&net);
        self.net_chart
            .set_description(&gettext("Network received and sent {}").replace("{}", &net));

        self.cores.set(&sys.per_core_percent);
        self.cores.describe();
    }
}

/// Builds the dashboard only when it is first shown: it is the largest page, and building it at
/// startup delayed the first painted frame by about 70 ms. Chart history is kept in a small ring
/// from launch, so the charts are full when the page appears.
#[derive(Debug)]
pub struct LazyPerformance {
    pub container: gtk::Box,
    page: std::cell::OnceCell<PerformancePage>,
    history: std::cell::RefCell<std::collections::VecDeque<[f64; 6]>>,
    interval_ms: std::cell::Cell<u32>,
}

/// Enough points for the chart window at the fastest refresh (0.5 s).
const HISTORY_POINTS: usize = 121;

impl LazyPerformance {
    pub fn new() -> Self {
        Self {
            container: gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .vexpand(true)
                .build(),
            page: std::cell::OnceCell::new(),
            history: std::cell::RefCell::default(),
            interval_ms: std::cell::Cell::new(1000),
        }
    }

    /// Records one sample's chart values (always, even before the page exists).
    pub fn record(&self, s: &Sample) {
        let point = PerformancePage::history_point(s);
        {
            let mut h = self.history.borrow_mut();
            h.push_back(point);
            while h.len() > HISTORY_POINTS {
                h.pop_front();
            }
        }
        if let Some(p) = self.page.get() {
            p.push_point(&point);
        }
    }

    pub fn set_interval(&self, ms: u32) {
        self.interval_ms.set(ms);
        if let Some(p) = self.page.get() {
            p.set_interval(ms);
        }
    }

    /// The page, built on first use.
    pub fn page(&self) -> &PerformancePage {
        self.page.get_or_init(|| {
            let p = PerformancePage::new();
            p.set_interval(self.interval_ms.get());
            for point in self.history.borrow().iter() {
                p.push_point(point);
            }
            self.container.append(&p.root);
            p
        })
    }
}
