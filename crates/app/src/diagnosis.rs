//! Diagnosis view: "Why is my PC slow?" (SRS FR-020..FR-023).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use mimamori_core::protocol::{Culprit, Finding, FindingKind, Sample, Severity};

use crate::format;

pub type CulpritAction = Rc<dyn Fn(&Culprit)>;

#[derive(Debug)]
struct FindingRow {
    row: adw::ActionRow,
}

pub struct DiagnosisPage {
    pub root: gtk::ScrolledWindow,
    icon: gtk::Image,
    title: gtk::Label,
    description: gtk::Label,
    findings_group: adw::PreferencesGroup,
    top_group: adw::PreferencesGroup,
    rows: RefCell<Vec<FindingRow>>,
    top_rows: RefCell<Vec<adw::ActionRow>>,
    signature: RefCell<String>,
    on_show: CulpritAction,
    on_end: CulpritAction,
}

impl std::fmt::Debug for DiagnosisPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiagnosisPage").finish_non_exhaustive()
    }
}

fn title_of(f: &Finding) -> String {
    match f.kind {
        FindingKind::CpuSaturation => gettext("The processor is overloaded"),
        FindingKind::MemoryPressure => gettext("Memory is running low"),
        FindingKind::SwapThrashing => gettext("The system is swapping heavily"),
        FindingKind::IoStall => gettext("Programs are waiting for the disk"),
    }
}

fn explanation_of(f: &Finding) -> String {
    let e = &f.evidence;
    let pct = |v: Option<f32>| format::percent(f64::from(v.unwrap_or(0.0)));
    let secs = e.window_secs.to_string();
    let mut text = match f.kind {
        FindingKind::CpuSaturation => gettext(
            "The CPU has been more than 90% busy for {secs} seconds; programs waited for it {psi} of the time.",
        )
        .replace("{secs}", &secs)
        .replace("{psi}", &pct(e.psi_some)),
        FindingKind::MemoryPressure => gettext(
            "Only {avail} of memory is available, and programs spent {psi} of the last 10 seconds waiting for memory.",
        )
        .replace("{avail}", &pct(e.mem_available_percent))
        .replace("{psi}", &pct(e.psi_some)),
        FindingKind::SwapThrashing => gettext(
            "About {rate} pages per second are being read back from swap, which is much slower than memory.",
        )
        .replace("{rate}", &format!("{:.0}", e.swap_in_pps.unwrap_or(0.0))),
        FindingKind::IoStall => gettext(
            "All programs were stalled waiting for disk input/output {psi} of the last 10 seconds.",
        )
        .replace("{psi}", &pct(e.psi_full)),
    };
    if let Some(c) = &f.culprit {
        text.push(' ');
        text.push_str(
            &gettext("{name} is responsible for {share} of it.")
                .replace("{name}", &c.name)
                .replace("{share}", &format::percent(f64::from(c.share_percent))),
        );
    }
    text
}

