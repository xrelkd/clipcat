{
  lib,
  stdenv,
  patchelf,
  clipcat,
  interpreter ?
    if stdenv.hostPlatform.isAarch64 then
      "/lib/ld-linux-aarch64.so.1"
    else if stdenv.hostPlatform.isx86_64 then
      "/lib64/ld-linux-x86-64.so.2"
    else
      throw "Unsupported platform for clipcat distro packaging: ${stdenv.hostPlatform.system}",
}:
stdenv.mkDerivation {
  pname = "clipcat-distro";
  inherit (clipcat) version;

  dontUnpack = true;
  dontConfigure = true;
  dontBuild = true;

  nativeBuildInputs = [ patchelf ];

  installPhase = ''
    runHook preInstall

    mkdir -p $out/bin $out/share

    for bin in clipcatd clipcatctl clipcat-menu clipcat-notify clipcat-clip clipcat-gui; do
      src="${clipcat}/bin/$bin"
      if [ -f "${clipcat}/bin/.$bin-wrapped" ]; then
        src="${clipcat}/bin/.$bin-wrapped"
      fi
      if [ -f "$src" ]; then
        install -Dm755 "$src" "$out/bin/$bin"
        patchelf \
          --set-interpreter ${interpreter} \
          --remove-rpath \
          "$out/bin/$bin"
      fi
    done

    cp -r ${clipcat}/share/. $out/share/

    desktop_file="$out/share/applications/clipcat-gui.desktop"
    if [ -f "$desktop_file" ]; then
      substituteInPlace "$desktop_file" \
        --replace-fail "Exec=${clipcat}/bin/clipcat-gui" "Exec=clipcat-gui"
    fi

    runHook postInstall
  '';

  meta = with lib; {
    description = "Clipcat binaries prepared for Linux distro packages";
    homepage = "https://github.com/xrelkd/clipcat";
    license = licenses.gpl3Only;
    platforms = platforms.linux;
    maintainers = with maintainers; [ xrelkd ];
    mainProgram = "clipcatd";
  };
}
