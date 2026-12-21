{
  name,
  version,
  lib,
  stdenv,
  rustPlatform,
  makeBinaryWrapper,
  pkg-config,
  protobuf,
  installShellFiles,
  dbus,
  libGL,
  libxkbcommon,
  wayland,
  libx11,
  libxcursor,
  libxi,
  libxrandr,
  libxcb,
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
  ];

  buildInputs = lib.optionals stdenv.hostPlatform.isLinux [
    dbus
    libGL
    libxkbcommon
    wayland
    libx11
    libxcursor
    libxi
    libxrandr
    libxcb
  ];

  checkFlags = [
    # Some test cases interact with X11, skip them
    "--skip=test_x11_clipboard"
    "--skip=test_x11_primary"
  ];

  postInstall =
    (
      if completions != null then
        ''
          mkdir -p $out/share
          cp -r ${completions}/share/* $out/share/
        ''
      else
        ''
          for cmd in clipcatd clipcatctl clipcat-menu clipcat-notify clipcat-gui; do
            installShellCompletion --cmd $cmd \
              --bash <($out/bin/$cmd completions bash) \
              --fish <($out/bin/$cmd completions fish) \
              --zsh  <($out/bin/$cmd completions zsh)
          done
        ''
    )
    + ''
      install -Dm644 assets/desktop/clipcat-gui.desktop \
        $out/share/applications/clipcat-gui.desktop

      for size in 16 22 24 32 48 64 128 256 512; do
        install -Dm644 "assets/icons/hicolor/''${size}x''${size}/apps/clipcat.png" \
          "$out/share/icons/hicolor/''${size}x''${size}/apps/clipcat.png"
      done

      install -Dm644 assets/icons/hicolor/scalable/apps/clipcat-tray.svg \
        $out/share/icons/hicolor/scalable/apps/clipcat-tray.svg
    '';

  postFixup = lib.optionalString stdenv.hostPlatform.isLinux ''
    for program in clipcatd clipcat-notify; do
      wrapProgram "$out/bin/$program" \
        --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath [ wayland ]}"
    done

    wrapProgram $out/bin/clipcat-gui \
      --prefix LD_LIBRARY_PATH : "${
        lib.makeLibraryPath [
          libGL
          libxkbcommon
          wayland
          libx11
          libxcursor
          libxi
          libxrandr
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