fn signature(findings: &[Finding]) -> String {
    findings
        .iter()
        .map(|f| {
            format!(
                "{:?}/{:?}/{}",
                f.kind,
                f.severity,
                f.culprit.as_ref().map_or("", |c| c.name.as_str())
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

impl DiagnosisPage {
    pub fn new(on_show: CulpritAction, on_end: CulpritAction) -> Self {
        let icon = gtk::Image::builder().pixel_size(64).build();
        let title = gtk::Label::builder()
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        title.add_css_class("title-1");
        let description = gtk::Label::builder()
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        description.add_css_class("body");
        let head = gtk::Box::new(gtk::Orientation::Vertical, 12);
        head.set_margin_top(24);
        head.set_margin_bottom(12);
        head.append(&icon);
        head.append(&title);
        head.append(&description);

        let findings_group = adw::PreferencesGroup::builder()
            .title(gettext("Findings"))
            .build();
        let top_group = adw::PreferencesGroup::builder()
            .title(gettext("Heaviest Apps Right Now"))
            .build();

        let content = gtk::Box::new(gtk::Orientation::Vertical, 24);
        content.set_margin_start(12);
        content.set_margin_end(12);
        content.set_margin_bottom(24);
        content.append(&head);
        content.append(&findings_group);
        content.append(&top_group);
        let clamp = adw::Clamp::builder()
            .maximum_size(720)
            .child(&content)
            .build();
        let root = gtk::ScrolledWindow::builder()
            .child(&clamp)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();

        let page = Self {
            root,
            icon,
            title,
            description,
            findings_group,
            top_group,
            rows: RefCell::default(),
            top_rows: RefCell::default(),
            signature: RefCell::new("-".into()),
            on_show,
            on_end,
        };
        page.title.set_label(&gettext("Checking…"));
        page
    }

    fn rebuild(&self, findings: &[Finding]) {
        for r in self.rows.borrow_mut().drain(..) {
            self.findings_group.remove(&r.row);
        }
        self.findings_group.set_visible(!findings.is_empty());
        for f in findings {
            let row = adw::ActionRow::builder().title(title_of(f)).build();
            row.set_subtitle_lines(0);
            let icon = gtk::Image::from_icon_name(match f.severity {
                Severity::Critical => "dialog-error-symbolic",
                Severity::Warning => "dialog-warning-symbolic",
            });
            icon.add_css_class(match f.severity {
                Severity::Critical => "error",
                Severity::Warning => "warning",
            });
            icon.set_tooltip_text(Some(&match f.severity {
                Severity::Critical => gettext("Severe"),
                Severity::Warning => gettext("Moderate"),
            }));
            row.add_prefix(&icon);
            if let Some(c) = &f.culprit {
                let show = gtk::Button::builder()
                    .label(gettext("Show"))
                    .valign(gtk::Align::Center)
                    .build();
                let end = gtk::Button::builder()
                    .label(gettext("End Task"))
                    .valign(gtk::Align::Center)
                    .build();
                end.add_css_class("destructive-action");
                let (c1, c2) = (c.clone(), c.clone());
                let (s, e) = (self.on_show.clone(), self.on_end.clone());
                show.connect_clicked(move |_| s(&c1));
                end.connect_clicked(move |_| e(&c2));
                row.add_suffix(&show);
                row.add_suffix(&end);
            }
            self.findings_group.add(&row);
            self.rows.borrow_mut().push(FindingRow { row });
        }
    }

    pub fn update(&self, s: &Sample) {
        let sig = signature(&s.findings);
        if *self.signature.borrow() != sig {
            self.rebuild(&s.findings);
            self.signature.replace(sig);
        }
        for (r, f) in self.rows.borrow().iter().zip(&s.findings) {
            r.row.set_subtitle(&explanation_of(f));
        }

        if s.findings.is_empty() {
            self.icon.set_icon_name(Some("emblem-ok-symbolic"));
            self.icon.remove_css_class("warning");
            self.icon.add_css_class("success");
            self.title.set_label(&gettext("No Slowdown Detected"));
            self.description.set_label(&gettext(
                "The processor, memory and disk all have room to spare.",
            ));
        } else {
            self.icon.set_icon_name(Some("dialog-warning-symbolic"));
            self.icon.remove_css_class("success");
            self.icon.add_css_class("warning");
            self.title
                .set_label(&gettext("Your Computer Is Slowed Down"));
            let culprit = s.findings.iter().find_map(|f| f.culprit.as_ref());
            self.description.set_label(&match culprit {
                Some(c) => gettext("{name} is the main cause. See the findings below.")
                    .replace("{name}", &c.name),
                None => gettext("See the findings below."),
            });
        }
        if s.system.pressure_cpu.is_none() {
            self.description.set_label(&format!(
                "{}\n{}",
                self.description.label(),
                gettext("Pressure information (PSI) is not available, so diagnosis is limited.")
            ));
        }

        // Heaviest displayable apps by CPU.
        let logical = f64::from(s.system.logical_cpus.max(1));
        let mut apps: Vec<_> = s.apps.iter().filter(|a| a.displayable).collect();
        apps.sort_by(|a, b| b.cpu_core_percent.total_cmp(&a.cpu_core_percent));
        apps.truncate(3);
        let mut top = self.top_rows.borrow_mut();
        while top.len() > apps.len() {
            if let Some(r) = top.pop() {
                self.top_group.remove(&r);
            }
        }
        while top.len() < apps.len() {
            let r = adw::ActionRow::new();
            self.top_group.add(&r);
            top.push(r);
        }
        for (row, a) in top.iter().zip(&apps) {
            row.set_title(&a.name);
            row.set_subtitle(
                &gettext("CPU {cpu} · Memory {mem}")
                    .replace(
                        "{cpu}",
                        &format::percent(f64::from(a.cpu_core_percent) / logical),
                    )
                    .replace("{mem}", &format::bytes(a.mem_bytes)),
            );
        }
        self.top_group.set_visible(!apps.is_empty());
    }
}
