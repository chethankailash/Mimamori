//! Main window (SRS §5.1, FR-002..FR-005, FR-070..FR-073).

use std::cell::Cell;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gettextrs::{gettext, ngettext};
use gtk::{gdk, gio, glib};
use mimamori_core::protocol::{Culprit, Sample};

use crate::client::{Client, ClientEvent};
use crate::config;
use crate::diagnosis::DiagnosisPage;
use crate::format;
use crate::list_page::ListPage;
use crate::model::{RowKind, Store, TaskRow};
use crate::performance::LazyPerformance;
use crate::settings::Settings;
use crate::startup::StartupPage;
use crate::tasks;

pub struct Ui {
    pub window: adw::ApplicationWindow,
    pub client: Client,
    pub store: Store,
    pub settings: Settings,
    pub toasts: adw::ToastOverlay,
    pub stack: adw::ViewStack,
    pub apps: ListPage,
    pub details: ListPage,
    pub performance: LazyPerformance,
    pub diagnosis: DiagnosisPage,
    pub startup: Rc<StartupPage>,
    summary: gtk::Inscription,
    banner: adw::Banner,
    user_paused: Cell<bool>,
    auto_paused: Cell<bool>,
    ready_probe: Cell<bool>,
    initial_unselect: Cell<bool>,
}

impl std::fmt::Debug for Ui {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ui").finish_non_exhaustive()
    }
}

impl Ui {
    /// The row selected in the visible list view, if any.
    pub fn selected_row(&self) -> Option<TaskRow> {
        match self.stack.visible_child_name()?.as_str() {
            "apps" => self.apps.selected_row(),
            "details" => self.details.selected_row(),
            _ => None,
        }
    }

    fn current_list(&self) -> Option<&ListPage> {
        match self.stack.visible_child_name()?.as_str() {
            "apps" => Some(&self.apps),
            "details" => Some(&self.details),
            _ => None,
        }
    }

