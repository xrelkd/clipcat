{
  name,
  version,
  lib,
  stdenv,
  rustPlatform,
  installShellFiles,
  pkg-config,
  protobuf,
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

  cargoBuildFlags = [
    "--workspace"
  ];

  nativeBuildInputs = [
    pkg-config
    installShellFiles
    protobuf
  ];

  buildInputs = lib.optionals stdenv.hostPlatform.isLinux [
    dbus
    libxkbcommon
    wayland
    libx11
    libxcursor
    libxi
    libxrandr
    libxcb
  ];

  doCheck = false;

  postInstall =
    if completions != null then
      ''
        mkdir -p $out/share
        cp -r ${completions}/share/* $out/share/
      ''
    else
      ''
        for cmd in clipcatd clipcatctl clipcat-menu clipcat-notify clipcat-tray; do
          installShellCompletion --cmd $cmd \
            --bash <($out/bin/$cmd completions bash) \
            --fish <($out/bin/$cmd completions fish) \
            --zsh  <($out/bin/$cmd completions zsh)
        done
      '';

  meta = with lib; {
    description = "Clipboard Manager written in Rust Programming Language (statically linked)";
    homepage = "https://github.com/xrelkd/clipcat";
    license = licenses.gpl3Only;
    platforms = platforms.linux;
    maintainers = with maintainers; [ xrelkd ];
    mainProgram = "clipcatd";
  };
}
