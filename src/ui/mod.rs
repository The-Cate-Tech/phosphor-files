// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The application: windows, preferences, and the Phosphor bus wiring.

mod preview;
mod sidebar;
mod window;

use crate::bus::{self, Command, Reply};
use crate::organize::{self, Plan};
use crate::scope::Scope;
use crate::settings::Settings;
use crate::theme::{Look, Themer};
use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::json;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};

pub use window::Win;

/// Shared by every window.
pub struct App {
    pub app: adw::Application,
    pub settings: RefCell<Settings>,
    themer: RefCell<Option<Themer>>,
    bus: RefCell<Option<bus::Server>>,
    plans_rx: RefCell<Option<mpsc::Receiver<Plan>>>,
    pub plan_status: Arc<Mutex<HashMap<String, String>>>,
    /// The windows own their controllers; a window removes itself on close.
    pub windows: RefCell<Vec<Rc<Win>>>,
    /// Kept alive so drive changes keep arriving.
    pub volume_monitor: gio::VolumeMonitor,
    _mount_watch: RefCell<Option<std::fs::File>>,
}

impl App {
    pub fn new_window(self: &Rc<Self>, location: Option<gio::File>) -> Rc<Win> {
        let loc = location.unwrap_or_else(|| {
            gio::File::for_path(dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")))
        });
        let w = Win::new(self.clone(), &loc);
        self.windows.borrow_mut().push(w.clone());
        w.window.present();
        w
    }

    fn each_window(&self, f: impl Fn(&Rc<Win>)) {
        let ws: Vec<Rc<Win>> = self.windows.borrow().clone();
        for w in &ws {
            f(w);
        }
    }

    pub fn refresh_drives(&self) {
        self.each_window(|w| w.refresh_sidebar());
    }

    pub fn apply_look(&self) {
        if let Some(t) = self.themer.borrow().as_ref() {
            t.apply(Look::from_id(&self.settings.borrow().look));
        }
    }

    pub fn save_settings(&self) {
        self.settings.borrow().save();
    }

    pub fn settings_changed(&self) {
        self.save_settings();
        self.apply_look();
        self.each_window(|w| w.settings_changed());
    }

    /// Switch the Phosphor bus on or off to match the setting.
    pub fn sync_bus(&self) -> Result<(), String> {
        let want = self.settings.borrow().allow_phosphor;
        if !want {
            self.bus.borrow_mut().take();
            return Ok(());
        }
        if self.bus.borrow().is_some() {
            return Ok(());
        }
        let (tx, rx) = mpsc::channel::<Plan>();
        let tx = Mutex::new(tx);
        let status = self.plan_status.clone();
        let counter = std::sync::atomic::AtomicU64::new(1);
        let handler: bus::Handler = Arc::new(move |cmd: Command| {
            let scope = Scope::current();
            match cmd {
                Command::ProposeOrganize { mut plan } => {
                    if plan.is_empty() {
                        return Reply::err("the plan has no moves and nothing to trash");
                    }
                    let n = counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let secs = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    plan.id = format!("p{secs}-{n}");
                    plan.source = "phosphor".into();
                    if plan.title.trim().is_empty() {
                        plan.title = "Organize".into();
                    }
                    match organize::validate(&plan, Some(&scope)) {
                        Err(problems) => Reply::err(format!(
                            "Files refused the plan:\n- {}",
                            problems.join("\n- ")
                        )),
                        Ok(checked) => {
                            status
                                .lock()
                                .unwrap()
                                .insert(plan.id.clone(), "waiting".into());
                            if tx.lock().unwrap().send(checked).is_err() {
                                return Reply::err("Files is closing");
                            }
                            Reply::ok(json!({"plan_id": plan.id, "status": "waiting",
                                "note": "Shown to the user in Phosphor Files. Nothing changes unless they press Apply."}))
                        }
                    }
                }
                Command::PlanStatus { plan_id } => match status.lock().unwrap().get(&plan_id) {
                    Some(s) => Reply::ok(json!({"plan_id": plan_id, "status": s})),
                    None => Reply::err(format!("no plan {plan_id}")),
                },
                other => bus::handle_headless(&other, &scope)
                    .unwrap_or_else(|| Reply::err("unsupported")),
            }
        });
        let server = bus::serve(handler).map_err(|e| e.to_string())?;
        *self.bus.borrow_mut() = Some(server);
        *self.plans_rx.borrow_mut() = Some(rx);
        Ok(())
    }

    /// Show a plan (from Phosphor or from Files) in the window that's in front.
    pub fn show_plan(self: &Rc<Self>, plan: Plan) {
        let win = self
            .app
            .active_window()
            .and_then(|aw| {
                self.windows
                    .borrow()
                    .iter()
                    .find(|w| w.window.upcast_ref::<gtk::Window>() == &aw)
                    .cloned()
            })
            .or_else(|| self.windows.borrow().iter().next().cloned());
        let win = win.unwrap_or_else(|| self.new_window(None));
        preview::show(&win, plan);
    }

    pub fn set_plan_status(&self, id: &str, s: &str) {
        if !id.is_empty() {
            self.plan_status
                .lock()
                .unwrap()
                .insert(id.to_string(), s.to_string());
        }
    }

    /// Undo the newest applied plan that hasn't been undone.
    pub fn undo_last(&self) -> Result<String, String> {
        let dir = organize::journal_dir();
        let j = organize::journals(&dir)
            .into_iter()
            .find(|j| !j.undone && (!j.moved.is_empty() || !j.trashed.is_empty()))
            .ok_or_else(|| "Nothing to undo".to_string())?;
        organize::undo(&j, &dir).map_err(|p| p.join("\n"))?;
        self.set_plan_status(&j.plan_id, "undone");
        Ok(format!("Undid “{}”", j.title))
    }

    fn watch_mounts(self: &Rc<Self>) {
        // The kernel flags /proc/self/mountinfo with POLLPRI on every mount
        // and unmount, so changes show up immediately.
        use std::os::fd::AsRawFd;
        if let Ok(f) = std::fs::File::open("/proc/self/mountinfo") {
            let fd = f.as_raw_fd();
            let weak = Rc::downgrade(self);
            glib_unix::unix_fd_add_local(
                fd,
                glib::IOCondition::PRI | glib::IOCondition::ERR,
                move |_, _| match weak.upgrade() {
                    Some(app) => {
                        app.refresh_drives();
                        glib::ControlFlow::Continue
                    }
                    None => glib::ControlFlow::Break,
                },
            );
            *self._mount_watch.borrow_mut() = Some(f);
        }
        // Plugged-in but not mounted (KDE doesn't automount by default).
        let weak = Rc::downgrade(self);
        let refresh = move || {
            if let Some(a) = weak.upgrade() {
                a.refresh_drives();
            }
        };
        let r = refresh.clone();
        self.volume_monitor.connect_volume_added(move |_, _| r());
        let r = refresh.clone();
        self.volume_monitor.connect_volume_removed(move |_, _| r());
        let r = refresh.clone();
        self.volume_monitor.connect_volume_changed(move |_, _| r());
        let r = refresh.clone();
        self.volume_monitor.connect_mount_added(move |_, _| r());
        self.volume_monitor
            .connect_mount_removed(move |_, _| refresh());
    }

    fn poll_plans(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let plans: Vec<Plan> = app
                .plans_rx
                .borrow()
                .as_ref()
                .map(|rx| rx.try_iter().collect())
                .unwrap_or_default();
            for p in plans {
                app.show_plan(p);
            }
            glib::ControlFlow::Continue
        });
    }
}

