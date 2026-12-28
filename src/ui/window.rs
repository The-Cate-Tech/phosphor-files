// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! One Files window: sidebar, path bar with the copy-path button, search bar
//! under it, the file list, and drag and drop between windows.

use super::{shell_quote, sidebar, App};
use crate::fuzzy::Query;
use crate::organize;
use crate::search;
use adw::prelude::*;
use gtk::{gdk, gio, glib, graphene};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

type Act = Box<dyn Fn(&Rc<Win>)>;

const ATTRS: &str = "standard::*,time::modified,id::filesystem,unix::device";

pub struct Win {
    pub app: Rc<App>,
    pub window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    pub sidebar: gtk::ListBox,
    pub sidebar_targets: RefCell<Vec<sidebar::Target>>,
    location: RefCell<gio::File>,
    back: RefCell<Vec<gio::File>>,
    fwd: RefCell<Vec<gio::File>>,
    path_entry: gtk::Entry,
    search: gtk::SearchEntry,
    search_cancel: RefCell<Option<Arc<AtomicBool>>>,
    search_root: RefCell<Option<PathBuf>>,
    searching: Cell<bool>,
    dir_list: gtk::DirectoryList,
    results: gio::ListStore,
    filter: gtk::CustomFilter,
    filter_model: gtk::FilterListModel,
    folders_first: gtk::CustomSorter,
    sort_model: gtk::SortListModel,
    selection: gtk::MultiSelection,
    view: gtk::ColumnView,
    folder_col: gtk::ColumnViewColumn,
    status: gtk::Label,
    transfers: gtk::Box,
    trash_banner: adw::Banner,
    trash_monitor: RefCell<Option<gio::FileMonitor>>,
    btn_back: gtk::Button,
    btn_fwd: gtk::Button,
    btn_up: gtk::Button,
    /// Files cut with Ctrl+X: the next paste moves instead of copies.
    cut: RefCell<Option<Vec<gio::File>>>,
}

pub fn file_of(obj: &glib::Object) -> Option<gio::File> {
    obj.downcast_ref::<gio::FileInfo>()?
        .attribute_object("standard::file")
        .and_downcast::<gio::File>()
}

fn info_of(obj: Option<glib::Object>) -> Option<gio::FileInfo> {
    obj.and_downcast::<gio::FileInfo>()
}

fn is_dir(info: &gio::FileInfo) -> bool {
    info.file_type() == gio::FileType::Directory
}

/// The path to show and copy: a real path when there is one, else the URI.
pub fn display_location(f: &gio::File) -> String {
    f.path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| f.uri().to_string())
}

use crate::transfer;
pub use crate::transfer::Mode;

fn make_info(file: &gio::File) -> Option<gio::FileInfo> {
    let info = file
        .query_info(
            ATTRS,
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            gio::Cancellable::NONE,
        )
        .ok()?;
    info.set_attribute_object("standard::file", file);
    Some(info)
}

impl Win {
    pub fn new(app: Rc<App>, location: &gio::File) -> Rc<Win> {
        let window = adw::ApplicationWindow::new(&app.app);
        {
            let s = app.settings.borrow();
            window.set_default_size(s.width, s.height);
        }
        window.set_title(Some("Files"));
        window.set_icon_name(Some(crate::APP_ID));

        let dir_list = gtk::DirectoryList::new(Some(ATTRS), Some(location));
        dir_list.set_monitored(true);
        let results = gio::ListStore::new::<gio::FileInfo>();

        let app_f = Rc::downgrade(&app);
        let filter = gtk::CustomFilter::new(move |o| {
            let show_hidden = app_f
                .upgrade()
                .map(|a| a.settings.borrow().show_hidden)
                .unwrap_or(false);
            show_hidden
                || o.downcast_ref::<gio::FileInfo>()
                    .map(|i| !i.is_hidden() && !i.name().to_string_lossy().starts_with('.'))
                    .unwrap_or(true)
        });
        let filter_model = gtk::FilterListModel::new(Some(dir_list.clone()), Some(filter.clone()));
        let app_s = Rc::downgrade(&app);
        let folders_first = gtk::CustomSorter::new(move |a, b| {
            let on = app_s
                .upgrade()
                .map(|a| a.settings.borrow().folders_first)
                .unwrap_or(true);
            if !on {
                return gtk::Ordering::Equal;
            }
            let (da, db) = (
                a.downcast_ref::<gio::FileInfo>()
                    .map(is_dir)
                    .unwrap_or(false),
                b.downcast_ref::<gio::FileInfo>()
                    .map(is_dir)
                    .unwrap_or(false),
            );
            db.cmp(&da).into()
        });
        let sort_model = gtk::SortListModel::new(Some(filter_model.clone()), None::<gtk::Sorter>);
        let selection = gtk::MultiSelection::new(Some(sort_model.clone()));
        let view = gtk::ColumnView::new(Some(selection.clone()));
        view.set_enable_rubberband(true);
        view.set_show_column_separators(false);
        view.add_css_class("data-table");
        let folder_col = gtk::ColumnViewColumn::new(Some("Folder"), None::<gtk::ListItemFactory>);
        folder_col.set_visible(false);
        folder_col.set_resizable(true);

        let sidebar = gtk::ListBox::new();
        sidebar.add_css_class("navigation-sidebar");
        sidebar.add_css_class("fi-sidebar");

        let path_entry = gtk::Entry::new();
        path_entry.set_hexpand(true);
        path_entry.set_width_chars(20);
        path_entry.set_max_width_chars(400);
        path_entry.add_css_class("fi-pathbar");
        path_entry.set_tooltip_text(Some("Type a path and press Enter (Ctrl+L)"));
        let search = gtk::SearchEntry::new();
        search.set_hexpand(true);
        search.set_search_delay(250);
        search.set_placeholder_text(Some("Search this folder and everything in it — close spellings and sound-alikes count (type:video, ext:rw2)"));

        let w = Rc::new(Win {
            app,
            window,
            toasts: adw::ToastOverlay::new(),
            sidebar,
            sidebar_targets: RefCell::new(Vec::new()),
            location: RefCell::new(location.clone()),
            back: RefCell::new(Vec::new()),
            fwd: RefCell::new(Vec::new()),
            path_entry,
            search,
            search_cancel: RefCell::new(None),
            search_root: RefCell::new(None),
            searching: Cell::new(false),
            dir_list,
            results,
            filter,
            filter_model,
            folders_first,
            sort_model,
            selection,
            view,
            folder_col,
            status: gtk::Label::new(None),
            transfers: gtk::Box::new(gtk::Orientation::Vertical, 0),
            trash_banner: adw::Banner::new("Items in Trash can be restored, or deleted for good"),
            trash_monitor: RefCell::new(None),
            btn_back: gtk::Button::from_icon_name("go-previous-symbolic"),
            btn_fwd: gtk::Button::from_icon_name("go-next-symbolic"),
            btn_up: gtk::Button::from_icon_name("go-up-symbolic"),
            cut: RefCell::new(None),
        });
        w.build();
        w.navigate(location, false);
        sidebar::rebuild(&w);
        w
    }

    fn weak(self: &Rc<Self>) -> Weak<Win> {
        Rc::downgrade(self)
    }

    pub fn toast(&self, msg: &str) {
        self.toasts.add_toast(adw::Toast::new(msg));
    }

