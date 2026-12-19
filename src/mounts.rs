// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Drives: what's mounted, which physical disk each one lives on, and which
//! of them is the boot drive.
//!
//! The source of truth is `/proc/self/mountinfo`. The kernel marks that file
//! readable-with-priority (POLLPRI) the instant anything mounts or unmounts,
//! so the window watches it and refreshes the sidebar right away, with no
//! polling. Unlike GNOME Files, internal drives mounted from /etc/fstab are
//! shown even without the `x-gvfs-show` option; only pseudo filesystems,
//! loop/snap/flatpak/container mounts and bind mounts are hidden.
//!
//! "Boot drive" means every filesystem on the same physical disk(s) as `/`,
//! found by walking sysfs (partitions → disk, LVM/RAID/LUKS → the disks
//! underneath). A separate /home partition on that disk is still the boot
//! drive.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountEntry {
    pub id: u32,
    pub major: u32,
    pub minor: u32,
    /// Path inside the filesystem that is mounted here ("/" unless a bind
    /// mount or btrfs subvolume).
    pub root: String,
    pub mount_point: PathBuf,
    pub fstype: String,
    pub source: String,
    pub options: String,
}

/// Undo mountinfo's octal escapes (`\040` = space, `\011` tab, `\012`
/// newline, `\134` backslash).
pub fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 4 <= b.len() {
            let oct = std::str::from_utf8(&b[i + 1..i + 4]).unwrap_or("");
            if oct.len() == 3 && oct.bytes().all(|c| (b'0'..=b'7').contains(&c)) {
                if let Ok(v) = u8::from_str_radix(oct, 8) {
                    out.push(v);
                    i += 4;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_mountinfo(text: &str) -> Vec<MountEntry> {
    let mut v = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        let Some(dash) = f.iter().position(|x| *x == "-") else {
            continue;
        };
        if f.len() < 6 || dash + 2 >= f.len() {
            continue;
        }
        let (Ok(id), Some((maj, min))) = (f[0].parse(), f[2].split_once(':')) else {
            continue;
        };
        let (Ok(major), Ok(minor)) = (maj.parse(), min.parse()) else {
            continue;
        };
        v.push(MountEntry {
            id,
            major,
            minor,
            root: unescape(f[3]),
            mount_point: PathBuf::from(unescape(f[4])),
            options: f[5].to_string(),
            fstype: f[dash + 1].to_string(),
            source: unescape(f[dash + 2]),
        });
    }
    v
}

const NETWORK_FS: &[&str] = &[
    "nfs",
    "nfs4",
    "cifs",
    "smb3",
    "smbfs",
    "fuse.sshfs",
    "fuse.rclone",
    "9p",
    "davfs",
];

fn is_network(fstype: &str) -> bool {
    NETWORK_FS.contains(&fstype)
}

/// Mount points that are plumbing, not places people keep files.
fn hidden_mount_point(p: &Path) -> bool {
    let s = p.to_string_lossy();
    if s.starts_with("/run/media/") || s == "/run/media" {
        return false;
    }
    const PREFIXES: &[&str] = &[
        "/proc",
        "/sys",
        "/dev",
        "/run",
        "/boot",
        "/efi",
        "/snap",
        "/tmp",
        "/var/lib/snapd",
        "/var/lib/flatpak",
        "/var/lib/containers",
        "/var/lib/docker",
        "/var/lib/libvirt",
        "/var/tmp",
    ];
    if PREFIXES
        .iter()
        .any(|pre| s == *pre || s.starts_with(&format!("{pre}/")))
    {
        return true;
    }
    s.contains("/.local/share/containers/") || s.contains("/.var/app/") || s.contains("/.cache/")
}

/// Is this mount something a person would want in the sidebar?
pub fn is_user_visible(e: &MountEntry) -> bool {
    if hidden_mount_point(&e.mount_point) {
        return false;
    }
    if is_network(&e.fstype) {
        return true;
    }
    if !e.source.starts_with("/dev/") || e.source.starts_with("/dev/loop") {
        return false;
    }
    if matches!(
        e.fstype.as_str(),
        "squashfs" | "overlay" | "tmpfs" | "swap" | "iso9660"
    ) && e.source.starts_with("/dev/loop")
    {
        return false;
    }
    // Bind mounts show a subdirectory of a filesystem a second time.
    // btrfs subvolumes look the same in mountinfo but are real places.
    e.root == "/" || e.fstype == "btrfs"
}

/// The visible mounts, one per mount point (the last one wins when
/// something is mounted over something else).
pub fn visible(entries: &[MountEntry]) -> Vec<MountEntry> {
    let mut by_point: BTreeMap<PathBuf, MountEntry> = BTreeMap::new();
    for e in entries {
        if is_user_visible(e) {
            by_point.insert(e.mount_point.clone(), e.clone());
        } else {
            // A hidden mount on top hides what was there.
            by_point.remove(&e.mount_point);
        }
    }
    by_point.into_values().collect()
}

/// Where sysfs lives (a fake tree in tests).
#[derive(Clone, Debug)]
pub struct Sysfs(pub PathBuf);

impl Default for Sysfs {
    fn default() -> Self {
        Sysfs(PathBuf::from("/sys"))
    }
}

impl Sysfs {
    fn disks_of_name(&self, name: &str, depth: u32, out: &mut BTreeSet<String>) {
        if depth > 8 {
            return;
        }
        let dir = self.0.join("class/block").join(name);
        let Ok(real) = std::fs::canonicalize(&dir) else {
            return;
        };
        let mut had_slaves = false;
        if let Ok(rd) = std::fs::read_dir(real.join("slaves")) {
            for s in rd.flatten() {
                had_slaves = true;
                self.disks_of_name(&s.file_name().to_string_lossy(), depth + 1, out);
            }
        }
        if had_slaves {
            return;
        }
        if real.join("partition").exists() {
            if let Some(parent) = real.parent().and_then(|p| p.file_name()) {
                out.insert(parent.to_string_lossy().into_owned());
                return;
            }
        }
        if let Some(n) = real.file_name() {
            out.insert(n.to_string_lossy().into_owned());
        }
    }

    fn name_of_dev(&self, major: u32, minor: u32) -> Option<String> {
        let p = std::fs::canonicalize(self.0.join(format!("dev/block/{major}:{minor}"))).ok()?;
        Some(p.file_name()?.to_string_lossy().into_owned())
    }

    /// The physical disks (e.g. `nvme0n1`, `sda`) a mount lives on.
    /// Empty for network and virtual filesystems.
    pub fn physical_disks(&self, e: &MountEntry) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let name = self.name_of_dev(e.major, e.minor).or_else(|| {
            // btrfs reports an anonymous device number; ask the source node.
            if !e.source.starts_with("/dev/") {
                return None;
            }
            use std::os::unix::fs::MetadataExt;
            let rdev = std::fs::metadata(&e.source).ok()?.rdev();
            let (ma, mi) = (libc::major(rdev), libc::minor(rdev));
            self.name_of_dev(ma, mi)
        });
        if let Some(n) = name {
            self.disks_of_name(&n, 0, &mut out);
        }
        out
    }

    fn disk_attr(&self, disk: &str, attr: &str) -> Option<String> {
        std::fs::read_to_string(self.0.join("class/block").join(disk).join(attr))
            .ok()
            .map(|s| s.trim().to_string())
    }

    /// USB or marked removable (USB SSDs usually say removable=0, so the
    /// bus is checked too).
    pub fn disk_is_removable(&self, disk: &str) -> bool {
        if self.disk_attr(disk, "removable").as_deref() == Some("1") {
            return true;
        }
        std::fs::canonicalize(self.0.join("class/block").join(disk))
            .map(|p| p.to_string_lossy().contains("/usb"))
            .unwrap_or(false)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    pub mount_point: PathBuf,
    pub label: String,
    pub fstype: String,
    pub source: String,
    pub disks: BTreeSet<String>,
    pub boot: bool,
    pub removable: bool,
    pub network: bool,
}

/// Filesystem labels from /dev/disk/by-label, keyed by the real device path.
fn labels() -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir("/dev/disk/by-label") {
        for e in rd.flatten() {
            if let Ok(real) = std::fs::canonicalize(e.path()) {
                m.insert(
                    real.to_string_lossy().into_owned(),
                    e.file_name().to_string_lossy().into_owned(),
                );
            }
        }
    }
    m
}

/// udev writes "My Drive" as "My\x20Drive".
fn unhex(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.char_indices().peekable();
    let b = s.as_bytes();
    while let Some((i, c)) = it.next() {
        if c == '\\' && i + 4 <= s.len() && b.get(i + 1) == Some(&b'x') && s.is_char_boundary(i + 4)
        {
            if let Ok(v) = u8::from_str_radix(&s[i + 2..i + 4], 16) {
                out.push(v as char);
                it.next();
                it.next();
                it.next();
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn nice_label(e: &MountEntry, labels: &BTreeMap<String, String>) -> String {
    let real = std::fs::canonicalize(&e.source)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| e.source.clone());
    if let Some(l) = labels.get(&real) {
        return unhex(l);
    }
    match e.mount_point.to_str() {
        Some("/") => "System".into(),
        Some("/home") => "Home partition".into(),
        _ => e
            .mount_point
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| e.mount_point.display().to_string()),
    }
}

/// Turn mount entries into sidebar drives.
pub fn drives_from(entries: &[MountEntry], sys: &Sysfs) -> Vec<Drive> {
    let boot_disks = entries
        .iter()
        .find(|e| e.mount_point == Path::new("/"))
        .map(|e| sys.physical_disks(e))
        .unwrap_or_default();
    let labels = labels();
    let mut out: Vec<Drive> = visible(entries)
        .into_iter()
        .map(|e| {
            let disks = sys.physical_disks(&e);
            let network = is_network(&e.fstype);
            let boot =
                e.mount_point == Path::new("/") || disks.iter().any(|d| boot_disks.contains(d));
            let mp = e.mount_point.to_string_lossy();
            let removable = !boot
                && (mp.starts_with("/run/media/")
                    || mp.starts_with("/media/")
                    || disks.iter().any(|d| sys.disk_is_removable(d)));
            Drive {
                label: nice_label(&e, &labels),
                mount_point: e.mount_point.clone(),
                fstype: e.fstype.clone(),
                source: e.source.clone(),
                disks,
                boot,
                removable,
                network,
            }
        })
        .collect();
    // Boot drive first, then internal, then removable, then network.
    out.sort_by_key(|d| {
        (
            !d.boot,
            d.mount_point != Path::new("/"),
            d.removable,
            d.network,
            d.label.to_lowercase(),
        )
    });
    out
}

pub fn read_mountinfo() -> Vec<MountEntry> {
    std::fs::read_to_string("/proc/self/mountinfo")
        .map(|t| parse_mountinfo(&t))
        .unwrap_or_default()
}

/// The drives on this machine right now.
pub fn current() -> Vec<Drive> {
    drives_from(&read_mountinfo(), &Sysfs::default())
}

/// The physical disks behind `/`.
pub fn boot_disks(entries: &[MountEntry], sys: &Sysfs) -> BTreeSet<String> {
    entries
        .iter()
        .rev()
        .find(|e| e.mount_point == Path::new("/"))
        .map(|e| sys.physical_disks(e))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    const SAMPLE: &str = "\
22 1 253:0 / / rw,relatime shared:1 - xfs /dev/mapper/rl-root rw,attr2
23 22 0:21 / /proc rw,nosuid shared:12 - proc proc rw
24 22 0:22 / /sys rw,nosuid shared:2 - sysfs sysfs rw
40 22 259:2 / /boot rw,relatime shared:30 - xfs /dev/nvme0n1p2 rw
41 40 259:1 / /boot/efi rw,relatime shared:31 - vfat /dev/nvme0n1p1 rw
42 22 253:2 / /home rw,relatime shared:32 - xfs /dev/mapper/rl-home rw
50 22 8:17 / /mnt/static\\040storage rw,relatime shared:40 - ext4 /dev/sdb1 rw
51 22 8:33 / /run/media/dennis/USBSTICK rw,nosuid shared:41 - exfat /dev/sdc1 rw
52 22 7:3 / /var/lib/snapd/snap/core/1 ro shared:42 - squashfs /dev/loop3 ro
53 42 253:2 /dennis/share /srv/share rw shared:32 - xfs /dev/mapper/rl-home rw
54 22 0:60 / /mnt/nas rw shared:50 - nfs4 nas:/export rw
55 22 0:70 / /run/user/1000 rw shared:51 - tmpfs tmpfs rw
";

    #[test]
    fn parses_and_unescapes() {
        let v = parse_mountinfo(SAMPLE);
        assert_eq!(v.len(), 12);
        let s = v.iter().find(|e| e.major == 8 && e.minor == 17).unwrap();
        assert_eq!(s.mount_point, PathBuf::from("/mnt/static storage"));
        assert_eq!(s.fstype, "ext4");
        assert_eq!(s.source, "/dev/sdb1");
    }

    #[test]
    fn shows_fstab_drives_hides_plumbing() {
        let v = visible(&parse_mountinfo(SAMPLE));
        let pts: Vec<_> = v
            .iter()
            .map(|e| e.mount_point.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            pts,
            vec![
                "/",
                "/home",
                "/mnt/nas",
                "/mnt/static storage",
                "/run/media/dennis/USBSTICK"
            ]
        );
    }

    #[test]
    fn overmount_by_hidden_removes() {
        let t = "1 0 8:1 / /mnt/x rw - ext4 /dev/sda1 rw\n2 1 0:5 / /mnt/x rw - tmpfs tmpfs rw\n";
        assert!(visible(&parse_mountinfo(t)).is_empty());
    }

    /// A fake sysfs: nvme0n1 (p2, p3 under LVM dm-0/dm-1), sdb (sdb1),
    /// sdc on USB (sdc1).
    fn fake_sys() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        let mk = |p: &str| std::fs::create_dir_all(r.join(p)).unwrap();
        let file = |p: &str, s: &str| std::fs::write(r.join(p), s).unwrap();
        mk("devices/pci/nvme/nvme0n1/nvme0n1p2");
        mk("devices/pci/nvme/nvme0n1/nvme0n1p3");
        file("devices/pci/nvme/nvme0n1/nvme0n1p2/partition", "2");
        file("devices/pci/nvme/nvme0n1/nvme0n1p3/partition", "3");
        mk("devices/virtual/block/dm-0/slaves");
        mk("devices/virtual/block/dm-2/slaves");
        mk("devices/pci/ata/sdb/sdb1");
        file("devices/pci/ata/sdb/sdb1/partition", "1");
        file("devices/pci/ata/sdb/removable", "0");
        mk("devices/pci/usb2/2-1/sdc/sdc1");
        file("devices/pci/usb2/2-1/sdc/sdc1/partition", "1");
        file("devices/pci/usb2/2-1/sdc/removable", "0");
        mk("class/block");
        mk("dev/block");
        for (name, path) in [
            ("nvme0n1", "devices/pci/nvme/nvme0n1"),
            ("nvme0n1p2", "devices/pci/nvme/nvme0n1/nvme0n1p2"),
            ("nvme0n1p3", "devices/pci/nvme/nvme0n1/nvme0n1p3"),
            ("dm-0", "devices/virtual/block/dm-0"),
            ("dm-2", "devices/virtual/block/dm-2"),
            ("sdb", "devices/pci/ata/sdb"),
            ("sdb1", "devices/pci/ata/sdb/sdb1"),
            ("sdc", "devices/pci/usb2/2-1/sdc"),
            ("sdc1", "devices/pci/usb2/2-1/sdc/sdc1"),
        ] {
            symlink(r.join(path), r.join("class/block").join(name)).unwrap();
        }
        symlink(
            r.join("devices/pci/nvme/nvme0n1/nvme0n1p3"),
            r.join("devices/virtual/block/dm-0/slaves/nvme0n1p3"),
        )
        .unwrap();
        symlink(
            r.join("devices/pci/nvme/nvme0n1/nvme0n1p3"),
            r.join("devices/virtual/block/dm-2/slaves/nvme0n1p3"),
        )
        .unwrap();
        for (dev, path) in [
            ("253:0", "devices/virtual/block/dm-0"),
            ("253:2", "devices/virtual/block/dm-2"),
            ("259:2", "devices/pci/nvme/nvme0n1/nvme0n1p2"),
            ("8:17", "devices/pci/ata/sdb/sdb1"),
            ("8:33", "devices/pci/usb2/2-1/sdc/sdc1"),
        ] {
            symlink(r.join(path), r.join("dev/block").join(dev)).unwrap();
        }
        d
    }

    #[test]
    fn boot_drive_through_lvm_and_separate_home() {
        let d = fake_sys();
        let sys = Sysfs(d.path().to_path_buf());
        let entries = parse_mountinfo(SAMPLE);
        assert_eq!(
            boot_disks(&entries, &sys),
            BTreeSet::from(["nvme0n1".to_string()])
        );
        let drives = drives_from(&entries, &sys);
        let get = |p: &str| {
            drives
                .iter()
                .find(|d| d.mount_point == Path::new(p))
                .unwrap()
        };
        assert!(get("/").boot);
        assert!(
            get("/home").boot,
            "separate /home on the boot disk is still the boot drive"
        );
        assert!(!get("/mnt/static storage").boot);
        assert!(!get("/mnt/static storage").removable);
        assert!(get("/run/media/dennis/USBSTICK").removable);
        assert!(get("/mnt/nas").network && !get("/mnt/nas").boot);
        assert_eq!(drives[0].mount_point, PathBuf::from("/"));
    }

    #[test]
    fn usb_ssd_counts_as_removable() {
        let d = fake_sys();
        let sys = Sysfs(d.path().to_path_buf());
        assert!(sys.disk_is_removable("sdc"));
        assert!(!sys.disk_is_removable("sdb"));
    }

    #[test]
    fn udev_hex_labels() {
        assert_eq!(unhex("My\\x20Drive"), "My Drive");
        assert_eq!(unhex("plain"), "plain");
    }
}
