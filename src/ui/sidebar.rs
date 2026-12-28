// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The sidebar: places, then every drive (rebuilt the moment anything
//! mounts or unmounts), then drives that are plugged in but not mounted.

use super::Win;
use crate::mounts;
use adw::prelude::*;
use gtk::{gio, glib};
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn heading(text: &str) -> gtk::ListBoxRow {
    let l = gtk::Label::new(Some(text));
    l.add_css_class("heading");
    l.add_css_class("dim-label");
    l.set_xalign(0.0);
    let r = gtk::ListBoxRow::new();
    r.set_child(Some(&l));
    r.set_activatable(false);
    r.set_selectable(false);
    r
}

fn row(
    icon: &str,
    title: &str,
    subtitle: Option<&str>,
    tooltip: &str,
) -> (gtk::ListBoxRow, gtk::Box) {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    b.set_margin_start(6);
    b.set_margin_end(4);
    b.set_margin_top(4);
    b.set_margin_bottom(4);
    b.append(&gtk::Image::from_icon_name(icon));
    let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
    text.set_hexpand(true);
    let t = gtk::Label::new(Some(title));
    t.set_xalign(0.0);
    t.set_ellipsize(gtk::pango::EllipsizeMode::End);
    text.append(&t);
    if let Some(s) = subtitle {
        let s = gtk::Label::new(Some(s));
        s.set_xalign(0.0);
        s.add_css_class("caption");
        s.add_css_class("dim-label");
        s.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        text.append(&s);
    }
    b.append(&text);
    let r = gtk::ListBoxRow::new();
    r.set_child(Some(&b));
    r.set_tooltip_text(Some(tooltip));
    (r, b)
}

fn free_space(p: &Path) -> Option<String> {
    let info = gio::File::for_path(p)
        .query_filesystem_info("filesystem::free,filesystem::size", gio::Cancellable::NONE)
        .ok()?;
    let free = info.attribute_uint64("filesystem::free");
    let size = info.attribute_uint64("filesystem::size");
    (size > 0).then(|| {
        format!(
            "{} free of {}",
            glib::format_size(free),
            glib::format_size(size)
        )
    })
}

/// Unmount (or eject) the drive at `mp`.
fn eject(win: &Rc<Win>, mp: PathBuf) {
    let file = gio::File::for_path(&mp);
    let w = Rc::downgrade(win);
    let mount = match file.find_enclosing_mount(gio::Cancellable::NONE) {
        Ok(m) => m,
        Err(_) => {
            // Not managed by GVfs (an fstab drive): ask udisks directly.
            let out = std::process::Command::new("udisksctl")
                .args(["unmount", "--block-device"])
                .arg(
                    mounts::current()
                        .into_iter()
                        .find(|d| d.mount_point == mp)
                        .map(|d| d.source)
                        .unwrap_or_default(),
                )
                .output();
            if let Some(win) = w.upgrade() {
                match out {
                    Ok(o) if o.status.success() => win.toast("Unmounted"),
                    Ok(o) => win.toast(&String::from_utf8_lossy(&o.stderr)),
                    Err(e) => win.toast(&format!("couldn't unmount: {e}")),
                }
            }
            return;
        }
    };
    let op = gtk::MountOperation::new(Some(&win.window));
    let done = move |r: Result<(), glib::Error>| {
        if let Some(win) = w.upgrade() {
            match r {
                Ok(()) => win.toast("Safe to remove"),
                Err(e) => win.toast(&format!("Couldn't eject: {}", e.message())),
            }
        }
    };
    if mount.can_eject() {
        mount.eject_with_operation(
            gio::MountUnmountFlags::NONE,
            Some(&op),
            gio::Cancellable::NONE,
            done,
        );
    } else {
        mount.unmount_with_operation(
            gio::MountUnmountFlags::NONE,
            Some(&op),
            gio::Cancellable::NONE,
            done,
        );
    }
}

fn display(f: &gio::File) -> String {
    super::window::display_location(f)
}

pub enum Target {
    None,
    Place(gio::File),
    Volume(gio::Volume),
}

/// Mount a plugged-in drive, then open it.
pub fn mount_volume(win: &Rc<Win>, v: &gio::Volume) {
    let w = Rc::downgrade(win);
    let op = gtk::MountOperation::new(Some(&win.window));
    let v2 = v.clone();
    v.mount(
        gio::MountMountFlags::NONE,
        Some(&op),
        gio::Cancellable::NONE,
        move |res| {
            let Some(win) = w.upgrade() else { return };
            match res {
                Err(e) => win.toast(&format!("Couldn't mount: {}", e.message())),
                Ok(()) => {
                    if let Some(m) = v2.get_mount() {
                        win.navigate(&m.root(), true);
                    }
                }
            }
        },
    );
}

