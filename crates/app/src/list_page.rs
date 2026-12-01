//! A searchable, sortable process list: the Apps view (tree) and the Details view (flat).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;
use gtk::{gio, glib};

use crate::columns::{self, Shape};
use crate::model::{Store, TaskRow, matches_deep};

#[derive(Debug)]
pub struct ListPage {
    pub root: gtk::Box,
    pub view: gtk::ColumnView,
    pub selection: gtk::SingleSelection,
    pub search_bar: gtk::SearchBar,
    pub suspend_button: gtk::Button,
    scrolled: gtk::ScrolledWindow,
    sorters: Vec<gtk::Sorter>,
    filters: Vec<gtk::CustomFilter>,
    needle: Rc<RefCell<String>>,
    pub all_users: Rc<Cell<bool>>,
    /// For lazily connected lists: the filter model and the data it shows once activated.
    lazy: Option<(gtk::FilterListModel, gio::ListStore)>,
    /// Each sortable column and the `TaskRow` property it sorts by.
    sort_props: Vec<(gtk::ColumnViewColumn, &'static str)>,
    /// Change bits that always require a re-sort (the Apps view's not-responding group).
    always_resort_on: u32,
}

impl ListPage {
    fn assemble(
        view: gtk::ColumnView,
        selection: gtk::SingleSelection,
        sorters: Vec<gtk::Sorter>,
        filters: Vec<gtk::CustomFilter>,
        needle: Rc<RefCell<String>>,
        all_users: Rc<Cell<bool>>,
        with_properties: bool,
    ) -> Self {
        let entry = gtk::SearchEntry::builder()
            .placeholder_text(gettext("Search by name, command, PID or user"))
            .hexpand(true)
            .build();
        let clamp = adw::Clamp::builder()
            .maximum_size(600)
            .child(&entry)
            .build();
        let search_bar = gtk::SearchBar::builder().child(&clamp).build();
        search_bar.connect_entry(&entry);
        search_bar.set_key_capture_widget(Some(&view));

        view.add_css_class("data-table");
        view.set_reorderable(false);
        view.set_show_column_separators(false);
        view.update_property(&[gtk::accessible::Property::Label(&gettext("Processes"))]);
        let scrolled = gtk::ScrolledWindow::builder()
            .child(&view)
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .build();

        let empty = adw::StatusPage::builder()
            .icon_name("edit-find-symbolic")
            .title(gettext("No Results"))
            .description(gettext("Try a different search."))
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(&scrolled, Some("list"));
        stack.add_named(&empty, Some("empty"));

        let bar = gtk::ActionBar::new();
        if with_properties {
            let props = gtk::Button::builder()
                .label(gettext("_Properties"))
                .use_underline(true)
                .action_name("win.properties")
                .build();
            bar.pack_start(&props);
        }
        let end = gtk::Button::builder()
            .label(gettext("_End Task"))
            .use_underline(true)
            .action_name("win.end-task")
            .tooltip_text(gettext("Ask the selected task to close (Delete)"))
            .build();
        end.add_css_class("destructive-action");
        let suspend_button = gtk::Button::builder()
            .label(gettext("_Suspend"))
            .use_underline(true)
            .action_name("win.suspend")
            .build();
        bar.pack_end(&end);
        bar.pack_end(&suspend_button);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&search_bar);
        root.append(&stack);
        root.append(&bar);

        // Search updates every filter.
        {
            let needle = needle.clone();
            let filters = filters.clone();
            let selection = selection.clone();
            let stack = stack.clone();
            entry.connect_search_changed(move |e| {
                needle.replace(e.text().trim().to_lowercase());
                for f in &filters {
                    f.changed(gtk::FilterChange::Different);
                }
                let empty = selection.n_items() == 0 && !needle.borrow().is_empty();
                stack.set_visible_child_name(if empty { "empty" } else { "list" });
            });
        }
        {
            let needle = needle.clone();
            selection.connect_items_changed(move |sel, _, _, _| {
                let empty = sel.n_items() == 0 && !needle.borrow().is_empty();
                stack.set_visible_child_name(if empty { "empty" } else { "list" });
            });
        }

        Self {
            root,
            view,
            selection,
            search_bar,
            suspend_button,
            scrolled,
            sorters,
            filters,
            needle,
            all_users,
            lazy: None,
            sort_props: Vec::new(),
            always_resort_on: 0,
        }
    }

