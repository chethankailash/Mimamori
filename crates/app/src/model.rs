//! List model: one [`TaskRow`] `GObject` per app and per process, updated in place on every
//! sample so lists, sorting and selection stay stable (SRS FR-042, NFR-006).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gettextrs::gettext;
use gtk::glib::subclass::prelude::*;
use gtk::prelude::*;
use gtk::{gio, glib};
use mimamori_core::process::{ProcessKey, ProcessState};
use mimamori_core::protocol::{AppSample, AppStatus, ProcessSample, Protection, Sample};

use crate::format;

/// What a row represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RowKind {
    #[default]
    Process,
    App,
    /// The "Background processes" section header in the Apps view.
    Group,
}

/// Non-property data attached to a row.
#[derive(Debug, Default, Clone)]
pub struct RowData {
    pub kind: RowKind,
    /// Plain name for messages (the visible name of an app includes its process count).
    pub label: String,
    pub key: Option<ProcessKey>,
    pub app_id: Option<String>,
    pub members: Vec<ProcessKey>,
    pub protection: Protection,
    pub app_status: AppStatus,
    pub state: Option<ProcessState>,
    pub uid: u32,
    /// Lower-cased text used by search.
    pub search: String,
    /// Lower-cased name of the parent row (Apps view children).
    pub parent_search: String,
}

impl RowData {
    pub fn targets(&self) -> Vec<ProcessKey> {
        match self.kind {
            RowKind::Process => self.key.into_iter().collect(),
            RowKind::App => self.members.clone(),
            RowKind::Group => Vec::new(),
        }
    }

    pub fn is_suspended(&self) -> bool {
        match self.kind {
            RowKind::App => self.app_status == AppStatus::Suspended,
            RowKind::Process => self.state == Some(ProcessState::Stopped),
            RowKind::Group => false,
        }
    }
}

mod imp {
    use super::{Cell, RefCell, RowData, gio, glib};
    use gtk::glib::subclass::prelude::*;
    use gtk::prelude::*;

    #[derive(glib::Properties, Default)]
    #[properties(wrapper_type = super::TaskRow)]
    #[allow(missing_debug_implementations)] // GObject implementation struct
    pub struct TaskRow {
        /// 0 = not responding app, 1 = normal, 2 = background group (Apps view ordering).
        #[property(get, set)]
        pub sort_group: Cell<u32>,
        #[property(get, set)]
        pub name: RefCell<String>,
        #[property(get, set, nullable)]
        pub gicon: RefCell<Option<gio::Icon>>,
        #[property(get, set)]
        pub pid: Cell<u32>,
        #[property(get, set)]
        pub pid_text: RefCell<String>,
        #[property(get, set)]
        pub user: RefCell<String>,
        #[property(get, set)]
        pub status_text: RefCell<String>,
        /// Shows a warning icon next to the status (not color alone, SRS NFR-042).
        #[property(get, set)]
        pub attention: Cell<bool>,
        #[property(get, set)]
        pub cpu: Cell<f64>,
        #[property(get, set)]
        pub cpu_text: RefCell<String>,
        /// CPU use as a fraction of the column's full scale (inline bar).
        #[property(get, set)]
        pub cpu_frac: Cell<f64>,
        /// Memory as a fraction of total system memory (inline bar).
        #[property(get, set)]
        pub mem_frac: Cell<f64>,
        #[property(get, set)]
        pub mem: Cell<u64>,
        #[property(get, set)]
        pub mem_text: RefCell<String>,
        #[property(get, set)]
        pub disk: Cell<f64>,
        #[property(get, set)]
        pub disk_text: RefCell<String>,
        #[property(get, set)]
        pub command: RefCell<String>,

        pub data: RefCell<RowData>,
        pub children: RefCell<Option<gio::ListStore>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TaskRow {
        const NAME: &'static str = "MimamoriTaskRow";
        type Type = super::TaskRow;
    }

    #[glib::derived_properties]
    impl ObjectImpl for TaskRow {}
}

glib::wrapper! {
    pub struct TaskRow(ObjectSubclass<imp::TaskRow>);
}

impl Default for TaskRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// Full-scale values for the inline usage bars.
#[derive(Debug, Clone, Copy)]
pub struct Scale {
    pub cpu_max: f64,
    pub mem_total: u64,
}

/// Sets a property only when its value changes, so unchanged cells are not redrawn.
macro_rules! set_if_changed {
    ($row:expr, $get:ident, $set:ident, $val:expr) => {{
        let v = $val;
        if $row.$get() != v {
            $row.$set(v);
        }
    }};
}

/// Which sortable properties changed during the current `Store::apply`, so lists re-sort only
/// when their sort key moved (a re-sort rebinds every visible row).
pub mod changed {
    use std::cell::Cell;