pub fn run(start: Option<PathBuf>) -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id(crate::APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    let state: Rc<RefCell<Option<Rc<App>>>> = Rc::new(RefCell::new(None));

    let st = state.clone();
    app.connect_startup(move |app| {
        let a = Rc::new(App {
            app: app.clone(),
            settings: RefCell::new(Settings::load()),
            themer: RefCell::new(Some(Themer::install())),
            bus: RefCell::new(None),
            plans_rx: RefCell::new(None),
            plan_status: Arc::new(Mutex::new(HashMap::new())),
            windows: RefCell::new(Vec::new()),
            volume_monitor: gio::VolumeMonitor::get(),
            _mount_watch: RefCell::new(None),
        });
        a.apply_look();
        a.watch_mounts();
        a.poll_plans();
        if let Err(e) = a.sync_bus() {
            eprintln!("phosphor-fi: Phosphor bus not started: {e}");
        }
        install_app_actions(&a);
        *st.borrow_mut() = Some(a);
    });

    let st = state.clone();
    let start2 = start.clone();
    app.connect_activate(move |_| {
        if let Some(a) = st.borrow().clone() {
            a.new_window(start2.as_ref().map(gio::File::for_path));
        }
    });
    let st = state.clone();
    app.connect_open(move |_, files, _| {
        if let Some(a) = st.borrow().clone() {
            for f in files {
                a.new_window(Some(f.clone()));
            }
        }
    });
    // Our own argv handling is done in main.rs; GTK only sees the program.
    let args: Vec<String> = match start {
        Some(p) => vec!["phosphor-fi".into(), p.to_string_lossy().into_owned()],
        None => vec!["phosphor-fi".into()],
    };
    let code = app.run_with_args(&args);
    if let Some(a) = state.borrow().as_ref() {
        a.save_settings();
    }
    code
}

