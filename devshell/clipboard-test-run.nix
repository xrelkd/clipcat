{
  writeShellScriptBin,
  sway,
  coreutils,
  xvfb-run,
}:
writeShellScriptBin "clipboard-test-run" ''
    set -euo pipefail

    cleanup() {
      if [ -n "''${SWAY_PID:-}" ]; then
        kill "''${SWAY_PID}" >/dev/null 2>&1 || true
        wait "''${SWAY_PID}" >/dev/null 2>&1 || true
      fi
      if [ -n "''${XDG_RUNTIME_DIR_CREATED:-}" ] && [ -d "''${XDG_RUNTIME_DIR:-}" ]; then
        rm -rf "''${XDG_RUNTIME_DIR}"
      fi
    }
    trap cleanup EXIT

    if [ -z "''${XDG_RUNTIME_DIR:-}" ]; then
      export XDG_RUNTIME_DIR="$(${coreutils}/bin/mktemp -d)"
      XDG_RUNTIME_DIR_CREATED=1
    fi
    ${coreutils}/bin/chmod 700 "''${XDG_RUNTIME_DIR}"

    # Start a headless Wayland compositor when available so Wayland clipboard tests can run.
    # X11 tests still run under xvfb-run below; tests select backend explicitly.
    if [ -z "''${WAYLAND_DISPLAY:-}" ] && command -v ${sway}/bin/sway >/dev/null 2>&1; then
      export WLR_BACKENDS=headless
      export WLR_RENDERER=pixman
      export WLR_LIBINPUT_NO_DEVICES=1
      export WAYLAND_DISPLAY=wayland-clipcat-test
      SWAY_CONF="$(${coreutils}/bin/mktemp)"
      ${coreutils}/bin/cat > "''${SWAY_CONF}" <<'CFG'
  output * mode 1024x768
  exec sleep infinity
  CFG
      ${sway}/bin/sway -c "''${SWAY_CONF}" >/tmp/clipcat-sway.log 2>&1 &
      SWAY_PID=$!
      for _ in $(${coreutils}/bin/seq 1 100); do
        if [ -S "''${XDG_RUNTIME_DIR}/''${WAYLAND_DISPLAY}" ]; then
          break
        fi
        ${coreutils}/bin/sleep 0.1
      done
    fi

    ${xvfb-run}/bin/xvfb-run --auto-servernum "$@"
''
