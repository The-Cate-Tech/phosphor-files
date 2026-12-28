// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The organize preview (nothing moves until you press Apply) and the
//! duplicate finder.

use super::Win;
use crate::dupes;
use crate::organize::{self, Plan};
use adw::prelude::*;
use gtk::{gio, glib};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const MAX_ROWS: usize = 400;

fn short(p: &Path) -> String {
    let home = dirs::home_dir().unwrap_or_default();
    match p.strip_prefix(&home) {
        Ok(r) if !home.as_os_str().is_empty() => format!("~/{}", r.display()),
        _ => p.display().to_string(),
    }
}

fn name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

fn dialog(title: &str, body: &impl IsA<gtk::Widget>, bottom: Option<&gtk::Widget>) -> adw::Dialog {
    let d = adw::Dialog::new();
    d.set_title(title);
    d.set_content_width(760);
    d.set_content_height(620);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
    let clamp = adw::Clamp::new();
    clamp.set_maximum_size(720);
    clamp.set_child(Some(body));
    clamp.set_margin_start(12);
    clamp.set_margin_end(12);
    clamp.set_margin_top(14);
    clamp.set_margin_bottom(12);
    scroll.set_child(Some(&clamp));
    tv.set_content(Some(&scroll));
    if let Some(b) = bottom {
        tv.add_bottom_bar(b);
    }
    d.set_child(Some(&tv));
    d
}

