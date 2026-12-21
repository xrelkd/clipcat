{
  name,
  version,
  lib,
  clipcat-static,
  clipcat-gui ? null,
  target ? "x86_64-unknown-linux-musl",
  runCommand,
}:

let
  includeGui = clipcat-gui != null;
in
runCommand "${name}-${version}-${target}.tar.gz" { } ''
  staging=$(mktemp -d)
  mkdir -p "$staging/bin" "$staging/share"

  cp ${clipcat-static}/bin/clipcatd       "$staging/bin/"
  cp ${clipcat-static}/bin/clipcatctl     "$staging/bin/"
  cp ${clipcat-static}/bin/clipcat-menu   "$staging/bin/"
  cp ${clipcat-static}/bin/clipcat-notify "$staging/bin/"

  cp -r ${clipcat-static}/share/bash-completion "$staging/share/"
  cp -r ${clipcat-static}/share/fish "$staging/share/"
  cp -r ${clipcat-static}/share/zsh "$staging/share/"

  ${lib.optionalString includeGui ''
    cp ${clipcat-gui}/bin/clipcat-gui "$staging/bin/"

    mkdir -p "$staging/share/applications"
    cp ${clipcat-static}/share/applications/clipcat-gui.desktop "$staging/share/applications/"

    mkdir -p "$staging/share/icons"
    cp -r ${clipcat-static}/share/icons/hicolor "$staging/share/icons/"
  ''}

  chmod -R u+w "$staging"
  mkdir -p $out
  tar czvf $out/${name}-${version}-${target}.tar.gz \
    -C "$staging" \
    bin share
''