    fn update_actions(&self) {
        let row = self.selected_row();
        let actionable = row.as_ref().is_some_and(|r| {
            let d = r.data();
            d.kind != RowKind::Group && !d.targets().is_empty()
        });
        let is_process = row
            .as_ref()
            .is_some_and(|r| r.data().kind == RowKind::Process);
        for (name, on) in [
            ("end-task", actionable),
            ("force-quit", actionable),
            ("suspend", actionable),
            ("properties", is_process),
        ] {
            if let Some(a) = self
                .window
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                a.set_enabled(on);
            }
        }
        let suspended = row.as_ref().is_some_and(|r| r.data().is_suspended());
        let label = if suspended {
            gettext("_Resume")
        } else {
            gettext("_Suspend")
        };
        for b in [&self.apps.suspend_button, &self.details.suspend_button] {
            if b.label().as_deref() != Some(label.as_str()) {
                b.set_label(&label);
            }
        }
    }

    fn update_summary(&self, s: Option<&Sample>) {
        let mut text = match s {
            None => gettext("Loading…"),
            Some(s) => {
                let sys = &s.system;
                let procs = ngettext("{} process", "{} processes", sys.process_count)
                    .replace("{}", &sys.process_count.to_string());
                gettext("CPU {cpu}  ·  Memory {used} of {total}  ·  Swap {swap}  ·  {procs}")
                    .replace(
                        "{cpu}",
                        &format::percent(f64::from(sys.cpu_percent.unwrap_or(0.0))),
                    )
                    .replace("{used}", &format::bytes(sys.mem_used))
                    .replace("{total}", &format::bytes(sys.mem_total))
                    .replace("{swap}", &format::bytes(sys.swap_used))
                    .replace("{procs}", &procs)
            }
        };
        if self.user_paused.get() {
            text = format!("{text}  ·  {}", gettext("Updates paused"));
        }
        if self.summary.text().as_deref() != Some(text.as_str()) {
            self.summary.set_text(Some(&text));
            self.summary
                .update_property(&[gtk::accessible::Property::Label(&text)]);
        }
    }

    fn apply_pause(&self) {
        self.client
            .set_paused(self.user_paused.get() || self.auto_paused.get());
        let last = self.store.last.borrow().clone();
        self.update_summary(last.as_deref());
    }

    fn on_event(self: &Rc<Self>, ev: ClientEvent) {
        match ev {
            ClientEvent::Connected => {
                self.banner.set_revealed(false);
                if self.stack.visible_child_name().as_deref() == Some("startup") {
                    self.client.list_autostart();
                }
            }
            ClientEvent::Sample(s) => {
                glib::g_debug!(
                    "mimamori",
                    "sample at {} ms: {} processes, {} apps",
                    s.elapsed_ms,
                    s.processes.len(),
                    s.apps.len()
                );
                crate::profile::mark("first-sample");
                if !self.initial_unselect.replace(true) {
                    // Initial keyboard focus selects a row; start with nothing selected.
                    let weak = Rc::downgrade(self);
                    glib::idle_add_local_once(move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.apps.clear_selection();
                            ui.update_actions();
                        }
                    });
                }
                self.banner.set_revealed(false);
                let changed = crate::profile::time("store", || self.store.apply(&s));
                // Re-sort only the list on screen, and only if its sort key changed; a hidden
                // list is re-sorted when shown.
                crate::profile::time("lists", || {
                    if let Some(list) = self.current_list() {
                        list.refresh(changed);
                    }
                });
                crate::profile::time("perf", || {
                    self.performance.record(&s);
                    if self.stack.visible_child_name().as_deref() == Some("performance") {
                        self.performance.page().update(&s);
                    }
                });
                if self.stack.visible_child_name().as_deref() == Some("diagnosis") {
                    crate::profile::time("diag", || self.diagnosis.update(&s));
                }
                crate::profile::time("chrome", || {
                    self.update_summary(Some(&s));
                    self.update_actions();
                });
                crate::profile::sample_done();
                if crate::profile::enabled() && !self.ready_probe.replace(true) {
                    // "ready": the first data has been painted.
                    if let Some(clock) = self.window.frame_clock() {
                        clock.connect_after_paint(|_| crate::profile::mark("ready"));
                    }
                }
            }
            ClientEvent::Autostart(list) => self.startup.update(&list),
            ClientEvent::Error(msg) => self.toasts.add_toast(adw::Toast::new(&msg)),
            ClientEvent::Disconnected { message, retrying } => {
                let title = if retrying {
                    gettext("Monitoring stopped ({}). Restarting…").replace("{}", &message)
                } else {
                    gettext("Monitoring is not available: {}").replace("{}", &message)
                };
                self.banner.set_title(&title);
                let retry = gettext("_Retry");
                self.banner
                    .set_button_label(if retrying { None } else { Some(retry.as_str()) });
                self.banner.set_revealed(true);
            }
        }
    }

    fn show_culprit(&self, c: &Culprit) {
        let (page, row) = match &c.app_id {
            Some(id) => ("apps", self.store.app_row(id)),
            None => (
                "details",
                c.members.first().and_then(|k| self.store.process_row(k)),
            ),
        };
        let Some(row) = row else {
            self.toasts
                .add_toast(adw::Toast::new(&gettext("It has already exited.")));
            return;
        };
        self.stack.set_visible_child_name(page);
        let list = if page == "apps" {
            &self.apps
        } else {
            &self.details
        };
        if !list.select_row(&row) && page == "apps" {
            // Background apps sit inside the collapsed group: fall back to Details.
            self.stack.set_visible_child_name("details");
            if let Some(k) = c.members.first().and_then(|k| self.store.process_row(k)) {
                self.details.select_row(&k);
            }
        }
    }

    fn end_culprit(self: &Rc<Self>, c: &Culprit) {
        let row = match &c.app_id {
            Some(id) => self.store.app_row(id),
            None => c.members.first().and_then(|k| self.store.process_row(k)),
        };
        if let Some(row) = row {
            tasks::end_task(self, &row);
        }
    }
}

