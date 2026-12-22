#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Run Phosphor Files's release binary and unit tests inside clean Rocky 10,
# Fedora, Arch and Debian containers, using each distribution's own GTK 4
# and libadwaita (the same way the AppImage runs), plus a GUI smoke test.
#
#   cargo build --release && cargo test --release --no-run
#   scripts/test-distros.sh            # all four
#   scripts/test-distros.sh rocky      # one
# Needs docker or podman. Results land in dist/distro-tests/<name>.log
set -uo pipefail
cd "$(dirname "$0")/.."
eng="$(command -v podman || command -v docker)"
out=dist/distro-tests; mkdir -p "$out"
bin=target/release/phosphor-fi
# The unit-test binary for the library, asked from cargo rather than guessed
# from target/release/deps (CI caches and toolchains name things differently).
libtest=$(cargo test --release --locked --no-run --message-format=json 2>/dev/null \
  | jq -r 'select(.reason=="compiler-artifact" and .profile.test and (.target.kind|index("lib"))) | .executable' | head -1)
[ -x "$bin" ] && [ -n "$libtest" ] || { echo "build first: cargo build --release && cargo test --release --no-run"; exit 1; }

ca_args=(); proxy_env=()
if [ -n "${CA_BUNDLE:-}" ]; then ca_args=(-v "$CA_BUNDLE:/ca.crt:ro"); fi
for v in HTTPS_PROXY https_proxy; do [ -n "${!v:-}" ] && proxy_env+=(-e "$v=${!v}"); done

common='
set -e
if [ -f /ca.crt ]; then
  cp /ca.crt /etc/pki/ca-trust/source/anchors/ 2>/dev/null && update-ca-trust 2>/dev/null || true
  cp /ca.crt /usr/local/share/ca-certificates/proxy.crt 2>/dev/null && update-ca-certificates >/dev/null 2>&1 || true
  cp /ca.crt /etc/ca-certificates/trust-source/anchors/ 2>/dev/null && trust extract-compat 2>/dev/null || true
fi
'
run_tests='
set +e
export XDG_RUNTIME_DIR=/tmp/xdg HOME=/tmp/home; mkdir -p -m 700 $XDG_RUNTIME_DIR $HOME/Downloads $HOME/Pictures
echo "== $(. /etc/os-release; echo $PRETTY_NAME)"
echo "== GTK $(pkg-config --modversion gtk4 2>/dev/null || rpm -q gtk4 2>/dev/null || dpkg-query -W -f="\${Version}" libgtk-4-1 2>/dev/null || pacman -Q gtk4 2>/dev/null)"
/w/phosphor-fi --version
/w/phosphor-fi --selftest | tail -4
/w/phosphor-fi --tool-schema | grep -c "\"name\""
/w/libtest --test-threads=1 -q 2>&1 | tail -3
echo "== GUI smoke test: window must stay up 8 s"
if command -v Xvfb >/dev/null; then
  Xvfb :77 -screen 0 1400x900x24 >/dev/null 2>&1 & sleep 2; export DISPLAY=:77
else
  weston --backend=headless --socket=wl-test --width=1400 --height=900 >/tmp/weston.log 2>&1 & sleep 3
  export WAYLAND_DISPLAY=wl-test GDK_BACKEND=wayland
fi
GSK_RENDERER=cairo timeout 8 /w/phosphor-fi $HOME >/tmp/gui.log 2>&1; rc=$?
if [ $rc -eq 124 ]; then echo "GUI: OK (still running after 8 s)"; else echo "GUI: FAILED rc=$rc"; tail -20 /tmp/gui.log; fi
grep -iE "critical|panicked" /tmp/gui.log | head -5
'

declare -A image setup
image[rocky]=rockylinux/rockylinux:10
setup[rocky]='dnf -y -q install epel-release dnf-plugins-core >/dev/null; dnf config-manager --set-enabled crb; dnf -y -q --setopt=strict=0 install gtk4 libadwaita weston mesa-dri-drivers which findutils pkgconf-pkg-config gtk4-devel >/dev/null'
image[fedora]=fedora:43
setup[fedora]='dnf -y -q install --skip-unavailable gtk4 libadwaita xorg-x11-server-Xvfb mesa-dri-drivers which findutils pkgconf-pkg-config gtk4-devel >/dev/null'
image[arch]=archlinux:latest
setup[arch]='pacman -Syu --noconfirm --needed gtk4 libadwaita xorg-server-xvfb mesa which pkgconf >/dev/null'
image[debian]=debian:trixie
setup[debian]='apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq libgtk-4-1 libadwaita-1-0 xvfb libgl1-mesa-dri pkgconf libgtk-4-dev >/dev/null'

targets=("$@"); [ ${#targets[@]} -eq 0 ] && targets=(rocky fedora arch debian)
for t in "${targets[@]}"; do
  echo "### $t"
  "$eng" run --rm --network host "${ca_args[@]}" "${proxy_env[@]}" \
    -v "$PWD/$bin:/w/phosphor-fi:ro" -v "$libtest:/w/libtest:ro" \
    "${image[$t]}" bash -c "$common ${setup[$t]}; $run_tests" > "$out/$t.log" 2>&1
  grep -E "^==|^Phosphor|selftest|^[0-9]+$|result|GUI:|FAILED|panicked|CRITICAL" "$out/$t.log"
done