    pub fn toasts_add(&self, t: adw::Toast) {
        self.toasts.add_toast(t);
    }

    pub fn location(&self) -> gio::File {
        self.location.borrow().clone()
    }

    fn build(self: &Rc<Self>) {
        // Columns
        let name_col = gtk::ColumnViewColumn::new(Some("Name"), Some(self.name_factory()));
        name_col.set_expand(true);
        name_col.set_resizable(true);
        name_col.set_sorter(Some(&gtk::CustomSorter::new(|a, b| {
            let k = |o: &glib::Object| {
                o.downcast_ref::<gio::FileInfo>().map(|i| {
                    glib::FilenameCollationKey::from(i.display_name().to_lowercase().as_str())
                })
            };
            k(a).cmp(&k(b)).into()
        })));
        let size_col = gtk::ColumnViewColumn::new(
            Some("Size"),
            Some(self.text_factory(
                |i| {
                    if is_dir(i) {
                        String::new()
                    } else {
                        glib::format_size(i.size() as u64).to_string()
                    }
                },
                true,
            )),
        );
        size_col.set_sorter(Some(&gtk::CustomSorter::new(|a, b| {
            let s = |o: &glib::Object| {
                o.downcast_ref::<gio::FileInfo>()
                    .map(|i| if is_dir(i) { -1 } else { i.size() })
                    .unwrap_or(0)
            };
            s(a).cmp(&s(b)).into()
        })));
        size_col.set_fixed_width(110);
        let mod_col = gtk::ColumnViewColumn::new(
            Some("Modified"),
            Some(self.text_factory(
                |i| {
                    i.modification_date_time()
                        .and_then(|d| d.to_local().ok())
                        .and_then(|d| d.format("%Y-%m-%d %H:%M").ok())
                        .map(|s| s.to_string())
                        .unwrap_or_default()
                },
                false,
            )),
        );
        mod_col.set_sorter(Some(&gtk::CustomSorter::new(|a, b| {
            let t = |o: &glib::Object| {
                o.downcast_ref::<gio::FileInfo>()
                    .and_then(|i| i.modification_date_time())
                    .map(|d| d.to_unix())
                    .unwrap_or(0)
            };
            t(a).cmp(&t(b)).into()
        })));
        mod_col.set_fixed_width(150);
        let weak = self.weak();
        self.folder_col.set_factory(Some(&self.text_factory(
            move |i| {
                let root = weak.upgrade().and_then(|w| w.search_root.borrow().clone());
                file_of(i.upcast_ref())
                    .and_then(|f| f.parent())
                    .and_then(|p| p.path())
                    .map(|p| match &root {
                        Some(r) => p
                            .strip_prefix(r)
                            .map(|x| format!("./{}", x.display()))
                            .unwrap_or_else(|_| p.display().to_string()),
                        None => p.display().to_string(),
                    })
                    .unwrap_or_default()
            },
            false,
        )));
        self.view.append_column(&name_col);
        self.view.append_column(&self.folder_col);
        self.view.append_column(&size_col);
        self.view.append_column(&mod_col);
        self.view
            .sort_by_column(Some(&name_col), gtk::SortType::Ascending);
        let ms = gtk::MultiSorter::new();
        ms.append(self.folders_first.clone());
        if let Some(s) = self.view.sorter() {
            ms.append(s);
        }
        self.sort_model.set_sorter(Some(&ms));

        // GTK's rubber-band selection grabs every press in the capture
        // phase, which would turn a drag on a file into a selection box.
        // Decide per press: on a file → drag the file; on empty space →
        // rubber band.
        let press = gtk::GestureClick::new();
        press.set_propagation_phase(gtk::PropagationPhase::Capture);
        press.set_button(gdk::BUTTON_PRIMARY);
        let vw = self.view.downgrade();
        press.connect_pressed(move |_, _, x, y| {
            let Some(view) = vw.upgrade() else { return };
            let mut w = view.pick(x, y, gtk::PickFlags::DEFAULT);
            let mut on_item = false;
            while let Some(cur) = w {
                if cur.has_css_class("fi-cell") {
                    on_item = true;
                    break;
                }
                if cur == *view.upcast_ref::<gtk::Widget>() {
                    break;
                }
                w = cur.parent();
            }
            view.set_enable_rubberband(!on_item);
        });
        self.view.add_controller(press);

        let weak = self.weak();
        self.view.connect_activate(move |_, pos| {
            if let Some(w) = weak.upgrade() {
                w.open_position(pos);
            }
        });

        // Header: back / forward / up, path bar, copy-path button, menu.
        let header = adw::HeaderBar::new();
        header.set_show_start_title_buttons(false);
        for (b, tip, act) in [
            (&self.btn_back, "Back (Alt+Left)", "win.back"),
            (&self.btn_fwd, "Forward (Alt+Right)", "win.forward"),
            (&self.btn_up, "Up (Alt+Up)", "win.up"),
        ] {
            b.set_tooltip_text(Some(tip));
            b.set_action_name(Some(act));
            header.pack_start(b);
        }
        let pathbox = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        pathbox.add_css_class("linked");
        pathbox.set_hexpand(true);
        pathbox.append(&self.path_entry);
        let copy = gtk::Button::from_icon_name("edit-copy-symbolic");
        copy.set_tooltip_text(Some(
            "Copy this folder's path\nShift-click: copy it quoted for the terminal",
        ));
        // The button handles the click; a capture-phase gesture only notes
        // whether Shift was held when it was pressed.
        let shift = Rc::new(Cell::new(false));
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let sh = shift.clone();
        click.connect_pressed(move |g, _, _, _| {
            sh.set(
                g.current_event_state()
                    .contains(gdk::ModifierType::SHIFT_MASK),
            );
        });
        copy.add_controller(click);
        let weak = self.weak();
        copy.connect_clicked(move |_| {
            if let Some(w) = weak.upgrade() {
                w.copy_text(&display_location(&w.location()), shift.replace(false));
            }
        });
        pathbox.append(&copy);
        header.set_centering_policy(adw::CenteringPolicy::Loose);
        header.set_title_widget(Some(&pathbox));

        let menu = gio::Menu::new();
        let sec = gio::Menu::new();
        sec.append(Some("New Window"), Some("app.new-window"));
        sec.append(Some("New Folder…"), Some("win.new-folder"));
        sec.append(Some("Open Folder Path in Pt"), Some("win.open-here-in-pt"));
        menu.append_section(None, &sec);
        let sec = gio::Menu::new();
        sec.append(Some("Show Hidden Files"), Some("win.show-hidden"));
        sec.append(Some("Tidy This Folder by Type…"), Some("win.tidy"));
        sec.append(Some("Find Duplicates Here…"), Some("win.dupes"));
        sec.append(Some("Undo Last Organize"), Some("win.undo-organize"));
        sec.append(Some("Empty Trash…"), Some("win.empty-trash"));
        menu.append_section(None, &sec);
        let sec = gio::Menu::new();
        sec.append(Some("Preferences"), Some("app.preferences"));
        sec.append(Some("About Phosphor Files"), Some("app.about"));
        menu.append_section(None, &sec);
        let mb = gtk::MenuButton::new();
        mb.set_icon_name("open-menu-symbolic");
        mb.set_menu_model(Some(&menu));
        mb.set_tooltip_text(Some("Menu"));
        header.pack_end(&mb);

        let weak = self.weak();
        self.path_entry.connect_activate(move |e| {
            let Some(w) = weak.upgrade() else { return };
            let t = e.text().trim().to_string();
            let f = if t.contains("://") {
                gio::File::for_uri(&t)
            } else if let Some(rest) = t.strip_prefix('~') {
                gio::File::for_path(format!(
                    "{}{}",
                    dirs::home_dir().unwrap_or_default().display(),
                    rest
                ))
            } else {
                gio::File::for_path(&t)
            };
            match f.query_file_type(gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE) {
                gio::FileType::Directory | gio::FileType::Mountable => w.navigate(&f, true),
                gio::FileType::Unknown => {
                    w.toast(&format!("{t} doesn't exist"));
                    e.set_text(&display_location(&w.location()));
                }
                _ => {
                    // A file: open its folder and launch it.
                    if let Some(p) = f.parent() {
                        w.navigate(&p, true);
                    }
                    w.launch(&f);
                }
            }
        });

        // Search bar, under the path bar.
        let sbar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        sbar.set_margin_start(8);
        sbar.set_margin_end(8);
        sbar.set_margin_top(4);
        sbar.set_margin_bottom(6);
        sbar.append(&self.search);
        let weak = self.weak();
        self.search.connect_search_changed(move |s| {
            if let Some(w) = weak.upgrade() {
                let t = s.text().to_string();
                if t.trim().is_empty() {
                    w.end_search();
                } else {
                    w.start_search(&t);
                }
            }
        });
        let weak = self.weak();
        self.search.connect_stop_search(move |s| {
            s.set_text("");
            if let Some(w) = weak.upgrade() {
                w.end_search();
                w.view.grab_focus();
            }
        });

        // Body
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_vexpand(true);
        scroll.set_child(Some(&self.view));
        self.install_view_drop(&scroll);
        self.install_background_menu();

        self.status.set_xalign(0.0);
        self.status.add_css_class("caption");
        self.status.add_css_class("dim-label");
        self.status.set_margin_start(10);
        self.status.set_margin_top(3);
        self.status.set_margin_bottom(3);
        let weak = self.weak();
        self.selection.connect_selection_changed(move |_, _, _| {
            if let Some(w) = weak.upgrade() {
                w.update_status();
            }
        });
        let weak = self.weak();
        self.dir_list.connect_loading_notify(move |_| {
            if let Some(w) = weak.upgrade() {
                w.update_status();
            }
        });
        let weak = self.weak();
        self.selection.connect_items_changed(move |_, _, _, _| {
            if let Some(w) = weak.upgrade() {
                w.update_status();
            }
        });

        let content = adw::ToolbarView::new();
        content.add_top_bar(&header);
        content.add_top_bar(&sbar);
        self.trash_banner.set_button_label(Some("Empty Trash"));
        let weak = self.weak();
        self.trash_banner.connect_button_clicked(move |_| {
            if let Some(w) = weak.upgrade() {
                w.empty_trash();
            }
        });
        content.add_top_bar(&self.trash_banner);
        // Keep the sidebar's Trash icon (empty/full) and the banner current.
        if let Some(d) = dirs::data_local_dir() {
            let dir = gio::File::for_path(d.join("Trash/files"));
            if let Ok(m) =
                dir.monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
            {
                let weak = self.weak();
                m.connect_changed(move |_, _, _, _| {
                    if let Some(w) = weak.upgrade() {
                        w.refresh_sidebar();
                        w.update_trash_banner();
                    }
                });
                *self.trash_monitor.borrow_mut() = Some(m);
            }
        }
        content.set_content(Some(&scroll));
        let bottom = gtk::Box::new(gtk::Orientation::Vertical, 0);
        bottom.append(&self.transfers);
        bottom.append(&self.status);
        content.add_bottom_bar(&bottom);

        // Sidebar
        let side_scroll = gtk::ScrolledWindow::new();
        side_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        side_scroll.set_child(Some(&self.sidebar));
        let side_header = adw::HeaderBar::new();
        side_header.set_show_end_title_buttons(false);
        let title = gtk::Label::new(Some("Files"));
        title.add_css_class("heading");
        side_header.set_title_widget(Some(&title));
        let nw = gtk::Button::from_icon_name("list-add-symbolic");
        nw.set_tooltip_text(Some("New window (Ctrl+N)"));
        nw.set_action_name(Some("app.new-window"));
        side_header.pack_end(&nw);
        let side = adw::ToolbarView::new();
        side.add_top_bar(&side_header);
        side.set_content(Some(&side_scroll));
        let weak = self.weak();
        self.sidebar.connect_row_activated(move |_, row| {
            let Some(w) = weak.upgrade() else { return };
            let idx = row.index().max(0) as usize;
            let t = match w.sidebar_targets.borrow().get(idx) {
                Some(sidebar::Target::Place(f)) => Some(Ok(f.clone())),
                Some(sidebar::Target::Volume(v)) => Some(Err(v.clone())),
                _ => None,
            };
            match t {
                Some(Ok(f)) => w.navigate(&f, true),
                Some(Err(v)) => sidebar::mount_volume(&w, &v),
                None => {}
            }
        });

        let split = adw::OverlaySplitView::new();
        split.set_sidebar(Some(&side));
        split.set_content(Some(&content));
        split.set_min_sidebar_width(200.0);
        split.set_max_sidebar_width(300.0);
        self.toasts.set_child(Some(&split));
        self.window.set_content(Some(&self.toasts));

        let weak = self.weak();
        self.window.connect_close_request(move |win| {
            if let Some(w) = weak.upgrade() {
                let mut s = w.app.settings.borrow_mut();
                s.width = win.default_width();
                s.height = win.default_height();
                drop(s);
                w.app.save_settings();
                if let Some(c) = w.search_cancel.borrow().as_ref() {
                    c.store(true, Ordering::Relaxed);
                }
                w.app.windows.borrow_mut().retain(|x| !Rc::ptr_eq(x, &w));
            }
            glib::Propagation::Proceed
        });

        self.install_actions();
    }