/// Show a plan. Phosphor's plans were checked against the scope when they
/// arrived; every plan is checked again when you press Apply, because the
/// files may have changed in between.
pub fn show(win: &Rc<Win>, plan: Plan) {
    let from_phosphor = plan.source == "phosphor";
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let who = gtk::Label::new(Some(&if from_phosphor {
        "Proposed by Phosphor. Nothing has changed yet: look it over, then Apply or Cancel. Files never overwrites, and Undo puts everything back.".to_string()
    } else {
        "Nothing has changed yet. Files never overwrites, and Undo puts everything back."
            .to_string()
    }));
    who.set_wrap(true);
    who.set_xalign(0.0);
    who.add_css_class("dim-label");
    body.append(&who);

    let fence = from_phosphor.then(crate::scope::Scope::current);
    let problems = organize::validate(&plan, fence.as_ref()).err();
    if let Some(p) = &problems {
        let l = gtk::Label::new(Some(&format!(
            "Files can't apply this as it stands:\n• {}",
            p.join("\n• ")
        )));
        l.set_wrap(true);
        l.set_xalign(0.0);
        l.add_css_class("error");
        body.append(&l);
    }

    if !plan.moves.is_empty() {
        let g = adw::PreferencesGroup::new();
        g.set_title(&format!(
            "Move {} item{}",
            plan.moves.len(),
            if plan.moves.len() == 1 { "" } else { "s" }
        ));
        for m in plan.moves.iter().take(MAX_ROWS) {
            let r = adw::ActionRow::new();
            r.set_title(&glib::markup_escape_text(&name(&m.from)));
            let dest = if name(&m.to) == name(&m.from) {
                format!(
                    "{}  →  {}",
                    short(m.from.parent().unwrap_or(Path::new("/"))),
                    short(m.to.parent().unwrap_or(Path::new("/")))
                )
            } else {
                format!("{}  →  {}", short(&m.from), short(&m.to))
            };
            r.set_subtitle(&glib::markup_escape_text(&dest));
            r.add_prefix(&gtk::Image::from_icon_name("go-next-symbolic"));
            g.add(&r);
        }
        if plan.moves.len() > MAX_ROWS {
            let r = adw::ActionRow::new();
            r.set_title(&format!("…and {} more", plan.moves.len() - MAX_ROWS));
            g.add(&r);
        }
        body.append(&g);
    }
    if !plan.trash.is_empty() {
        let g = adw::PreferencesGroup::new();
        g.set_title(&format!(
            "Send {} item{} to Trash",
            plan.trash.len(),
            if plan.trash.len() == 1 { "" } else { "s" }
        ));
        g.set_description(Some(
            "Trash, not deleted: Undo or the Trash folder brings them back.",
        ));
        for t in plan.trash.iter().take(MAX_ROWS) {
            let r = adw::ActionRow::new();
            r.set_title(&glib::markup_escape_text(&name(t)));
            r.set_subtitle(&glib::markup_escape_text(&short(
                t.parent().unwrap_or(Path::new("/")),
            )));
            let i = gtk::Image::from_icon_name("user-trash-symbolic");
            i.add_css_class("warning");
            r.add_prefix(&i);
            g.add(&r);
        }
        body.append(&g);
    }

    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.set_halign(gtk::Align::End);
    bar.set_margin_top(8);
    bar.set_margin_bottom(8);
    bar.set_margin_end(12);
    let cancel = gtk::Button::with_label("Cancel");
    let apply = gtk::Button::with_label("Apply");
    apply.add_css_class("suggested-action");
    apply.set_sensitive(problems.is_none());
    bar.append(&cancel);
    bar.append(&apply);

    let d = dialog(&plan.title, &body, Some(bar.upcast_ref()));
    let decided = Rc::new(std::cell::Cell::new(false));

    let dw = d.downgrade();
    let dec = decided.clone();
    let app = win.app.clone();
    let id = plan.id.clone();
    cancel.connect_clicked(move |_| {
        dec.set(true);
        app.set_plan_status(&id, "cancelled");
        if let Some(d) = dw.upgrade() {
            d.close();
        }
    });
    let app = win.app.clone();
    let id = plan.id.clone();
    let dec = decided.clone();
    d.connect_closed(move |_| {
        if !dec.get() {
            app.set_plan_status(&id, "cancelled");
        }
    });

    let dw = d.downgrade();
    let weak = Rc::downgrade(win);
    let dec = decided.clone();
    apply.connect_clicked(move |b| {
        b.set_sensitive(false);
        dec.set(true);
        let plan = plan.clone();
        let weak = weak.clone();
        let dw = dw.clone();
        glib::spawn_future_local(async move {
            let scope = if plan.source == "phosphor" {
                Some(crate::scope::Scope::current())
            } else {
                None
            };
            let p2 = plan.clone();
            let r = gio::spawn_blocking(move || match organize::validate(&p2, scope.as_ref()) {
                Ok(checked) => Ok(organize::apply(&checked, &organize::journal_dir())),
                Err(p) => Err(p),
            })
            .await;
            if let Some(d) = dw.upgrade() {
                d.close();
            }
            let Some(w) = weak.upgrade() else { return };
            match r {
                Ok(Ok(j)) => {
                    w.app.set_plan_status(
                        &plan.id,
                        if j.error.is_some() {
                            "partly applied"
                        } else {
                            "applied"
                        },
                    );
                    let msg = match &j.error {
                        None => format!(
                            "“{}”: moved {}, trashed {}",
                            j.title,
                            j.moved.len(),
                            j.trashed.len()
                        ),
                        Some(e) => format!("Stopped part-way: {e}"),
                    };
                    let t = adw::Toast::new(&msg);
                    t.set_timeout(10);
                    t.set_button_label(Some("Undo"));
                    let weak = Rc::downgrade(&w);
                    t.connect_button_clicked(move |_| {
                        let j = j.clone();
                        let weak = weak.clone();
                        glib::spawn_future_local(async move {
                            let j2 = j.clone();
                            let r = gio::spawn_blocking(move || {
                                organize::undo(&j2, &organize::journal_dir())
                            })
                            .await;
                            if let Some(w) = weak.upgrade() {
                                w.app.set_plan_status(&j.plan_id, "undone");
                                match r {
                                    Ok(Ok(())) => w.toast("Put back"),
                                    Ok(Err(p)) => w.toast(&p.join("; ")),
                                    Err(_) => {}
                                }
                            }
                        });
                    });
                    w.toasts_add(t);
                }
                Ok(Err(p)) => {
                    w.app.set_plan_status(&plan.id, "failed");
                    w.toast(&format!("Not applied: {}", p.join("; ")));
                }
                Err(_) => w.toast("Apply stopped unexpectedly"),
            }
        });
    });
    d.present(Some(&win.window));
}