pub fn rebuild(win: &Rc<Win>) {
    let list = &win.sidebar;
    while let Some(c) = list.first_child() {
        list.remove(&c);
    }
    let mut targets: Vec<Target> = Vec::new();
    let mut push = |r: gtk::ListBoxRow, target: Target| {
        list.append(&r);
        targets.push(target);
    };

    push(heading("Places"), Target::None);
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    let places: Vec<(&str, &str, Option<PathBuf>)> = vec![
        ("user-home-symbolic", "Home", Some(home.clone())),
        (
            "folder-download-symbolic",
            "Downloads",
            dirs::download_dir(),
        ),
        (
            "folder-documents-symbolic",
            "Documents",
            dirs::document_dir(),
        ),
        ("folder-pictures-symbolic", "Pictures", dirs::picture_dir()),
        ("folder-videos-symbolic", "Videos", dirs::video_dir()),
        ("folder-music-symbolic", "Music", dirs::audio_dir()),
    ];
    for (icon, name, p) in places {
        if let Some(p) = p.filter(|p| p.is_dir() && (name == "Home" || p != &home)) {
            let (r, _) = row(icon, name, None, &p.display().to_string());
            push(r, Target::Place(gio::File::for_path(&p)));
        }
    }
    // trash:/// needs GVfs; without it, open the Trash folder itself.
    let trash = gio::File::for_uri("trash:///");
    let trash = if trash.query_file_type(gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE)
        == gio::FileType::Directory
    {
        trash
    } else {
        gio::File::for_path(
            dirs::data_local_dir()
                .unwrap_or_default()
                .join("Trash/files"),
        )
    };
    let trash_icon = if crate::organize::trash_is_empty() {
        "user-trash-symbolic"
    } else {
        "user-trash-full-symbolic"
    };
    let (r, _) = row(trash_icon, "Trash", None, &display(&trash));
    push(r, Target::Place(trash));

    push(heading("Drives"), Target::None);
    for d in mounts::current() {
        let icon = if d.network {
            "folder-remote-symbolic"
        } else if d.removable {
            "drive-removable-media-symbolic"
        } else {
            "drive-harddisk-symbolic"
        };
        let mut sub = d.mount_point.display().to_string();
        if !d.network {
            if let Some(f) = free_space(&d.mount_point) {
                sub = format!("{sub} · {f}");
            }
        }
        let tip = format!(
            "{} ({}, {}){}",
            d.mount_point.display(),
            d.fstype,
            d.source,
            if d.boot {
                "\nBoot drive: Phosphor may only use Downloads, Pictures, Videos and Documents here."
            } else {
                ""
            }
        );
        let (r, b) = row(icon, &d.label, Some(&sub), &tip);
        if d.boot {
            let badge = gtk::Label::new(Some("BOOT"));
            badge.add_css_class("fi-boot-badge");
            badge.add_css_class("caption");
            badge.set_valign(gtk::Align::Center);
            badge.set_tooltip_text(Some("Boot drive"));
            b.append(&badge);
        }
        if d.removable || d.network {
            let ej = gtk::Button::from_icon_name("media-eject-symbolic");
            ej.add_css_class("flat");
            ej.set_valign(gtk::Align::Center);
            ej.set_tooltip_text(Some("Unmount / eject"));
            let w = Rc::downgrade(win);
            let mp = d.mount_point.clone();
            ej.connect_clicked(move |_| {
                if let Some(win) = w.upgrade() {
                    eject(&win, mp.clone());
                }
            });
            b.append(&ej);
        }
        push(r, Target::Place(gio::File::for_path(&d.mount_point)));
    }

    // Plugged in, not mounted: click to mount.
    let vols: Vec<gio::Volume> = win
        .app
        .volume_monitor
        .volumes()
        .into_iter()
        .filter(|v| v.get_mount().is_none() && v.can_mount())
        .collect();
    if !vols.is_empty() {
        push(heading("Not mounted"), Target::None);
        for v in vols {
            let (r, _) = row(
                "drive-removable-media-symbolic",
                &v.name(),
                Some("Click to mount"),
                "Mount this drive",
            );
            r.add_css_class("fi-dim");
            push(r, Target::Volume(v));
        }
    }
    *win.sidebar_targets.borrow_mut() = targets;
}