    // ---------- factories ----------

    fn name_factory(self: &Rc<Self>) -> gtk::SignalListItemFactory {
        let f = gtk::SignalListItemFactory::new();
        let weak = self.weak();
        f.connect_setup(move |_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().unwrap();
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let img = gtk::Image::new();
            let l = gtk::Label::new(None);
            l.set_xalign(0.0);
            l.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            b.append(&img);
            b.append(&l);
            li.set_child(Some(&b));
            if let Some(w) = weak.upgrade() {
                w.wire_cell(&b, li);
            }
        });
        f.connect_bind(|_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().unwrap();
            let (Some(b), Some(info)) = (li.child().and_downcast::<gtk::Box>(), info_of(li.item()))
            else {
                return;
            };
            let img = b.first_child().and_downcast::<gtk::Image>().unwrap();
            let l = b.last_child().and_downcast::<gtk::Label>().unwrap();
            match info.symbolic_icon() {
                Some(i) => img.set_from_gicon(&i),
                None => img.set_icon_name(Some(if is_dir(&info) {
                    "folder-symbolic"
                } else {
                    "text-x-generic-symbolic"
                })),
            }
            l.set_text(&info.display_name());
            if info.is_hidden() || info.name().to_string_lossy().starts_with('.') {
                b.add_css_class("fi-dim");
            } else {
                b.remove_css_class("fi-dim");
            }
        });
        f
    }

    fn text_factory(
        self: &Rc<Self>,
        text: impl Fn(&gio::FileInfo) -> String + 'static,
        right: bool,
    ) -> gtk::SignalListItemFactory {
        let f = gtk::SignalListItemFactory::new();
        let weak = self.weak();
        f.connect_setup(move |_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().unwrap();
            let l = gtk::Label::new(None);
            l.set_xalign(if right { 1.0 } else { 0.0 });
            l.add_css_class("dim-label");
            l.add_css_class("numeric");
            l.set_ellipsize(gtk::pango::EllipsizeMode::Start);
            li.set_child(Some(&l));
            if let Some(w) = weak.upgrade() {
                w.wire_cell(&l, li);
            }
        });
        f.connect_bind(move |_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().unwrap();
            if let (Some(l), Some(info)) =
                (li.child().and_downcast::<gtk::Label>(), info_of(li.item()))
            {
                l.set_text(&text(&info));
            }
        });
        f
    }

    /// Right-click menu, drag out, and drop-into-folder on one cell.
    fn wire_cell(self: &Rc<Self>, cell: &impl IsA<gtk::Widget>, li: &gtk::ListItem) {
        let cell = cell.upcast_ref::<gtk::Widget>();
        cell.add_css_class("fi-cell");
        // Right click (and long press on touch screens).
        let rc = gtk::GestureClick::new();
        rc.set_button(gdk::BUTTON_SECONDARY);
        let weak = self.weak();
        let liw = li.downgrade();
        let cw = cell.downgrade();
        rc.connect_pressed(move |g, _, x, y| {
            let (Some(w), Some(li), Some(cell)) = (weak.upgrade(), liw.upgrade(), cw.upgrade())
            else {
                return;
            };
            g.set_state(gtk::EventSequenceState::Claimed);
            let pos = li.position();
            if !w.selection.is_selected(pos) {
                w.selection.select_item(pos, true);
            }
            let p = cell
                .compute_point(&w.view, &graphene::Point::new(x as f32, y as f32))
                .unwrap_or(graphene::Point::new(0.0, 0.0));
            w.item_menu(p.x() as f64, p.y() as f64);
        });
        cell.add_controller(rc);

        // Drag out: the whole selection, shown as an outline.
        let ds = gtk::DragSource::new();
        ds.set_actions(gdk::DragAction::COPY | gdk::DragAction::MOVE);
        let weak = self.weak();
        let liw = li.downgrade();
        ds.connect_prepare(move |_, _, _| {
            let (w, li) = (weak.upgrade()?, liw.upgrade()?);
            li.item()?;
            let pos = li.position();
            if !w.selection.is_selected(pos) {
                w.selection.select_item(pos, true);
            }
            let files = w.selected_files();
            if files.is_empty() {
                return None;
            }
            Some(gdk::ContentProvider::for_value(
                &gdk::FileList::from_array(&files).to_value(),
            ))
        });
        let weak = self.weak();
        ds.connect_drag_begin(move |_, drag| {
            let Some(w) = weak.upgrade() else { return };
            let files = w.selected_files();
            let text = match files.as_slice() {
                [one] => one
                    .basename()
                    .map(|b| b.display().to_string())
                    .unwrap_or_default(),
                many => format!("{} items", many.len()),
            };
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            b.add_css_class("fi-drag-outline");
            b.append(&gtk::Image::from_icon_name(if files.len() == 1 {
                "text-x-generic-symbolic"
            } else {
                "edit-copy-symbolic"
            }));
            b.append(&gtk::Label::new(Some(&text)));
            let icon = gtk::DragIcon::for_drag(drag);
            icon.set_child(Some(&b));
            drag.set_hotspot(-12, -12);
        });
        cell.add_controller(ds);

        // Drop onto a folder row: into that folder.
        let dt = gtk::DropTarget::new(
            gdk::FileList::static_type(),
            gdk::DragAction::COPY | gdk::DragAction::MOVE,
        );
        let liw = li.downgrade();
        dt.connect_accept(move |_, _| {
            liw.upgrade()
                .and_then(|li| info_of(li.item()))
                .map(|i| is_dir(&i))
                .unwrap_or(false)
        });
        let cw = cell.downgrade();
        dt.connect_enter(move |_, _, _| {
            if let Some(c) = cw.upgrade() {
                c.add_css_class("fi-drop-target");
            }
            gdk::DragAction::empty()
        });
        let cw = cell.downgrade();
        dt.connect_leave(move |_| {
            if let Some(c) = cw.upgrade() {
                c.remove_css_class("fi-drop-target");
            }
        });
        let weak = self.weak();
        let liw = li.downgrade();
        let cw = cell.downgrade();
        dt.connect_drop(move |t, v, _, _| {
            if let Some(c) = cw.upgrade() {
                c.remove_css_class("fi-drop-target");
            }
            let (Some(w), Some(li)) = (weak.upgrade(), liw.upgrade()) else {
                return false;
            };
            let Some(dest) = info_of(li.item()).and_then(|i| file_of(i.upcast_ref())) else {
                return false;
            };
            w.drop_files(t, v, &dest)
        });
        cell.add_controller(dt);
    }

    fn install_view_drop(self: &Rc<Self>, target: &gtk::ScrolledWindow) {
        let dt = gtk::DropTarget::new(
            gdk::FileList::static_type(),
            gdk::DragAction::COPY | gdk::DragAction::MOVE,
        );
        let tw = target.downgrade();
        dt.connect_enter(move |_, _, _| {
            if let Some(t) = tw.upgrade() {
                t.add_css_class("fi-drop-target");
            }
            gdk::DragAction::empty()
        });
        let tw = target.downgrade();
        dt.connect_leave(move |_| {
            if let Some(t) = tw.upgrade() {
                t.remove_css_class("fi-drop-target");
            }
        });
        let weak = self.weak();
        let tw = target.downgrade();
        dt.connect_drop(move |t, v, _, _| {
            if let Some(tg) = tw.upgrade() {
                tg.remove_css_class("fi-drop-target");
            }
            let Some(w) = weak.upgrade() else {
                return false;
            };
            let dest = w.location();
            w.drop_files(t, v, &dest)
        });
        target.add_controller(dt);
    }

    fn drop_files(self: &Rc<Self>, t: &gtk::DropTarget, v: &glib::Value, dest: &gio::File) -> bool {
        let Ok(list) = v.get::<gdk::FileList>() else {
            return false;
        };
        let srcs: Vec<PathBuf> = list.files().iter().filter_map(|f| f.path()).collect();
        let Some(dest) = dest.path() else {
            self.toast("Can't drop here");
            return false;
        };
        // Shift = move, Ctrl = copy; otherwise move on the same drive and
        // copy to another, like GNOME Files.
        let mode = match t.current_drop().map(|d| d.actions()) {
            Some(a) if a == gdk::DragAction::MOVE => Mode::Move,
            Some(a) if a == gdk::DragAction::COPY => Mode::Copy,
            _ => Mode::Auto,
        };
        self.run_transfer(srcs, dest, mode);
        true
    }

    /// Entry point for drops and paste. Across drives with no key held, asks
    /// whether to move or copy (GNOME Files silently copies, which is what
    /// made big moves look like they "only copied").
    pub fn run_transfer(self: &Rc<Self>, srcs: Vec<PathBuf>, dest: PathBuf, mode: Mode) {
        if srcs.is_empty() {
            return;
        }
        let cross = srcs.iter().any(|s| !transfer::same_drive(s, &dest));
        if mode != Mode::Auto || !cross {
            self.start_transfer(srcs, dest, mode);
            return;
        }
        let what = if srcs.len() == 1 {
            srcs[0]
                .file_name()
                .map(|n| format!("“{}”", n.to_string_lossy()))
                .unwrap_or_else(|| "this item".into())
        } else {
            format!("{} items", srcs.len())
        };
        let where_ = dest
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dest.display().to_string());
        let dialog = adw::AlertDialog::new(
            Some(&format!("Move or copy {what}?")),
            Some(&format!(
                "“{where_}” is on another drive. Moving copies everything first and \
                 removes the original only once the copy is complete."
            )),
        );
        dialog.add_responses(&[("cancel", "Cancel"), ("copy", "Copy"), ("move", "Move")]);
        dialog.set_response_appearance("move", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("move"));
        dialog.set_close_response("cancel");
        let weak = self.weak();
        dialog.connect_response(None, move |_, r| {
            let Some(w) = weak.upgrade() else { return };
            match r {
                "move" => w.start_transfer(srcs.clone(), dest.clone(), Mode::Move),
                "copy" => w.start_transfer(srcs.clone(), dest.clone(), Mode::Copy),
                _ => {}
            }
        });
        dialog.present(Some(&self.window));
    }

    fn start_transfer(self: &Rc<Self>, srcs: Vec<PathBuf>, dest: PathBuf, mode: Mode) {
        let n = srcs.len();
        let verb = if mode == Mode::Copy {
            "Copying"
        } else {
            "Moving"
        };
        let dest_name = dest
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dest.display().to_string());

        // One row per transfer: what, a bar, how far/how fast, and Cancel.
        let progress = transfer::Progress::new();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.set_margin_start(10);
        row.set_margin_end(6);
        row.set_margin_top(4);
        row.set_margin_bottom(2);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 3);
        text.set_hexpand(true);
        let title = gtk::Label::new(Some(&format!("{verb} {n} item(s) to {dest_name}…")));
        title.set_xalign(0.0);
        title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        title.add_css_class("caption-heading");
        let bar = gtk::ProgressBar::new();
        let detail = gtk::Label::new(Some("Getting ready…"));
        detail.set_xalign(0.0);
        detail.add_css_class("caption");
        detail.add_css_class("dim-label");
        text.append(&title);
        text.append(&bar);
        text.append(&detail);
        let cancel = gtk::Button::from_icon_name("process-stop-symbolic");
        cancel.set_tooltip_text(Some("Cancel"));
        cancel.set_valign(gtk::Align::Center);
        cancel.add_css_class("flat");
        cancel.add_css_class("circular");
        {
            let p = progress.clone();
            let d = detail.clone();
            cancel.connect_clicked(move |b| {
                p.cancel.store(true, Ordering::Relaxed);
                b.set_sensitive(false);
                d.set_text("Cancelling…");
            });
        }
        row.append(&text);
        row.append(&cancel);
        self.transfers.append(&row);

        // Refresh the row four times a second.
        let started = std::time::Instant::now();
        let tick = {
            let p = progress.clone();
            let (bar, detail) = (bar.clone(), detail.clone());
            glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
                let done = p.done.load(Ordering::Relaxed);
                let total = p.total.load(Ordering::Relaxed);
                if total > 0 && !p.cancelled() {
                    bar.set_fraction((done as f64 / total as f64).min(1.0));
                    let secs = started.elapsed().as_secs_f64().max(0.25);
                    let rate = done as f64 / secs;
                    let left = if rate > 1.0 && total > done {
                        let s = ((total - done) as f64 / rate) as u64;
                        if s >= 60 {
                            format!(" · about {} min left", s.div_ceil(60))
                        } else {
                            format!(" · about {s} s left")
                        }
                    } else {
                        String::new()
                    };
                    let cur = p.current.lock().map(|c| c.clone()).unwrap_or_default();
                    detail.set_text(&format!(
                        "{} of {} · {}/s{left}{}",
                        transfer::human(done),
                        transfer::human(total),
                        transfer::human(rate as u64),
                        if cur.is_empty() {
                            String::new()
                        } else {
                            format!(" · {cur}")
                        }
                    ));
                }
                glib::ControlFlow::Continue
            })
        };

        let weak = self.weak();
        glib::spawn_future_local(async move {
            let d2 = dest.clone();
            let p2 = progress.clone();
            let r = gio::spawn_blocking(move || transfer::transfer(&srcs, &d2, mode, &p2)).await;
            tick.remove();
            let Some(w) = weak.upgrade() else { return };
            w.transfers.remove(&row);
            w.update_status();
            let plural = |n: usize| {
                if n == 1 {
                    "1 item".to_string()
                } else {
                    format!("{n} items")
                }
            };
            match r {
                Ok(o) => {
                    let mut parts = Vec::new();
                    if o.moved > 0 {
                        parts.push(format!("Moved {}", plural(o.moved)));
                    }
                    if o.copied > 0 {
                        parts.push(format!("Copied {}", plural(o.copied)));
                    }
                    let mut msg = if o.cancelled {
                        "Cancelled. Nothing half-copied was left behind".to_string()
                    } else if parts.is_empty() {
                        "Nothing was copied".to_string()
                    } else {
                        format!("{} to {dest_name}", parts.join(", "))
                    };
                    if !o.problems.is_empty() {
                        // Problems matter more than a toast: show them until dismissed.
                        let dialog = adw::AlertDialog::new(
                            Some(if parts.is_empty() {
                                "Couldn't finish"
                            } else {
                                "Finished with problems"
                            }),
                            Some(&format!("{msg}\n\n{}", o.problems.join("\n"))),
                        );
                        dialog.add_response("ok", "OK");
                        dialog.present(Some(&w.window));
                        msg.clear();
                    }
                    if !msg.is_empty() {
                        w.toast(&msg);
                    }
                }
                Err(_) => w.toast("The copy stopped unexpectedly"),
            }
        });
    }

    // ---------- navigation ----------

    pub fn navigate(self: &Rc<Self>, f: &gio::File, push: bool) {
        if push {
            let cur = self.location();
            if !cur.equal(f) {
                self.back.borrow_mut().push(cur);
                self.fwd.borrow_mut().clear();
            }
        }
        *self.location.borrow_mut() = f.clone();
        if self.searching.get() || !self.search.text().is_empty() {
            self.search.set_text("");
            self.end_search();
        }
        self.dir_list.set_file(Some(f));
        self.path_entry.set_text(&display_location(f));
        self.update_trash_banner();
        let name = f
            .basename()
            .map(|b| b.display().to_string())
            .filter(|s| s != "/")
            .unwrap_or_else(|| display_location(f));
        self.window.set_title(Some(&format!("{name} — Files")));
        self.btn_back.set_sensitive(!self.back.borrow().is_empty());
        self.btn_fwd.set_sensitive(!self.fwd.borrow().is_empty());
        self.btn_up.set_sensitive(f.parent().is_some());
        self.selection.unselect_all();
        self.update_status();
    }

    fn go_back(self: &Rc<Self>) {
        let prev = self.back.borrow_mut().pop();
        if let Some(p) = prev {
            self.fwd.borrow_mut().push(self.location());
            self.navigate(&p, false);
        }
    }

    fn go_forward(self: &Rc<Self>) {
        let next = self.fwd.borrow_mut().pop();
        if let Some(n) = next {
            self.back.borrow_mut().push(self.location());
            self.navigate(&n, false);
        }
    }

    fn open_position(self: &Rc<Self>, pos: u32) {
        let Some(info) = info_of(self.selection.item(pos)) else {
            return;
        };
        let Some(f) = file_of(info.upcast_ref()) else {
            return;
        };
        if is_dir(&info) {
            self.navigate(&f, true);
        } else {
            self.launch(&f);
        }
    }

    fn launch(self: &Rc<Self>, f: &gio::File) {
        let weak = self.weak();
        gtk::FileLauncher::new(Some(f)).launch(
            Some(&self.window),
            gio::Cancellable::NONE,
            move |r| {
                if let (Err(e), Some(w)) = (r, weak.upgrade()) {
                    if !e.matches(gtk::DialogError::Dismissed) {
                        w.toast(&format!("Couldn't open: {}", e.message()));
                    }
                }
            },
        );
    }

    pub fn selected_infos(&self) -> Vec<gio::FileInfo> {
        let mut v = Vec::new();
        let sel = self.selection.selection();
        if let Some((mut it, mut pos)) = gtk::BitsetIter::init_first(&sel) {
            loop {
                if let Some(i) = info_of(self.selection.item(pos)) {
                    v.push(i);
                }
                match it.next() {
                    Some(p) => pos = p,
                    None => break,
                }
            }
        }
        v
    }

    pub fn selected_files(&self) -> Vec<gio::File> {
        self.selected_infos()
            .iter()
            .filter_map(|i| file_of(i.upcast_ref()))
            .collect()
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected_files()
            .iter()
            .filter_map(|f| f.path())
            .collect()
    }

    /// The folder an action is about: the one selected folder, or here.
    fn target_folder(&self) -> gio::File {
        let infos = self.selected_infos();
        if let [one] = infos.as_slice() {
            if is_dir(one) {
                if let Some(f) = file_of(one.upcast_ref()) {
                    return f;
                }
            }
        }
        self.location()
    }

    fn update_status(&self) {
        if self.searching.get() {
            return;
        }
        let n = self.selection.n_items();
        let sel = self.selection.selection().size();
        let mut s = format!("{n} item{}", if n == 1 { "" } else { "s" });
        if sel > 0 {
            let bytes: i64 = self
                .selected_infos()
                .iter()
                .filter(|i| !is_dir(i))
                .map(|i| i.size())
                .sum();
            s.push_str(&format!(" · {sel} selected"));
            if bytes > 0 {
                s.push_str(&format!(" ({})", glib::format_size(bytes as u64)));
            }
        }
        self.status.set_text(&s);
    }

    pub fn settings_changed(&self) {
        self.filter.changed(gtk::FilterChange::Different);
        self.folders_first.changed(gtk::SorterChange::Different);
        if let Some(a) = self
            .window
            .lookup_action("show-hidden")
            .and_downcast::<gio::SimpleAction>()
        {
            a.set_state(&self.app.settings.borrow().show_hidden.to_variant());
        }
    }

    fn update_trash_banner(&self) {
        let f = self.location();
        let here = organize::is_trash_location(&f.uri(), f.path().as_deref());
        self.trash_banner
            .set_revealed(here && !organize::trash_is_empty());
    }

    /// Asks, then deletes everything in every Trash folder for good.
    pub fn empty_trash(self: &Rc<Self>) {
        let dialog = adw::AlertDialog::new(
            Some("Empty the Trash?"),
            Some("Everything in the Trash is deleted for good. This can't be undone."),
        );
        dialog.add_responses(&[("cancel", "Cancel"), ("empty", "Empty Trash")]);
        dialog.set_response_appearance("empty", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let weak = self.weak();
        dialog.connect_response(Some("empty"), move |_, _| {
            let weak = weak.clone();
            glib::spawn_future_local(async move {
                let r = gio::spawn_blocking(organize::empty_trash).await;
                let Some(w) = weak.upgrade() else { return };
                match r {
                    Ok((n, p)) if p.is_empty() => w.toast(&format!("Deleted {n} item(s) for good")),
                    Ok((n, p)) => w.toast(&format!(
                        "Deleted {n} item(s); {} couldn't be: {}",
                        p.len(),
                        p.join("; ")
                    )),
                    Err(_) => w.toast("Emptying the Trash stopped unexpectedly"),
                }
                w.refresh_sidebar();
                w.update_trash_banner();
            });
        });
        dialog.present(Some(&self.window));
    }

    pub fn refresh_sidebar(self: &Rc<Self>) {
        sidebar::rebuild(self);
    }

    // ---------- search ----------

    fn start_search(self: &Rc<Self>, text: &str) {
        let Some(root) = self.location().path() else {
            self.toast("Search works in folders on your drives");
            return;
        };
        if let Some(c) = self.search_cancel.borrow_mut().take() {
            c.store(true, Ordering::Relaxed);
        }
        let q = Query::parse(text);
        if q.is_empty() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *self.search_cancel.borrow_mut() = Some(cancel.clone());
        *self.search_root.borrow_mut() = Some(root.clone());
        self.searching.set(true);
        self.results.remove_all();
        self.filter_model.set_model(Some(&self.results));
        self.sort_model.set_sorter(None::<&gtk::Sorter>); // best match first
        self.folder_col.set_visible(true);
        let where_ = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string());
        self.status.set_text(&format!("Searching {where_}…"));
        let opts = search::Options {
            hidden: self.app.settings.borrow().show_hidden,
            limit: 1000,
            one_filesystem: root == Path::new("/"),
        };
        let weak = self.weak();
        glib::spawn_future_local(async move {
            let c2 = cancel.clone();
            let r =
                gio::spawn_blocking(move || search::search(&[root], &q, &opts, &c2, |_| {})).await;
            let Some(w) = weak.upgrade() else { return };
            if cancel.load(Ordering::Relaxed) || !w.searching.get() {
                return;
            }
            let hits = r.unwrap_or_default();
            let infos: Vec<gio::FileInfo> = hits
                .iter()
                .filter_map(|h| make_info(&gio::File::for_path(&h.path)))
                .collect();
            w.results.extend_from_slice(&infos);
            w.status.set_text(&format!(
                "{} match{} in {where_} and below · Esc to go back",
                infos.len(),
                if infos.len() == 1 { "" } else { "es" }
            ));
        });
    }

    fn end_search(self: &Rc<Self>) {
        if let Some(c) = self.search_cancel.borrow_mut().take() {
            c.store(true, Ordering::Relaxed);
        }
        if !self.searching.get() {
            return;
        }
        self.searching.set(false);
        self.folder_col.set_visible(false);
        self.filter_model.set_model(Some(&self.dir_list));
        let ms = gtk::MultiSorter::new();
        ms.append(self.folders_first.clone());
        if let Some(s) = self.view.sorter() {
            ms.append(s);
        }
        self.sort_model.set_sorter(Some(&ms));
        self.results.remove_all();
        self.update_status();
    }

    // ---------- menus & actions ----------

    fn popup(&self, model: &gio::Menu, x: f64, y: f64) {
        let pm = gtk::PopoverMenu::from_model(Some(model));
        pm.set_parent(&self.view);
        pm.set_has_arrow(false);
        pm.set_halign(gtk::Align::Start);
        pm.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        pm.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        pm.popup();
    }

    fn item_menu(&self, x: f64, y: f64) {
        let infos = self.selected_infos();
        let one_dir = matches!(infos.as_slice(), [i] if is_dir(i));
        let m = gio::Menu::new();
        let s = gio::Menu::new();
        s.append(Some("Open"), Some("win.open"));
        if one_dir {
            s.append(Some("Open in New Window"), Some("win.open-new-window"));
            s.append(Some("Open Folder Path in Pt"), Some("win.open-in-pt"));
        }
        if self.searching.get() {
            s.append(Some("Show in Folder"), Some("win.show-in-folder"));
        }
        m.append_section(None, &s);
        let s = gio::Menu::new();
        s.append(Some("Copy Path"), Some("win.copy-item-path"));
        s.append(Some("Copy"), Some("win.copy"));
        s.append(Some("Cut"), Some("win.cut"));
        if one_dir {
            s.append(Some("Paste Into Folder"), Some("win.paste"));
        }
        m.append_section(None, &s);
        let s = gio::Menu::new();
        if infos.len() == 1 {
            s.append(Some("Rename…"), Some("win.rename"));
        }
        if one_dir {
            s.append(Some("Tidy by Type…"), Some("win.tidy"));
        }
        s.append(Some("Move to Trash"), Some("win.trash"));
        m.append_section(None, &s);
        self.popup(&m, x, y);
    }

    fn install_background_menu(self: &Rc<Self>) {
        let g = gtk::GestureClick::new();
        g.set_button(gdk::BUTTON_SECONDARY);
        let weak = self.weak();
        g.connect_pressed(move |_, _, x, y| {
            let Some(w) = weak.upgrade() else { return };
            w.selection.unselect_all();
            let m = gio::Menu::new();
            let s = gio::Menu::new();
            s.append(Some("New Folder…"), Some("win.new-folder"));
            s.append(Some("Paste"), Some("win.paste"));
            m.append_section(None, &s);
            let s = gio::Menu::new();
            s.append(Some("Open Folder Path in Pt"), Some("win.open-here-in-pt"));
            s.append(Some("Copy Folder Path"), Some("win.copy-path"));
            s.append(Some("Tidy This Folder by Type…"), Some("win.tidy"));
            s.append(Some("Find Duplicates Here…"), Some("win.dupes"));
            m.append_section(None, &s);
            w.popup(&m, x, y);
        });
        self.view.add_controller(g);
    }

    fn copy_text(&self, text: &str, quoted: bool) {
        let t = if quoted {
            shell_quote(text)
        } else {
            text.to_string()
        };
        self.window.clipboard().set_text(&t);
        self.toast(&format!("Copied {t}"));
    }

    fn open_in_pt(self: &Rc<Self>, f: &gio::File) {
        let Some(p) = f.path() else {
            self.toast("That place isn't a folder on a drive");
            return;
        };
        let custom = self.app.settings.borrow().terminal.clone();
        if let Err(e) = crate::terminal::open_in_terminal(&p, &custom) {
            self.toast(&e);
        }
    }

    fn trash_selected(self: &Rc<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let weak = self.weak();
        glib::spawn_future_local(async move {
            let p2 = paths.clone();
            let r = gio::spawn_blocking(move || {
                let mut done = Vec::new();
                let mut errs = Vec::new();
                for p in p2 {
                    match gio::File::for_path(&p).trash(gio::Cancellable::NONE) {
                        Ok(()) => done.push(p),
                        Err(e) => errs.push(format!("{}: {}", p.display(), e.message())),
                    }
                }
                (done, errs)
            })
            .await;
            let Some(w) = weak.upgrade() else { return };
            let Ok((done, errs)) = r else { return };
            if !errs.is_empty() {
                w.toast(&errs.join("; "));
            }
            if !done.is_empty() {
                let t = adw::Toast::new(&format!("{} item(s) moved to Trash", done.len()));
                t.set_button_label(Some("Undo"));
                let weak = w.weak();
                t.connect_button_clicked(move |_| {
                    let done = done.clone();
                    let weak = weak.clone();
                    glib::spawn_future_local(async move {
                        let errs = gio::spawn_blocking(move || {
                            done.iter()
                                .filter_map(|p| organize::restore_from_trash(p).err())
                                .collect::<Vec<_>>()
                        })
                        .await
                        .unwrap_or_default();
                        if let (Some(w), false) = (weak.upgrade(), errs.is_empty()) {
                            w.toast(&errs.join("; "));
                        }
                    });
                });
                w.toasts.add_toast(t);
            }
        });
    }

    async fn ask_name(
        self: &Rc<Self>,
        heading: &str,
        button: &str,
        initial: &str,
    ) -> Option<String> {
        let d = adw::AlertDialog::new(Some(heading), None);
        let e = gtk::Entry::new();
        e.set_text(initial);
        e.set_activates_default(true);
        d.set_extra_child(Some(&e));
        d.add_responses(&[("cancel", "Cancel"), ("ok", button)]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("ok"));
        d.set_close_response("cancel");
        let stem_len = crate::fuzzy::stem(initial).chars().count() as i32;
        e.grab_focus();
        e.select_region(0, if stem_len > 0 { stem_len } else { -1 });
        let r = d.choose_future(Some(&self.window)).await;
        let t = e.text().trim().to_string();
        (r == "ok" && !t.is_empty() && !t.contains('/')).then_some(t)
    }

    fn install_actions(self: &Rc<Self>) {
        let add = |name: &str, f: Act| {
            let a = gio::SimpleAction::new(name, None);
            let weak = self.weak();
            a.connect_activate(move |_, _| {
                if let Some(w) = weak.upgrade() {
                    f(&w);
                }
            });
            self.window.add_action(&a);
        };
        add("back", Box::new(|w| w.go_back()));
        add("forward", Box::new(|w| w.go_forward()));
        add(
            "up",
            Box::new(|w| {
                if let Some(p) = w.location().parent() {
                    w.navigate(&p, true);
                }
            }),
        );
        add(
            "focus-path",
            Box::new(|w| {
                w.path_entry.grab_focus();
                w.path_entry.select_region(0, -1);
            }),
        );
        add(
            "focus-search",
            Box::new(|w| {
                w.search.grab_focus();
            }),
        );
        add(
            "open",
            Box::new(|w| {
                for i in w.selected_infos() {
                    if let Some(f) = file_of(i.upcast_ref()) {
                        if is_dir(&i) {
                            w.navigate(&f, true);
                            break;
                        }
                        w.launch(&f);
                    }
                }
            }),
        );
        add(
            "open-new-window",
            Box::new(|w| {
                let f = w.target_folder();
                w.app.new_window(Some(f));
            }),
        );
        add(
            "show-in-folder",
            Box::new(|w| {
                if let Some(f) = w.selected_files().first().and_then(|f| f.parent()) {
                    w.navigate(&f, true);
                }
            }),
        );
        add(
            "open-in-pt",
            Box::new(|w| {
                let f = w.target_folder();
                w.open_in_pt(&f);
            }),
        );
        add(
            "open-here-in-pt",
            Box::new(|w| {
                let f = w.location();
                w.open_in_pt(&f);
            }),
        );
        add(
            "copy-path",
            Box::new(|w| w.copy_text(&display_location(&w.location()), false)),
        );
        add(
            "copy-item-path",
            Box::new(|w| {
                let paths: Vec<String> = w.selected_files().iter().map(display_location).collect();
                if !paths.is_empty() {
                    w.copy_text(&paths.join("\n"), false);
                }
            }),
        );
        add(
            "copy",
            Box::new(|w| {
                let files = w.selected_files();
                if files.is_empty() {
                    return;
                }
                *w.cut.borrow_mut() = None;
                w.window
                    .clipboard()
                    .set_content(Some(&gdk::ContentProvider::for_value(
                        &gdk::FileList::from_array(&files).to_value(),
                    )))
                    .ok();
                w.toast(&format!("Copied {} item(s)", files.len()));
            }),
        );
        add(
            "cut",
            Box::new(|w| {
                let files = w.selected_files();
                if files.is_empty() {
                    return;
                }
                w.window
                    .clipboard()
                    .set_content(Some(&gdk::ContentProvider::for_value(
                        &gdk::FileList::from_array(&files).to_value(),
                    )))
                    .ok();
                *w.cut.borrow_mut() = Some(files.clone());
                w.toast(&format!("Cut {} item(s): paste to move", files.len()));
            }),
        );
        add(
            "paste",
            Box::new(|w| {
                let dest = w.target_folder();
                let Some(dest) = dest.path() else { return };
                let weak = w.weak();
                let cb = w.window.clipboard();
                glib::spawn_future_local(async move {
                    let Ok(v) = cb
                        .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
                        .await
                    else {
                        if let Some(w) = weak.upgrade() {
                            w.toast("Nothing to paste");
                        }
                        return;
                    };
                    let Some(w) = weak.upgrade() else { return };
                    let Ok(list) = v.get::<gdk::FileList>() else {
                        return;
                    };
                    let files = list.files();
                    let cut = w.cut.borrow_mut().take();
                    let moving = cut
                        .map(|c| {
                            c.len() == files.len() && c.iter().zip(&files).all(|(a, b)| a.equal(b))
                        })
                        .unwrap_or(false);
                    let srcs = files.iter().filter_map(|f| f.path()).collect();
                    w.run_transfer(srcs, dest, if moving { Mode::Move } else { Mode::Copy });
                });
            }),
        );
        add("trash", Box::new(|w| w.trash_selected()));
        add("empty-trash", Box::new(|w| w.empty_trash()));
        add(
            "rename",
            Box::new(|w| {
                let infos = w.selected_infos();
                let [info] = infos.as_slice() else { return };
                let Some(f) = file_of(info.upcast_ref()) else {
                    return;
                };
                let Some(path) = f.path() else { return };
                let old = info.name().to_string_lossy().into_owned();
                let weak = w.weak();
                glib::spawn_future_local(async move {
                    let Some(w) = weak.upgrade() else { return };
                    let Some(new) = w.ask_name("Rename", "Rename", &old).await else {
                        return;
                    };
                    if new == old {
                        return;
                    }
                    let to = path.with_file_name(&new);
                    if std::fs::symlink_metadata(&to).is_ok() {
                        w.toast(&format!("{new} already exists"));
                    } else if let Err(e) = std::fs::rename(&path, &to) {
                        w.toast(&format!("Couldn't rename: {e}"));
                    }
                });
            }),
        );
        add(
            "new-folder",
            Box::new(|w| {
                let Some(dir) = w.location().path() else {
                    return;
                };
                let weak = w.weak();
                glib::spawn_future_local(async move {
                    let Some(w) = weak.upgrade() else { return };
                    let Some(name) = w.ask_name("New Folder", "Create", "New Folder").await else {
                        return;
                    };
                    if let Err(e) = std::fs::create_dir(dir.join(&name)) {
                        w.toast(&format!("Couldn't create {name}: {e}"));
                    }
                });
            }),
        );
        add(
            "tidy",
            Box::new(|w| {
                let Some(dir) = w.target_folder().path() else {
                    return;
                };
                let plan = organize::propose_by_type(&dir);
                if plan.is_empty() {
                    w.toast("Nothing to tidy here");
                } else {
                    super::preview::show(w, plan);
                }
            }),
        );
        add(
            "dupes",
            Box::new(|w| {
                if let Some(dir) = w.target_folder().path() {
                    super::preview::show_dupes(w, dir);
                }
            }),
        );
        add(
            "undo-organize",
            Box::new(|w| match w.app.undo_last() {
                Ok(m) | Err(m) => w.toast(&m),
            }),
        );
        add(
            "toggle-hidden",
            Box::new(|w| {
                let v = !w.app.settings.borrow().show_hidden;
                w.app.settings.borrow_mut().show_hidden = v;
                w.app.settings_changed();
            }),
        );

        let hidden = gio::SimpleAction::new_stateful(
            "show-hidden",
            None,
            &self.app.settings.borrow().show_hidden.to_variant(),
        );
        let weak = self.weak();
        hidden.connect_activate(move |_, _| {
            if let Some(w) = weak.upgrade() {
                let v = !w.app.settings.borrow().show_hidden;
                w.app.settings.borrow_mut().show_hidden = v;
                w.app.settings_changed();
            }
        });
        self.window.add_action(&hidden);

        let app = &self.app.app;
        for (a, keys) in [
            ("win.back", &["<Alt>Left", "BackSpace"][..]),
            ("win.forward", &["<Alt>Right"]),
            ("win.up", &["<Alt>Up"]),
            ("win.focus-path", &["<Ctrl>l"]),
            ("win.focus-search", &["<Ctrl>f"]),
            ("win.toggle-hidden", &["<Ctrl>h"]),
            ("win.rename", &["F2"]),
            ("win.trash", &["Delete"]),
            ("win.copy", &["<Ctrl>c"]),
            ("win.cut", &["<Ctrl>x"]),
            ("win.paste", &["<Ctrl>v"]),
            ("win.copy-item-path", &["<Ctrl><Shift>c"]),
            ("win.new-folder", &["<Ctrl><Shift>n"]),
            ("win.open-here-in-pt", &["<Ctrl><Alt>t"]),
        ] {
            app.set_accels_for_action(a, keys);
        }
    }
}

#[cfg(test)]
mod tests {

    use crate::transfer::unique_target;

    #[test]
    fn unique_names() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        assert_eq!(unique_target(d, "a.txt"), d.join("a.txt"));
        std::fs::write(d.join("a.txt"), "").unwrap();
        std::fs::write(d.join("a (2).txt"), "").unwrap();
        assert_eq!(unique_target(d, "a.txt"), d.join("a (3).txt"));
        std::fs::write(d.join(".bashrc"), "").unwrap();
        assert_eq!(unique_target(d, ".bashrc"), d.join(".bashrc (2)"));
    }
}