/// The summary line. An `Inscription`, not a `Label`: its size does not depend on its text,
/// so updating it every second does not re-layout the whole window.
fn header_summary() -> gtk::Inscription {
    let l = gtk::Inscription::builder()
        .xalign(0.0)
        .text_overflow(gtk::InscriptionOverflow::EllipsizeEnd)
        .nat_chars(80)
        .min_lines(1)
        .margin_start(12)
        .margin_end(12)
        .margin_top(4)
        .margin_bottom(6)
        .build();
    l.add_css_class("numeric");
    l.add_css_class("dim-label");
    l.set_accessible_role(gtk::AccessibleRole::Status);
    l
}

fn menu() -> gio::Menu {
    let interval = gio::Menu::new();
    for (label, ms) in [
        (gettext("Every Half Second"), "500"),
        (gettext("Every Second"), "1000"),
        (gettext("Every 2 Seconds"), "2000"),
        (gettext("Every 5 Seconds"), "5000"),
    ] {
        let item = gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(Some("win.interval"), Some(&ms.to_variant()));
        interval.append_item(&item);
    }
    let opts = gio::Menu::new();
    opts.append(Some(&gettext("_Pause Updates")), Some("win.pause"));
    opts.append(
        Some(&gettext("Per-_Core CPU Percentages")),
        Some("win.per-core"),
    );
    opts.append(
        Some(&gettext("Show Processes From _All Users")),
        Some("win.all-users"),
    );
    let about = gio::Menu::new();
    about.append(Some(&gettext("Color _Theme…")), Some("win.select-theme"));
    about.append(Some(&gettext("_Keyboard Shortcuts")), Some("win.shortcuts"));
    about.append(Some(&gettext("_About Mimamori")), Some("app.about"));

    let m = gio::Menu::new();
    m.append_submenu(Some(&gettext("_Update Speed")), &interval);
    m.append_section(None, &opts);
    m.append_section(None, &about);
    m
}

const SHORTCUTS_UI: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<interface>
  <object class="GtkShortcutsWindow" id="shortcuts">
    <property name="modal">True</property>
    <child>
      <object class="GtkShortcutsSection">
        <property name="section-name">shortcuts</property>
        <child>
          <object class="GtkShortcutsGroup">
            <property name="title" translatable="yes">Tasks</property>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">End task</property><property name="accelerator">Delete</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">Force quit</property><property name="accelerator">&lt;Shift&gt;Delete</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">Properties</property><property name="accelerator">&lt;Alt&gt;Return</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">Search</property><property name="accelerator">&lt;Ctrl&gt;f</property></object></child>
          </object>
        </child>
        <child>
          <object class="GtkShortcutsGroup">
            <property name="title" translatable="yes">Views</property>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">Apps</property><property name="accelerator">&lt;Ctrl&gt;1</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">Performance</property><property name="accelerator">&lt;Ctrl&gt;2</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">Diagnosis</property><property name="accelerator">&lt;Ctrl&gt;3</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">Details</property><property name="accelerator">&lt;Ctrl&gt;4</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">Startup</property><property name="accelerator">&lt;Ctrl&gt;5</property></object></child>
          </object>
        </child>
        <child>
          <object class="GtkShortcutsGroup">
            <property name="title" translatable="yes">General</property>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">Color theme</property><property name="accelerator">&lt;Ctrl&gt;t</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">Keyboard shortcuts</property><property name="accelerator">&lt;Ctrl&gt;question</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">Close window</property><property name="accelerator">&lt;Ctrl&gt;w</property></object></child>
            <child><object class="GtkShortcutsShortcut"><property name="title" translatable="yes">Quit</property><property name="accelerator">&lt;Ctrl&gt;q</property></object></child>
          </object>
        </child>
      </object>
    </child>
  </object>
</interface>"#;