    pub const NAME: u32 = 1;
    pub const CPU: u32 = 1 << 1;
    pub const MEM: u32 = 1 << 2;
    pub const DISK: u32 = 1 << 3;
    pub const STATUS: u32 = 1 << 4;
    pub const USER: u32 = 1 << 5;
    pub const COMMAND: u32 = 1 << 6;
    pub const GROUP: u32 = 1 << 7;
    pub const PID: u32 = 1 << 8;

    thread_local! {
        static BITS: Cell<u32> = const { Cell::new(0) };
    }

    pub fn mark(bit: u32) {
        BITS.with(|b| b.set(b.get() | bit));
    }

    pub fn take() -> u32 {
        BITS.with(|b| b.replace(0))
    }

    /// The change bit for a sortable property name.
    pub fn for_property(name: &str) -> u32 {
        match name {
            "name" => NAME,
            "cpu" => CPU,
            "mem" => MEM,
            "disk" => DISK,
            "status-text" => STATUS,
            "user" => USER,
            "command" => COMMAND,
            "sort-group" => GROUP,
            "pid" => PID,
            _ => u32::MAX,
        }
    }
}

/// Sets a `String` property only when it differs, comparing without cloning.
macro_rules! set_str_if_changed {
    ($row:expr, $field:ident, $set:ident, $val:expr, $bit:expr) => {{
        let differs = *$row.imp().$field.borrow() != *$val;
        if differs {
            $row.$set($val.to_owned());
            changed::mark($bit);
        }
    }};
}

impl TaskRow {
    fn new(kind: RowKind) -> Self {
        let row = Self::default();
        row.imp().data.borrow_mut().kind = kind;
        if kind != RowKind::Process {
            row.imp()
                .children
                .replace(Some(gio::ListStore::new::<TaskRow>()));
        }
        row.set_sort_group(1);
        row
    }

    pub fn data(&self) -> std::cell::Ref<'_, RowData> {
        self.imp().data.borrow()
    }

    pub fn children(&self) -> Option<gio::ListStore> {
        self.imp().children.borrow().clone()
    }

    /// Updates the numeric columns. Text is formatted only when a value actually changed, which
    /// is rare for the many idle processes.
    fn set_numbers(&self, cpu: f64, mem: u64, disk: Option<f64>, scale: Scale) {
        let imp = self.imp();
        let cpu = (cpu * 10.0).round() / 10.0;
        if imp.cpu.get() != cpu || imp.cpu_text.borrow().is_empty() {
            changed::mark(changed::CPU);
            self.set_cpu(cpu);
            self.set_cpu_text(format::percent(cpu));
            self.set_cpu_frac((cpu / scale.cpu_max).clamp(0.0, 1.0));
        }
        if imp.mem.get() != mem || imp.mem_text.borrow().is_empty() {
            changed::mark(changed::MEM);
            self.set_mem(mem);
            self.set_mem_text(format::bytes(mem));
            if scale.mem_total > 0 {
                self.set_mem_frac((mem as f64 / scale.mem_total as f64).clamp(0.0, 1.0));
            }
        }
        let d = disk.map(f64::round);
        let known_changed = disk.is_none() != (*imp.disk_text.borrow() == "—");
        if imp.disk.get() != d.unwrap_or(0.0) || known_changed || imp.disk_text.borrow().is_empty()
        {
            changed::mark(changed::DISK);
            self.set_disk(d.unwrap_or(0.0));
            self.set_disk_text(format::rate(d));
        }
    }

    fn update_process(&self, p: &ProcessSample, cpu: f64, scale: Scale) {
        let imp = self.imp();
        let name_changed = *imp.name.borrow() != p.name;
        let cmd_changed = *imp.command.borrow() != p.cmdline;
        set_str_if_changed!(self, name, set_name, p.name.as_str(), changed::NAME);
        if imp.pid.get() != p.key.pid || imp.pid_text.borrow().is_empty() {
            self.set_pid(p.key.pid);
            self.set_pid_text(p.key.pid.to_string());
            changed::mark(changed::PID);
        }
        set_str_if_changed!(self, user, set_user, p.user.as_str(), changed::USER);
        set_str_if_changed!(
            self,
            command,
            set_command,
            p.cmdline.as_str(),
            changed::COMMAND
        );
        let state_changed = imp.data.borrow().state != Some(p.state);
        if state_changed {
            // gettext is only consulted when the state actually changes.
            self.set_status_text(format::process_state(p.state));
            changed::mark(changed::STATUS);
        }
        self.set_numbers(cpu, p.mem_bytes, p.disk_bps, scale);
        let mut d = imp.data.borrow_mut();
        d.key = Some(p.key);
        if name_changed || d.label.is_empty() {
            d.label.clone_from(&p.name);
        }
        d.protection = p.protection;
        d.state = Some(p.state);
        d.uid = p.uid;
        if name_changed || cmd_changed || d.search.is_empty() {
            d.search = format!(
                "{} {} {} {}",
                p.name.to_lowercase(),
                p.key.pid,
                p.user.to_lowercase(),
                p.cmdline.to_lowercase()
            );
        }
    }