fn install_app_actions(a: &Rc<App>) {
    let app = &a.app;
    let weak = Rc::downgrade(a);
    let act = gio::SimpleAction::new("new-window", None);
    act.connect_activate(move |_, _| {
        if let Some(a) = weak.upgrade() {
            a.new_window(None);
        }
    });
    app.add_action(&act);
    app.set_accels_for_action("app.new-window", &["<Ctrl>n"]);

    let weak = Rc::downgrade(a);
    let act = gio::SimpleAction::new("preferences", None);
    act.connect_activate(move |_, _| {
        if let Some(a) = weak.upgrade() {
            show_preferences(&a);
        }
    });
    app.add_action(&act);
    app.set_accels_for_action("app.preferences", &["<Ctrl>comma"]);

    let weak = Rc::downgrade(a);
    let act = gio::SimpleAction::new("about", None);
    act.connect_activate(move |_, _| {
        if let Some(a) = weak.upgrade() {
            let about = adw::AboutDialog::builder()
                .application_name("Phosphor Files")
                .application_icon(crate::APP_ID)
                .developer_name("Dennis Walter Godowsky · Cate-Tech")
                .version(env!("CARGO_PKG_VERSION"))
                .website("https://github.com/The-Cate-Tech/phosphor-files")
                .issue_url("https://github.com/The-Cate-Tech/phosphor-files/issues")
                .license_type(gtk::License::Gpl30)
                .comments("A simple file manager from the Phosphor suite. No telemetry; nothing leaves your machine.")
                .build();
            if let Some(w) = a.app.active_window() {
                about.present(Some(&w));
            }
        }
    });
    app.add_action(&act);

    let weak = Rc::downgrade(a);
    let act = gio::SimpleAction::new("quit", None);
    act.connect_activate(move |_, _| {
        if let Some(a) = weak.upgrade() {
            a.app.quit();
        }
    });
    app.add_action(&act);
    app.set_accels_for_action("app.quit", &["<Ctrl>q"]);
}

