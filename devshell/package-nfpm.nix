{
  name,
  version,
  lib,
  nfpm,
  clipcat-distro,
  pkgs,
  stdenv,
  packager ? "deb",
  arch ? "amd64",
}:

let
  nfpmConfig = pkgs.replaceVars ./nfpm.yaml {
    NAME = name;
    VERSION = version;
    ARCH = arch;
  };
in
stdenv.mkDerivation {
  pname = "${name}-${packager}";
  inherit version;

  nativeBuildInputs = [ nfpm ];

  dontUnpack = true;
  dontConfigure = true;
  dontBuild = true;

  installPhase = ''
    runHook preInstall

    staging=$(mktemp -d)
    mkdir -p "$staging/usr/bin"
    mkdir -p "$staging/usr/share/bash-completion/completions"
    mkdir -p "$staging/usr/share/fish/vendor_completions.d"
    mkdir -p "$staging/usr/share/zsh/site-functions"
    mkdir -p "$staging/usr/share/nushell/vendor/autoload"
    mkdir -p "$staging/usr/share/applications"
    mkdir -p "$staging/usr/share/icons/hicolor/scalable/apps"

    for cmd in clipcatd clipcatctl clipcat-menu clipcat-notify clipcat-clip clipcat-gui; do
      cp ${clipcat-distro}/bin/$cmd "$staging/usr/bin/"
      cp "${clipcat-distro}/share/bash-completion/completions/$cmd.bash" "$staging/usr/share/bash-completion/completions/"
      cp "${clipcat-distro}/share/fish/vendor_completions.d/$cmd.fish" "$staging/usr/share/fish/vendor_completions.d/"
      cp "${clipcat-distro}/share/zsh/site-functions/_$cmd" "$staging/usr/share/zsh/site-functions/"
      cp "${clipcat-distro}/share/nushell/vendor/autoload/$cmd.nu" "$staging/usr/share/nushell/vendor/autoload/"
    done

    cp ${clipcat-distro}/share/applications/clipcat-gui.desktop "$staging/usr/share/applications/"
    cp ${clipcat-distro}/share/icons/hicolor/scalable/apps/clipcat-tray.svg \
      "$staging/usr/share/icons/hicolor/scalable/apps/"

    for size in 16 22 24 32 48 64 128 256 512; do
      mkdir -p "$staging/usr/share/icons/hicolor/''${size}x''${size}/apps"
      cp "${clipcat-distro}/share/icons/hicolor/''${size}x''${size}/apps/clipcat.png" \
        "$staging/usr/share/icons/hicolor/''${size}x''${size}/apps/"
    done

    mkdir -p $out
    cd "$staging"
    nfpm package -f ${nfpmConfig} --packager ${packager} --target "$out"

    runHook postInstall
  '';

  meta = with lib; {
    description = "Clipboard manager written in Rust Programming Language (${packager} package)";
    homepage = "https://github.com/xrelkd/clipcat";
    license = licenses.gpl3Only;
    platforms = platforms.linux;
    maintainers = with maintainers; [ xrelkd ];
  };
}
