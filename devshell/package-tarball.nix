{
  name,
  version,
  lib,
  clipcat-distro,
  target ? "x86_64-linux",
  runCommand,
  includeGui ? true,
}:

runCommand "${name}-${version}-${target}.tar.gz" { } ''
  staging=$(mktemp -d)
  mkdir -p "$staging/bin" "$staging/share"

  for cmd in clipcatd clipcatctl clipcat-menu clipcat-notify clipcat-clip; do
    cp ${clipcat-distro}/bin/$cmd "$staging/bin/"
  done

  cp -r ${clipcat-distro}/share/bash-completion "$staging/share/"
  cp -r ${clipcat-distro}/share/fish "$staging/share/"
  cp -r ${clipcat-distro}/share/zsh "$staging/share/"
  cp -r ${clipcat-distro}/share/nushell "$staging/share/"

  ${lib.optionalString includeGui ''
    cp ${clipcat-distro}/bin/clipcat-gui "$staging/bin/"

    mkdir -p "$staging/share/applications"
    cp ${clipcat-distro}/share/applications/clipcat-gui.desktop "$staging/share/applications/"

    mkdir -p "$staging/share/icons"
    cp -r ${clipcat-distro}/share/icons/hicolor "$staging/share/icons/"
  ''}

  chmod -R u+w "$staging"
  mkdir -p $out
  tar czvf $out/${name}-${version}-${target}.tar.gz \
    -C "$staging" \
    bin share
''