fn add_actions(ui: &Rc<Ui>) {
    let win = &ui.window;
    let weak = Rc::downgrade(ui);
    let with_ui = move |f: fn(&Rc<Ui>)| {
        let weak = weak.clone();
        move |_: &adw::ApplicationWindow, _: &gio::SimpleAction, _: Option<&glib::Variant>| {
            if let Some(ui) = weak.upgrade() {
                f(&ui);
            }
        }
    };

    let view = gio::ActionEntry::builder("view")
        .parameter_type(Some(glib::VariantTy::STRING))
        .activate({
            let weak = Rc::downgrade(ui);
            move |_: &adw::ApplicationWindow, _, p| {
                if let (Some(ui), Some(name)) = (weak.upgrade(), p.and_then(glib::Variant::str)) {
                    ui.stack.set_visible_child_name(name);
                }
            }
        })
        .build();
    let search = gio::ActionEntry::builder("search")
        .activate(with_ui(|ui| {
            if let Some(l) = ui.current_list() {
                l.toggle_search();
            }
        }))
        .build();
    let end = gio::ActionEntry::builder("end-task")
        .activate(with_ui(|ui| {
            if let Some(r) = ui.selected_row() {
                tasks::end_task(ui, &r);
            }
        }))
        .build();
    let force = gio::ActionEntry::builder("force-quit")
        .activate(with_ui(|ui| {
            if let Some(r) = ui.selected_row() {
                tasks::force_quit(ui, &r);
            }
        }))
        .build();
    let suspend = gio::ActionEntry::builder("suspend")
        .activate(with_ui(|ui| {
            if let Some(r) = ui.selected_row() {
                tasks::toggle_suspend(ui, &r);
            }
        }))
        .build();
    let props = gio::ActionEntry::builder("properties")
        .activate(with_ui(|ui| {
            if let Some(r) = ui.selected_row() {
                tasks::properties(ui, &r);
            }
        }))
        .build();
    let select_theme = gio::ActionEntry::builder("select-theme")
        .activate(with_ui(|ui| {
            let weak = Rc::downgrade(ui);
            crate::theme_picker::show(&ui.window, &ui.settings.color_theme(), move |id| {
                if let Some(ui) = weak.upgrade() {
                    ui.settings.set_color_theme(id);
                }
            });
        }))
        .build();
    let shortcuts = gio::ActionEntry::builder("shortcuts")
        .activate(with_ui(|ui| {
            let b = gtk::Builder::from_string(SHORTCUTS_UI);
            if let Some(w) = b.object::<gtk::ShortcutsWindow>("shortcuts") {
                w.set_transient_for(Some(&ui.window));
                w.present();
            }
        }))
        .build();

    let pause = gio::ActionEntry::builder("pause")
        .state(false.to_variant())
        .activate({
            let weak = Rc::downgrade(ui);
            move |_: &adw::ApplicationWindow, a: &gio::SimpleAction, _| {
                let v = !a.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
                a.set_state(&v.to_variant());
                if let Some(ui) = weak.upgrade() {
                    ui.user_paused.set(v);
                    ui.apply_pause();
                }
            }
        })
        .build();
    let per_core = gio::ActionEntry::builder("per-core")
        .state(ui.settings.per_core().to_variant())
        .activate({
            let weak = Rc::downgrade(ui);
            move |_: &adw::ApplicationWindow, a: &gio::SimpleAction, _| {
                let v = !a.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
                a.set_state(&v.to_variant());
                if let Some(ui) = weak.upgrade() {
                    ui.settings.set_per_core(v);
                    ui.store.per_core.set(v);
                }
            }
        })
        .build();
    let all_users = gio::ActionEntry::builder("all-users")
        .state(ui.settings.all_users().to_variant())
        .activate({
            let weak = Rc::downgrade(ui);
            move |_: &adw::ApplicationWindow, a: &gio::SimpleAction, _| {
                let v = !a.state().and_then(|s| s.get::<bool>()).unwrap_or(false);
                a.set_state(&v.to_variant());
                if let Some(ui) = weak.upgrade() {
                    ui.settings.set_all_users(v);
                    ui.details.set_all_users(v);
                }
            }
        })
        .build();
    let interval = gio::ActionEntry::builder("interval")
        .parameter_type(Some(glib::VariantTy::STRING))
        .state(ui.settings.interval_ms().to_string().to_variant())
        .activate({
            let weak = Rc::downgrade(ui);
            move |_: &adw::ApplicationWindow, a: &gio::SimpleAction, p: Option<&glib::Variant>| {
                let Some(ms) = p
                    .and_then(glib::Variant::str)
                    .and_then(|s| s.parse::<u32>().ok())
                else {
                    return;
                };
                a.set_state(&ms.to_string().to_variant());
                if let Some(ui) = weak.upgrade() {
                    ui.settings.set_interval_ms(ms);
                    ui.client.set_interval(ms);
                    ui.performance.set_interval(ms);
                }
            }
        })
        .build();

    win.add_action_entries([
        view,
        search,
        end,
        force,
        suspend,
        props,
        select_theme,
        shortcuts,
        pause,
        per_core,
        all_users,
        interval,
    ]);
}

