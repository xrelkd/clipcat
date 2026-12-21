{
  name,
  version,
  lib,
  nfpm,
  clipcat-static,
  clipcat-gui ? null,
  pkgs,
  stdenv,
  packager ? "deb",
  arch ? "amd64",
}:

let
  includeGui = clipcat-gui != null;
  nfpmConfig = pkgs.replaceVars (if includeGui then ./nfpm.yaml else ./nfpm-cli-only.yaml) {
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

    cp ${clipcat-static}/bin/clipcatd       "$staging/usr/bin/"
    cp ${clipcat-static}/bin/clipcatctl     "$staging/usr/bin/"
    cp ${clipcat-static}/bin/clipcat-menu   "$staging/usr/bin/"
    cp ${clipcat-static}/bin/clipcat-notify "$staging/usr/bin/"

    for cmd in clipcatd clipcatctl clipcat-menu clipcat-notify; do
      cp "${clipcat-static}/share/bash-completion/completions/$cmd.bash" "$staging/usr/share/bash-completion/completions/"
      cp "${clipcat-static}/share/fish/vendor_completions.d/$cmd.fish" "$staging/usr/share/fish/vendor_completions.d/"
      cp "${clipcat-static}/share/zsh/site-functions/_$cmd" "$staging/usr/share/zsh/site-functions/"
    done

    ${lib.optionalString includeGui ''
      cp ${clipcat-gui}/bin/clipcat-gui "$staging/usr/bin/"

      cp "${clipcat-static}/share/bash-completion/completions/clipcat-gui.bash" "$staging/usr/share/bash-completion/completions/"
      cp "${clipcat-static}/share/fish/vendor_completions.d/clipcat-gui.fish" "$staging/usr/share/fish/vendor_completions.d/"
      cp "${clipcat-static}/share/zsh/site-functions/_clipcat-gui" "$staging/usr/share/zsh/site-functions/"

      mkdir -p "$staging/usr/share/applications"
      cp ${clipcat-static}/share/applications/clipcat-gui.desktop "$staging/usr/share/applications/"

      for size in 16 22 24 32 48 64 128 256 512; do
        mkdir -p "$staging/usr/share/icons/hicolor/''${size}x''${size}/apps"
        cp "${clipcat-static}/share/icons/hicolor/''${size}x''${size}/apps/clipcat.png" \
          "$staging/usr/share/icons/hicolor/''${size}x''${size}/apps/"
      done
      mkdir -p "$staging/usr/share/icons/hicolor/scalable/apps"
      cp ${clipcat-static}/share/icons/hicolor/scalable/apps/clipcat-tray.svg \
        "$staging/usr/share/icons/hicolor/scalable/apps/"
    ''}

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