    /// The Apps view: apps (expandable to their processes) and a background-processes group.
    pub fn apps(store: &Store) -> Self {
        let needle: Rc<RefCell<String>> = Rc::default();
        let root_filter = {
            let needle = needle.clone();
            gtk::CustomFilter::new(move |o| {
                let n = needle.borrow();
                n.is_empty()
                    || o.downcast_ref::<TaskRow>()
                        .is_some_and(|r| matches_deep(r, &n))
            })
        };
        let child_filter = {
            let needle = needle.clone();
            gtk::CustomFilter::new(move |o| {
                let n = needle.borrow();
                n.is_empty()
                    || o.downcast_ref::<TaskRow>().is_some_and(|r| {
                        matches_deep(r, &n) || r.data().parent_search.contains(n.as_str())
                    })
            })
        };
        let filtered =
            gtk::FilterListModel::new(Some(store.apps_root.clone()), Some(root_filter.clone()));
        let cf = child_filter.clone();
        let tree = gtk::TreeListModel::new(filtered, false, false, move |o| {
            let row = o.downcast_ref::<TaskRow>()?;
            let children = row.children()?;
            Some(
                gtk::FilterListModel::new(Some(children), Some(cf.clone()))
                    .upcast::<gio::ListModel>(),
            )
        });

        let view = gtk::ColumnView::new(None::<gtk::SelectionModel>);
        let name = columns::name_column(Shape::Tree, &gettext("Name"));
        let cols = [
            columns::status_column(Shape::Tree, &gettext("Status")),
            columns::meter_column(
                Shape::Tree,
                &gettext("CPU"),
                "cpu-text",
                "cpu-frac",
                Some(&columns::numeric_sorter("cpu")),
            ),
            columns::meter_column(
                Shape::Tree,
                &gettext("Memory"),
                "mem-text",
                "mem-frac",
                Some(&columns::numeric_sorter("mem")),
            ),
            columns::text_column(
                Shape::Tree,
                &gettext("Disk"),
                "disk-text",
                true,
                Some(&columns::numeric_sorter("disk")),
            ),
        ];
        view.append_column(&name);
        let mut sorters: Vec<gtk::Sorter> = name.sorter().into_iter().collect();
        for c in &cols {
            view.append_column(c);
            sorters.extend(c.sorter());
        }

        let group_sorter = columns::numeric_sorter("sort-group");
        let multi = gtk::MultiSorter::new();
        multi.append(group_sorter);
        if let Some(s) = view.sorter() {
            multi.append(s);
        }
        let row_sorter = gtk::TreeListRowSorter::new(Some(multi.clone()));
        sorters.push(multi.upcast());
        let sorted = gtk::SortListModel::new(Some(tree), Some(row_sorter));
        let selection = gtk::SingleSelection::builder()
            .model(&sorted)
            .autoselect(false)
            .can_unselect(true)
            .build();
        view.set_model(Some(&selection));
        view.sort_by_column(Some(&name), gtk::SortType::Ascending);
        let mut sort_props = vec![(name.clone(), "name")];
        sort_props.extend(
            cols.iter()
                .cloned()
                .zip(["status-text", "cpu", "mem", "disk"]),
        );

        let mut page = Self::assemble(
            view,
            selection,
            sorters,
            vec![root_filter, child_filter],
            needle,
            Rc::new(Cell::new(false)),
            false,
        );
        page.sort_props = sort_props;
        page.always_resort_on = crate::model::changed::GROUP;
        page
    }

    /// The Details view: every process, flat.
    pub fn details(store: &Store, all_users: bool) -> Self {
        let needle: Rc<RefCell<String>> = Rc::default();
        let all = Rc::new(Cell::new(all_users));
        let me = store.my_user.clone();
        let filter = {
            let needle = needle.clone();
            let all = all.clone();
            gtk::CustomFilter::new(move |o| {
                let Some(r) = o.downcast_ref::<TaskRow>() else {
                    return false;
                };
                if !all.get() && r.user() != me {
                    return false;
                }
                let n = needle.borrow();
                n.is_empty() || r.data().search.contains(n.as_str())
            })
        };
        // Connected to the data only when the view is first shown (`activate`): binding ~200 rows
        // into a hidden column view was the single largest startup cost.
        let filtered = gtk::FilterListModel::new(None::<gio::ListModel>, Some(filter.clone()));
        let view = gtk::ColumnView::new(None::<gtk::SelectionModel>);
        let name = columns::name_column(Shape::Flat, &gettext("Name"));
        let cols = [
            columns::text_column(
                Shape::Flat,
                &gettext("PID"),
                "pid-text",
                true,
                Some(&columns::numeric_sorter("pid")),
            ),
            columns::text_column(
                Shape::Flat,
                &gettext("User"),
                "user",
                false,
                Some(&columns::string_sorter("user")),
            ),
            columns::status_column(Shape::Flat, &gettext("Status")),
            columns::meter_column(
                Shape::Flat,
                &gettext("CPU"),
                "cpu-text",
                "cpu-frac",
                Some(&columns::numeric_sorter("cpu")),
            ),
            columns::meter_column(
                Shape::Flat,
                &gettext("Memory"),
                "mem-text",
                "mem-frac",
                Some(&columns::numeric_sorter("mem")),
            ),
            columns::text_column(
                Shape::Flat,
                &gettext("Disk"),
                "disk-text",
                true,
                Some(&columns::numeric_sorter("disk")),
            ),
            columns::text_column(
                Shape::Flat,
                &gettext("Command Line"),
                "command",
                false,
                Some(&columns::string_sorter("command")),
            ),
        ];
        view.append_column(&name);
        let mut sorters: Vec<gtk::Sorter> = name.sorter().into_iter().collect();
        for c in &cols {
            view.append_column(c);
            sorters.extend(c.sorter());
        }
        if let Some(cmd) = cols.last() {
            cmd.set_fixed_width(320);
        }
        if let Some(user) = cols.get(1) {
            user.set_fixed_width(120);
        }
        let sorted = gtk::SortListModel::new(Some(filtered.clone()), view.sorter());
        let selection = gtk::SingleSelection::builder()
            .model(&sorted)
            .autoselect(false)
            .can_unselect(true)
            .build();
        view.set_model(Some(&selection));
        view.sort_by_column(cols.get(3), gtk::SortType::Descending);

        let mut sort_props = vec![(name.clone(), "name")];
        sort_props.extend(cols.iter().cloned().zip([
            "pid",
            "user",
            "status-text",
            "cpu",
            "mem",
            "disk",
            "command",
        ]));
        let mut page = Self::assemble(view, selection, sorters, vec![filter], needle, all, true);
        page.lazy = Some((filtered, store.processes.clone()));
        page.sort_props = sort_props;
        page
    }

