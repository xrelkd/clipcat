{
  name,
  version,
  lib,
  stdenv,
  rustPlatform,
  makeBinaryWrapper,
  installShellFiles,
  pkg-config,
  protobuf,
  dbus,
  libGL,
  libx11,
  libxcb,
  libxcursor,
  libxi,
  libxkbcommon,
  libxrandr,
  wayland,
  writableTmpDirAsHomeHook,
  completions ? null,
}:

rustPlatform.buildRustPackage {
  pname = name;
  inherit version;

  src = lib.cleanSource ./..;

  cargoLock = {
    lockFile = ../Cargo.lock;
  };

  nativeBuildInputs = [
    pkg-config
    protobuf
    installShellFiles
  ]
  ++ lib.optionals stdenv.hostPlatform.isLinux [
    makeBinaryWrapper
  ]
  ++ lib.optionals stdenv.hostPlatform.isDarwin [
    # fix following error on darwin:
    # objc/notify.h:1:9: fatal error: could not build module 'Cocoa'
    writableTmpDirAsHomeHook
  ];

  buildInputs = lib.optionals stdenv.hostPlatform.isLinux [
    dbus
    libGL
    libx11
    libxcb
    libxcursor
    libxi
    libxkbcommon
    libxrandr
    wayland
  ];

  postInstall =
    (
      if completions != null then
        ''
          mkdir -p $out/share
          cp -r --no-preserve=mode ${completions}/share/* $out/share/
        ''
      else
        ''
          for cmd in clipcatd clipcatctl clipcat-menu clipcat-notify clipcat-gui clipcat-clip; do
            installShellCompletion --cmd $cmd \
              --bash <($out/bin/$cmd completions bash) \
              --fish <($out/bin/$cmd completions fish) \
              --zsh  <($out/bin/$cmd completions zsh) \
              --nushell <($out/bin/$cmd completions nushell)
          done
        ''
    )
    + lib.optionalString stdenv.hostPlatform.isLinux ''
      if [ -f assets/desktop/clipcat-gui.desktop ]; then
        install -Dm644 assets/desktop/clipcat-gui.desktop \
          $out/share/applications/clipcat-gui.desktop
        substituteInPlace $out/share/applications/clipcat-gui.desktop \
          --replace-fail "Exec=clipcat-gui" "Exec=$out/bin/clipcat-gui"
      fi

      for size in 16 22 24 32 48 64 128 256 512; do
        icon="assets/icons/hicolor/''${size}x''${size}/apps/clipcat.png"
        if [ -f "$icon" ]; then
          install -Dm644 "$icon" \
            "$out/share/icons/hicolor/''${size}x''${size}/apps/clipcat.png"
        fi
      done

      tray_icon="assets/icons/hicolor/scalable/apps/clipcat-tray.svg"
      if [ -f "$tray_icon" ]; then
        install -Dm644 "$tray_icon" \
          "$out/share/icons/hicolor/scalable/apps/clipcat-tray.svg"
      fi
    '';

  postFixup = lib.optionalString stdenv.hostPlatform.isLinux ''
    for program in clipcatd clipcat-notify clipcat-clip; do
      wrapProgram "$out/bin/$program" \
        --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath [ wayland ]}"
    done

    wrapProgram "$out/bin/clipcat-gui" \
      --prefix LD_LIBRARY_PATH : "${
        lib.makeLibraryPath [
          libGL
          libx11
          libxcb
          libxcursor
          libxi
          libxkbcommon
          libxrandr
          wayland
        ]
      }"
  '';

  meta = with lib; {
    description = "Clipboard Manager written in Rust Programming Language";
    homepage = "https://github.com/xrelkd/clipcat";
    license = licenses.gpl3Only;
    platforms = platforms.linux ++ platforms.darwin;
    maintainers = with maintainers; [ xrelkd ];
    mainProgram = "clipcatd";
  };
}