    fn update_app(&self, a: &AppSample, cpu: f64, scale: Scale) {
        let label = format!("{} ({})", a.name, a.members.len());
        set_str_if_changed!(self, name, set_name, label.as_str(), changed::NAME);
        if self.gicon().is_none() {
            let icon = a
                .icon
                .as_deref()
                .and_then(|s| gio::Icon::for_string(s).ok())
                .unwrap_or_else(|| gio::ThemedIcon::new("application-x-executable").upcast());
            self.set_gicon(Some(icon));
        }
        if self.imp().data.borrow().app_status != a.status
            || self.imp().status_text.borrow().is_empty()
        {
            self.set_status_text(format::app_status(a.status));
            changed::mark(changed::STATUS);
        }
        set_if_changed!(
            self,
            attention,
            set_attention,
            a.status == AppStatus::NotResponding
        );
        let group = u32::from(a.status != AppStatus::NotResponding);
        if self.sort_group() != group {
            self.set_sort_group(group);
            changed::mark(changed::GROUP);
        }
        self.set_numbers(cpu, a.mem_bytes, a.disk_bps, scale);
        let mut d = self.imp().data.borrow_mut();
        d.app_id = Some(a.id.clone());
        if d.label != a.name {
            d.label.clone_from(&a.name);
            d.search = a.name.to_lowercase();
        }
        d.members.clone_from(&a.members);
        d.app_status = a.status;
    }

    fn set_parent_search(&self, s: &str) {
        let mut d = self.imp().data.borrow_mut();
        if d.parent_search != s {
            s.clone_into(&mut d.parent_search);
        }
    }
}

/// Replaces the contents of `store` with `desired`, keeping existing items in place.
fn sync(store: &gio::ListStore, desired: &[TaskRow]) {
    let want: HashSet<usize> = desired.iter().map(|r| r.as_ptr() as usize).collect();
    store.retain(|o| want.contains(&(o.as_ptr() as usize)));
    let have: HashSet<usize> = store
        .iter::<glib::Object>()
        .filter_map(Result::ok)
        .map(|o| o.as_ptr() as usize)
        .collect();
    let missing: Vec<TaskRow> = desired
        .iter()
        .filter(|r| !have.contains(&(r.as_ptr() as usize)))
        .cloned()
        .collect();
    if !missing.is_empty() {
        store.extend_from_slice(&missing);
    }
}

/// Owns every row and applies samples.
pub struct Store {
    /// Apps view roots: displayable apps plus the background group.
    pub apps_root: gio::ListStore,
    /// Details view: every process.
    pub processes: gio::ListStore,
    pub background: TaskRow,
    procs: RefCell<HashMap<ProcessKey, TaskRow>>,
    apps: RefCell<HashMap<String, TaskRow>>,
    pub last: RefCell<Option<Rc<Sample>>>,
    pub per_core: Cell<bool>,
    pub my_user: String,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

impl Store {
    pub fn new() -> Self {
        let background = TaskRow::new(RowKind::Group);
        background.set_sort_group(2);
        background.set_gicon(Some(
            gio::ThemedIcon::new("system-run-symbolic").upcast::<gio::Icon>(),
        ));
        let apps_root = gio::ListStore::new::<TaskRow>();
        apps_root.append(&background);
        Self {
            apps_root,
            processes: gio::ListStore::new::<TaskRow>(),
            background,
            procs: RefCell::default(),
            apps: RefCell::default(),
            last: RefCell::default(),
            per_core: Cell::new(false),
            my_user: glib::user_name().to_string_lossy().into_owned(),
        }
    }

    pub fn is_alive(&self, key: &ProcessKey) -> bool {
        self.procs.borrow().contains_key(key)
    }

    pub fn process_row(&self, key: &ProcessKey) -> Option<TaskRow> {
        self.procs.borrow().get(key).cloned()
    }

    pub fn app_row(&self, id: &str) -> Option<TaskRow> {
        self.apps.borrow().get(id).cloned()
    }

