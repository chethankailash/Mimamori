//! Startup view: apps that start when the user logs in (SRS FR-060, FR-061).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::gio;
use mimamori_core::protocol::AutostartEntry;

pub struct StartupPage {
    pub root: gtk::Stack,
    apps_group: adw::PreferencesGroup,
    background_group: adw::PreferencesGroup,
    show_background: adw::SwitchRow,
    rows: RefCell<Vec<(adw::PreferencesGroup, adw::SwitchRow)>>,
    entries: RefCell<Vec<AutostartEntry>>,
    updating: Rc<Cell<bool>>,
    on_toggle: Rc<dyn Fn(String, bool)>,
}

impl std::fmt::Debug for StartupPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartupPage").finish_non_exhaustive()
    }
}

impl StartupPage {
    pub fn new(on_toggle: impl Fn(String, bool) + 'static) -> Rc<Self> {
        let apps_group = adw::PreferencesGroup::builder()
            .title(gettext("Apps That Start When You Log In"))
            .description(gettext(
                "Turning an item off only affects your account. System files are not changed.",
            ))
            .build();
        let options = adw::PreferencesGroup::new();
        let show_background = adw::SwitchRow::builder()
            .title(gettext("Show Background Items"))
            .subtitle(gettext(
                "Helpers that start without a window, such as update notifiers",
            ))
            .build();
        options.add(&show_background);
        let background_group = adw::PreferencesGroup::builder()
            .title(gettext("Background Items"))
            .description(gettext(
                "Other apps may depend on these. Turn one off only if you know you don't need it.",
            ))
            .visible(false)
            .build();
        let page = adw::PreferencesPage::new();
        page.add(&apps_group);
        page.add(&options);
        page.add(&background_group);

        let root = gtk::Stack::new();
        root.add_named(&page, Some("list"));
        let this = Rc::new(Self {
            root,
            apps_group,
            background_group,
            show_background,
            rows: RefCell::default(),
            entries: RefCell::default(),
            updating: Rc::default(),
            on_toggle: Rc::new(on_toggle),
        });
        let weak = Rc::downgrade(&this);
        this.show_background.connect_active_notify(move |_| {
            if let Some(p) = weak.upgrade() {
                p.render();
            }
        });
        this
    }

    pub fn update(&self, entries: &[AutostartEntry]) {
        self.entries.replace(entries.to_vec());
        self.render();
    }

    fn render(&self) {
        self.updating.set(true);
        let mut rows = self.rows.borrow_mut();
        for (g, r) in rows.drain(..) {
            g.remove(&r);
        }
        let show_bg = self.show_background.is_active();
        let entries = self.entries.borrow();
        let mut n_apps = 0;
        for e in entries.iter() {
            let group = if e.background {
                &self.background_group
            } else {
                n_apps += 1;
                &self.apps_group
            };
            let row = adw::SwitchRow::builder()
                .title(&e.name)
                .active(e.enabled)
                .build();
            if let Some(c) = &e.comment {
                row.set_subtitle(c);
            }
            let icon = gtk::Image::builder().pixel_size(32).build();
            match e
                .icon
                .as_deref()
                .and_then(|i| gio::Icon::for_string(i).ok())
            {
                Some(i) => icon.set_from_gicon(&i),
                None => icon.set_icon_name(Some("application-x-executable")),
            }
            row.add_prefix(&icon);
            let file = e.file_name.clone();
            let updating = self.updating.clone();
            let cb = self.on_toggle.clone();
            row.connect_active_notify(move |r| {
                if !updating.get() {
                    cb(file.clone(), r.is_active());
                }
            });
            group.add(&row);
            rows.push((group.clone(), row));
        }
        if n_apps == 0 {
            self.apps_group.set_description(Some(&gettext(
                "No apps are set to start automatically when you log in.",
            )));
        } else {
            self.apps_group.set_description(Some(&gettext(
                "Turning an item off only affects your account. System files are not changed.",
            )));
        }
        self.background_group
            .set_visible(show_bg && entries.iter().any(|e| e.background));
        self.updating.set(false);
    }
}