/// Pauses sampling while the window is minimized or hidden (SRS FR-005).
fn watch_visibility(ui: &Rc<Ui>) {
    let weak = Rc::downgrade(ui);
    ui.window.connect_realize(move |w| {
        let Some(toplevel) = w.surface().and_downcast::<gdk::Toplevel>() else {
            return;
        };
        let weak = weak.clone();
        let check = move |t: &gdk::Toplevel| {
            let st = t.state();
            glib::g_debug!("mimamori", "window state: {st:?}");
            let hidden = st.contains(gdk::ToplevelState::MINIMIZED)
                || st.contains(gdk::ToplevelState::SUSPENDED);
            if let Some(ui) = weak.upgrade()
                && ui.auto_paused.replace(hidden) != hidden
            {
                ui.apply_pause();
            }
        };
        // Check now (the window may start hidden, for example on a locked screen), then on
        // every change.
        check(&toplevel);
        toplevel.connect_state_notify(check);
    });
}

pub fn build(app: &adw::Application) -> adw::ApplicationWindow {
    let settings = Settings::load();
    let (w, h, maximized) = settings.window_size();
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(config::APP_NAME)
        .default_width(w)
        .default_height(h)
        .maximized(maximized)
        .width_request(360)
        .height_request(294)
        .build();

    crate::theme::apply(&settings.color_theme());
    let store = Store::new();
    store.per_core.set(settings.per_core());

    let ui = Rc::new_cyclic(|weak: &Weak<Ui>| {
        let client = {
            let weak = weak.clone();
            Client::new(move |ev| {
                if let Some(ui) = weak.upgrade() {
                    ui.on_event(ev);
                }
            })
        };
        let show: crate::diagnosis::CulpritAction = {
            let weak = weak.clone();
            Rc::new(move |c| {
                if let Some(ui) = weak.upgrade() {
                    ui.show_culprit(c);
                }
            })
        };
        let end: crate::diagnosis::CulpritAction = {
            let weak = weak.clone();
            Rc::new(move |c| {
                if let Some(ui) = weak.upgrade() {
                    ui.end_culprit(c);
                }
            })
        };
        let startup = {
            let weak = weak.clone();
            StartupPage::new(move |file, enabled| {
                if let Some(ui) = weak.upgrade() {
                    ui.client.set_autostart(file, enabled);
                }
            })
        };
        let apps = ListPage::apps(&store);
        let details = ListPage::details(&store, settings.all_users());
        let banner = adw::Banner::new("");
        Ui {
            window: window.clone(),
            client,
            store,
            settings,
            toasts: adw::ToastOverlay::new(),
            stack: adw::ViewStack::new(),
            apps,
            details,
            performance: LazyPerformance::new(),
            diagnosis: DiagnosisPage::new(show, end),
            startup,
            summary: header_summary(),
            banner,
            user_paused: Cell::new(false),
            auto_paused: Cell::new(false),
            ready_probe: Cell::new(false),
            initial_unselect: Cell::new(false),
        }
    });

    // Views, in Windows Task Manager order (SRS FR-002).
    let stack = &ui.stack;
    stack.add_titled_with_icon(
        &ui.apps.root,
        Some("apps"),
        &gettext("Apps"),
        "view-grid-symbolic",
    );
    stack.add_titled_with_icon(
        &ui.performance.container,
        Some("performance"),
        &gettext("Performance"),
        "power-profile-performance-symbolic",
    );
    stack.add_titled_with_icon(
        &ui.diagnosis.root,
        Some("diagnosis"),
        &gettext("Diagnosis"),
        "dialog-information-symbolic",
    );
    stack.add_titled_with_icon(
        &ui.details.root,
        Some("details"),
        &gettext("Details"),
        "view-list-symbolic",
    );
    stack.add_titled_with_icon(
        &ui.startup.root,
        Some("startup"),
        &gettext("Startup"),
        "system-run-symbolic",
    );

    let switcher = adw::ViewSwitcher::builder()
        .stack(stack)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .build();
    let header = adw::HeaderBar::builder().title_widget(&switcher).build();
    let menu_button = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&menu())
        .primary(true)
        .tooltip_text(gettext("Main Menu"))
        .build();
    header.pack_end(&menu_button);
    let search_button = gtk::Button::builder()
        .icon_name("system-search-symbolic")
        .action_name("win.search")
        .tooltip_text(gettext("Search (Ctrl+F)"))
        .build();
    header.pack_start(&search_button);

    let switcher_bar = adw::ViewSwitcherBar::builder().stack(stack).build();
    ui.banner.connect_button_clicked({
        let weak = Rc::downgrade(&ui);
        move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.client.retry();
            }
        }
    });

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.add_top_bar(&ui.summary);
    toolbar.add_top_bar(&ui.banner);
    toolbar.add_bottom_bar(&switcher_bar);
    ui.toasts.set_child(Some(stack));
    toolbar.set_content(Some(&ui.toasts));
    window.set_content(Some(&toolbar));

    // Narrow windows: tabs move to the bottom bar (SRS FR-073).
    let bp = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        720.0,
        adw::LengthUnit::Sp,
    ));
    bp.add_setter(&switcher_bar, "reveal", Some(&true.to_value()));
    bp.add_setter(
        &header,
        "title-widget",
        Some(&None::<gtk::Widget>.to_value()),
    );
    window.add_breakpoint(bp);

    crate::profile::install(&window);
    add_actions(&ui);
    watch_visibility(&ui);

    for list in [&ui.apps, &ui.details] {
        let weak = Rc::downgrade(&ui);
        list.connect_selection_changed(move || {
            if let Some(ui) = weak.upgrade() {
                ui.update_actions();
            }
        });
        let weak = Rc::downgrade(&ui);
        list.connect_activate(move || {
            if let Some(ui) = weak.upgrade()
                && let Some(r) = ui.selected_row()
                && r.data().kind == RowKind::Process
            {
                tasks::properties(&ui, &r);
            }
        });
    }
    stack.connect_visible_child_name_notify({
        let weak = Rc::downgrade(&ui);
        move |s| {
            if let Some(ui) = weak.upgrade() {
                if s.visible_child_name().as_deref() == Some("startup") {
                    ui.client.list_autostart();
                }
                if s.visible_child_name().as_deref() == Some("details") {
                    ui.details.activate();
                }
                if let Some(list) = ui.current_list() {
                    list.refresh(u32::MAX);
                }
                if s.visible_child_name().as_deref() == Some("diagnosis") {
                    let last = ui.store.last.borrow().clone();
                    if let Some(sample) = last {
                        ui.diagnosis.update(&sample);
                    }
                }
                // Hidden pages skip updates; bring the dashboard up to date when shown.
                if s.visible_child_name().as_deref() == Some("performance") {
                    let last = ui.store.last.borrow().clone();
                    if let Some(sample) = last {
                        ui.performance.page().update(&sample);
                    }
                }
                ui.update_actions();
            }
        }
    });
    window.connect_close_request({
        let weak = Rc::downgrade(&ui);
        move |w| {
            if let Some(ui) = weak.upgrade() {
                let (w_, h_) = w.default_size();
                ui.settings.save_window_size(w_, h_, w.is_maximized());
            }
            glib::Propagation::Proceed
        }
    });

    ui.update_summary(None);
    ui.update_actions();
    ui.performance.set_interval(ui.settings.interval_ms());
    ui.client.set_interval(ui.settings.interval_ms());
    ui.client.start();
    #[cfg(any(debug_assertions, feature = "devtools"))]
    crate::devtools::maybe_screenshot(&ui);
    #[cfg(any(debug_assertions, feature = "devtools"))]
    crate::devtools::maybe_demo_end(&ui);

    // Every other closure holds a weak reference; this one keeps the UI state alive for as
    // long as the window exists.
    let keep = ui.clone();
    window.connect_destroy(move |_| {
        let _ = &keep;
    });
    window
}