    fn scale(&self, core_percent: f32, logical: u32) -> f64 {
        let v = f64::from(core_percent);
        if self.per_core.get() {
            v
        } else {
            v / f64::from(logical.max(1))
        }
    }

    /// Applies a sample. Returns the `changed::*` bits for properties that changed.
    pub fn apply(&self, sample: &Rc<Sample>) -> u32 {
        changed::take();
        let logical = sample.system.logical_cpus;
        let scale = Scale {
            cpu_max: if self.per_core.get() {
                100.0 * f64::from(logical.max(1))
            } else {
                100.0
            },
            mem_total: sample.system.mem_total,
        };

        // Processes.
        let t_rows = std::time::Instant::now();
        let mut procs = self.procs.borrow_mut();
        let mut alive: HashSet<ProcessKey> = HashSet::with_capacity(sample.processes.len());
        let mut new_rows = Vec::new();
        for p in &sample.processes {
            alive.insert(p.key);
            let row = procs.entry(p.key).or_insert_with(|| {
                let r = TaskRow::new(RowKind::Process);
                new_rows.push(r.clone());
                r
            });
            row.update_process(p, self.scale(p.cpu_core_percent, logical), scale);
        }
        procs.retain(|k, _| alive.contains(k));
        crate::profile::add("store.rows", t_rows.elapsed());
        let t_list = std::time::Instant::now();
        let rows_by_key = &*procs;
        self.processes.retain(|o| {
            o.downcast_ref::<TaskRow>()
                .and_then(|r| r.data().key)
                .is_some_and(|k| alive.contains(&k))
        });
        if !new_rows.is_empty() {
            self.processes.extend_from_slice(&new_rows);
        }

        crate::profile::add("store.details-model", t_list.elapsed());
        // Apps.
        let t_apps = std::time::Instant::now();
        let mut apps = self.apps.borrow_mut();
        let mut seen_apps = HashSet::new();
        let mut roots: Vec<TaskRow> = Vec::new();
        let mut background: Vec<TaskRow> = Vec::new();
        for a in &sample.apps {
            seen_apps.insert(a.id.clone());
            let row = apps
                .entry(a.id.clone())
                .or_insert_with(|| TaskRow::new(RowKind::App))
                .clone();
            row.update_app(a, self.scale(a.cpu_core_percent, logical), scale);
            let parent = a.name.to_lowercase();
            let members: Vec<TaskRow> = a
                .members
                .iter()
                .filter_map(|k| rows_by_key.get(k).cloned())
                .collect();
            for m in &members {
                m.set_parent_search(&parent);
            }
            if let Some(store) = row.children() {
                sync(&store, &members);
            }
            if a.displayable {
                roots.push(row);
            } else {
                background.push(row);
            }
        }
        apps.retain(|id, _| seen_apps.contains(id));
        crate::profile::add("store.apps", t_apps.elapsed());
        let t_bg = std::time::Instant::now();

        // Loose background processes: the user's own processes that belong to no app.
        let bg_name = gettext("Background processes").to_lowercase();
        for p in sample
            .processes
            .iter()
            .filter(|p| p.app.is_none() && p.user == self.my_user)
        {
            if let Some(r) = rows_by_key.get(&p.key) {
                r.set_parent_search(&bg_name);
                background.push(r.clone());
            }
        }
        for b in &background {
            b.set_parent_search(&bg_name);
        }
        let n = u32::try_from(background.len()).unwrap_or(u32::MAX);
        let bg_label =
            gettextrs::ngettext("Background processes ({})", "Background processes ({})", n)
                .replace("{}", &n.to_string());
        if self.background.name() != bg_label {
            self.background.set_name(bg_label);
        }
        {
            let mut d = self.background.imp().data.borrow_mut();
            d.search = bg_name;
        }
        if let Some(store) = self.background.children() {
            sync(&store, &background);
        }
        let mut desired = roots;
        desired.push(self.background.clone());
        sync(&self.apps_root, &desired);

        crate::profile::add("store.background", t_bg.elapsed());
        drop(procs);
        drop(apps);
        self.last.replace(Some(sample.clone()));
        changed::take()
    }
}

/// Whether `row` (or, for apps and groups, any descendant) matches the lower-cased `needle`.
pub fn matches_deep(row: &TaskRow, needle: &str) -> bool {
    if row.data().search.contains(needle) {
        return true;
    }
    row.children().is_some_and(|c| {
        c.iter::<TaskRow>()
            .filter_map(Result::ok)
            .any(|child| matches_deep(&child, needle))
    })
}