    /// Clears the selection. GTK selects the row that receives initial keyboard focus; nothing
    /// should be selected (and so endable with Delete) until the user picks it.
    pub fn clear_selection(&self) {
        self.selection.set_selected(gtk::INVALID_LIST_POSITION);
    }

    /// Connects a lazily built list to its data (no-op after the first call).
    pub fn activate(&self) {
        if let Some((filtered, data)) = &self.lazy
            && filtered.model().is_none()
        {
            filtered.set_model(Some(data));
            // Focus arriving with the view would select its first row; undo that.
            let selection = self.selection.clone();
            glib::idle_add_local_once(move || {
                selection.set_selected(gtk::INVALID_LIST_POSITION);
            });
        }
    }

    pub fn set_all_users(&self, v: bool) {
        self.all_users.set(v);
        for f in &self.filters {
            f.changed(gtk::FilterChange::Different);
        }
    }

    /// Re-sorts (values changed) and, while searching, re-filters (group membership changed).
    /// Change bits of the property the list is currently sorted by.
    fn sort_key_bits(&self) -> u32 {
        let primary = self
            .view
            .sorter()
            .and_downcast::<gtk::ColumnViewSorter>()
            .and_then(|s| s.primary_sort_column());
        let col_bits = primary.map_or(0, |col| {
            self.sort_props
                .iter()
                .find(|(c, _)| *c == col)
                .map_or(u32::MAX, |(_, prop)| {
                    crate::model::changed::for_property(prop)
                })
        });
        col_bits | self.always_resort_on
    }

    /// Re-sorts only if a sample changed the sort key (`changed` is from `Store::apply`), and,
    /// while searching, re-filters. Pass `u32::MAX` to force.
    pub fn refresh(&self, changed: u32) {
        if changed & self.sort_key_bits() != 0 {
            // GTK keeps the view anchored to a row, so re-sorting would make a list that is
            // scrolled to the top drift down as rows move. Keep the top in view instead.
            let adj = self.scrolled.vadjustment();
            let at_top = adj.value() <= adj.lower() + 1.0;
            for s in &self.sorters {
                s.changed(gtk::SorterChange::Different);
            }
            if at_top && adj.value() > adj.lower() {
                adj.set_value(adj.lower());
            }
            if at_top {
                glib::idle_add_local_once(move || {
                    if adj.value() > adj.lower() {
                        adj.set_value(adj.lower());
                    }
                });
            }
        }
        if !self.needle.borrow().is_empty() {
            for f in &self.filters {
                f.changed(gtk::FilterChange::Different);
            }
        }
    }

    pub fn selected_row(&self) -> Option<TaskRow> {
        self.selection
            .selected_item()
            .as_ref()
            .and_then(columns::row_of)
    }

    /// Selects `row` and scrolls to it. Returns false if it is not visible.
    pub fn select_row(&self, row: &TaskRow) -> bool {
        let model = &self.selection;
        for i in 0..model.n_items() {
            if model.item(i).as_ref().and_then(columns::row_of).as_ref() == Some(row) {
                model.set_selected(i);
                self.view.scroll_to(
                    i,
                    None::<&gtk::ColumnViewColumn>,
                    gtk::ListScrollFlags::FOCUS,
                    None,
                );
                return true;
            }
        }
        false
    }

    pub fn toggle_search(&self) {
        let on = !self.search_bar.is_search_mode();
        self.search_bar.set_search_mode(on);
    }

    pub fn connect_activate(&self, f: impl Fn() + 'static) {
        self.view.connect_activate(move |_, _| f());
    }

    pub fn connect_selection_changed(&self, f: impl Fn() + 'static) {
        self.selection.connect_selection_changed(move |_, _, _| f());
    }
}
