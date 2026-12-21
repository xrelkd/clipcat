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
      throw "Unsupported platform for clipcat-gui distro packaging: ${stdenv.hostPlatform.system}",
}:
stdenv.mkDerivation {
  pname = "clipcat-gui-distro";
  inherit (clipcat) version;

  dontUnpack = true;
  dontConfigure = true;
  dontBuild = true;

  nativeBuildInputs = [ patchelf ];

  installPhase = ''
    runHook preInstall

    install -Dm755 ${clipcat}/bin/.clipcat-gui-wrapped $out/bin/clipcat-gui
    patchelf \
      --set-interpreter ${interpreter} \
      --remove-rpath \
      $out/bin/clipcat-gui

    runHook postInstall
  '';

  meta = with lib; {
    description = "Clipcat GUI binary prepared for Linux distro packages";
    homepage = "https://github.com/xrelkd/clipcat";
    license = licenses.gpl3Only;
    platforms = platforms.linux;
    maintainers = with maintainers; [ xrelkd ];
    mainProgram = "clipcat-gui";
  };
}