/// Find duplicates under `dir`, list them, and offer a cleanup plan that
/// keeps one copy of each (which you then see in the preview).
pub fn show_dupes(win: &Rc<Win>, dir: PathBuf) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let status = gtk::Label::new(Some(&format!("Looking for duplicates in {}…", short(&dir))));
    status.set_xalign(0.0);
    status.set_wrap(true);
    let spinner = gtk::Spinner::new();
    spinner.start();
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    top.append(&spinner);
    top.append(&status);
    body.append(&top);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.append(&list);

    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.set_halign(gtk::Align::End);
    bar.set_margin_top(8);
    bar.set_margin_bottom(8);
    bar.set_margin_end(12);
    let propose = gtk::Button::with_label("Propose Cleanup…");
    propose.set_tooltip_text(Some("Keep the first copy of each, send the rest to Trash: you'll see the plan before anything happens"));
    propose.add_css_class("suggested-action");
    propose.set_sensitive(false);
    bar.append(&propose);

    let d = dialog("Duplicates", &body, Some(bar.upcast_ref()));
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    d.connect_closed(move |_| c2.store(true, Ordering::Relaxed));
    d.present(Some(&win.window));

    let hidden = win.app.settings.borrow().show_hidden;
    let weak = Rc::downgrade(win);
    let dw = d.downgrade();
    glib::spawn_future_local(async move {
        let c3 = cancel.clone();
        let roots = vec![dir.clone()];
        let groups = gio::spawn_blocking(move || {
            dupes::find(
                &roots,
                &dupes::Options {
                    min_size: 1,
                    hidden,
                },
                &c3,
                |_| {},
            )
        })
        .await
        .unwrap_or_default();
        if cancel.load(Ordering::Relaxed) || dw.upgrade().is_none() {
            return;
        }
        spinner.stop();
        spinner.set_visible(false);
        let wasted: u64 = groups.iter().map(|g| g.wasted()).sum();
        if groups.is_empty() {
            status.set_text("No duplicates found.");
            return;
        }
        status.set_text(&format!(
            "{} set{} of identical files · {} could be freed. Matched by contents (BLAKE3), not by name.",
            groups.len(),
            if groups.len() == 1 { "" } else { "s" },
            glib::format_size(wasted)
        ));
        for g in groups.iter().take(200) {
            let grp = adw::PreferencesGroup::new();
            grp.set_title(&glib::markup_escape_text(&format!(
                "{} — {} × {}",
                name(&g.paths[0]),
                g.paths.len(),
                glib::format_size(g.size)
            )));
            for (i, p) in g.paths.iter().enumerate() {
                let r = adw::ActionRow::new();
                r.set_title(&glib::markup_escape_text(&short(p)));
                if i == 0 {
                    r.set_subtitle("kept by Propose Cleanup");
                }
                let open = gtk::Button::from_icon_name("folder-open-symbolic");
                open.add_css_class("flat");
                open.set_valign(gtk::Align::Center);
                open.set_tooltip_text(Some("Show in folder"));
                let weak = weak.clone();
                let parent = p.parent().map(Path::to_path_buf);
                open.connect_clicked(move |_| {
                    if let (Some(w), Some(par)) = (weak.upgrade(), parent.as_ref()) {
                        w.navigate(&gio::File::for_path(par), true);
                    }
                });
                r.add_suffix(&open);
                grp.add(&r);
            }
            list.append(&grp);
        }
        propose.set_sensitive(true);
        let weak = weak.clone();
        let dw = dw.clone();
        propose.connect_clicked(move |_| {
            let Some(w) = weak.upgrade() else { return };
            let plan = Plan {
                id: String::new(),
                title: "Clean up duplicates".into(),
                source: "fi".into(),
                moves: vec![],
                trash: groups
                    .iter()
                    .flat_map(|g| g.paths.iter().skip(1).cloned())
                    .collect(),
            };
            if let Some(d) = dw.upgrade() {
                d.close();
            }
            show(&w, plan);
        });
    });
}