fn show_preferences(a: &Rc<App>) {
    let dlg = adw::PreferencesDialog::new();
    dlg.set_title("Preferences");
    let page = adw::PreferencesPage::new();

    let look = adw::PreferencesGroup::new();
    look.set_title("Look");
    let look_row = adw::ComboRow::new();
    look_row.set_title("Style");
    look_row.set_model(Some(&gtk::StringList::new(&["Phosphor Modern", "System"])));
    look_row.set_selected(if a.settings.borrow().look == "system" {
        1
    } else {
        0
    });
    let weak = Rc::downgrade(a);
    look_row.connect_selected_notify(move |r| {
        if let Some(a) = weak.upgrade() {
            a.settings.borrow_mut().look = if r.selected() == 1 {
                "system"
            } else {
                "modern"
            }
            .into();
            a.settings_changed();
        }
    });
    look.add(&look_row);
    page.add(&look);

    let files = adw::PreferencesGroup::new();
    files.set_title("Files");
    let hidden = adw::SwitchRow::new();
    hidden.set_title("Show hidden files");
    hidden.set_subtitle("Names starting with a dot. Ctrl+H switches this from the window.");
    hidden.set_active(a.settings.borrow().show_hidden);
    let weak = Rc::downgrade(a);
    hidden.connect_active_notify(move |r| {
        if let Some(a) = weak.upgrade() {
            a.settings.borrow_mut().show_hidden = r.is_active();
            a.settings_changed();
        }
    });
    files.add(&hidden);
    let ff = adw::SwitchRow::new();
    ff.set_title("Folders before files");
    ff.set_active(a.settings.borrow().folders_first);
    let weak = Rc::downgrade(a);
    ff.connect_active_notify(move |r| {
        if let Some(a) = weak.upgrade() {
            a.settings.borrow_mut().folders_first = r.is_active();
            a.settings_changed();
        }
    });
    files.add(&ff);
    let term = adw::EntryRow::new();
    term.set_title("Terminal if Pt isn't installed (e.g. konsole --workdir)");
    term.set_text(&a.settings.borrow().terminal);
    let weak = Rc::downgrade(a);
    term.connect_changed(move |e| {
        if let Some(a) = weak.upgrade() {
            a.settings.borrow_mut().terminal = e.text().to_string();
            a.save_settings();
        }
    });
    files.add(&term);
    page.add(&files);

    let ph = adw::PreferencesGroup::new();
    ph.set_title("Phosphor");
    let folders = crate::scope::default_boot_folders()
        .iter()
        .map(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(", ");
    ph.set_description(Some(&format!(
        "Phosphor can search, find duplicates and propose moves on every drive except the boot drive, where it can only use {folders}. \
         It can never delete permanently, and nothing moves until you press Apply. The link is a private local socket; nothing goes on the network."
    )));
    let allow = adw::SwitchRow::new();
    allow.set_title("Let Phosphor use Files");
    allow.set_active(a.settings.borrow().allow_phosphor);
    let weak = Rc::downgrade(a);
    let dlg_weak = dlg.downgrade();
    allow.connect_active_notify(move |r| {
        if let Some(a) = weak.upgrade() {
            a.settings.borrow_mut().allow_phosphor = r.is_active();
            a.save_settings();
            if let Err(e) = a.sync_bus() {
                if let Some(d) = dlg_weak.upgrade() {
                    d.add_toast(adw::Toast::new(&format!("Couldn't start: {e}")));
                }
                r.set_active(false);
            }
        }
    });
    ph.add(&allow);
    page.add(&ph);

    dlg.add(&page);
    if let Some(w) = a.app.active_window() {
        dlg.present(Some(&w));
    }
}

/// `'it'\''s'` style quoting, so a pasted path works in any shell.
pub fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+,:@%".contains(c))
    {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::shell_quote;

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("/mnt/data/movies"), "/mnt/data/movies");
        assert_eq!(shell_quote("/mnt/My Drive"), "'/mnt/My Drive'");
        assert_eq!(shell_quote("/x/Dad's photos"), "'/x/Dad'\\''s photos'");
    }
}
