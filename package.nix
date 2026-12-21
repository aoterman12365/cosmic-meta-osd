{
  lib,
  stdenv,
  pkg-config,
  wayland-scanner,
  wayland,
  wayland-protocols,
  wlr-protocols,
  json_c,
  cairo,
  pango,
}:

stdenv.mkDerivation {
  pname = "cosmic-meta-osd";
  version = "0.3.0";

  dontUnpack = true;

  nativeBuildInputs = [
    pkg-config
    wayland-scanner
  ];

  buildInputs = [
    wayland
    wayland-protocols
    wlr-protocols
    json_c
    cairo
    pango
  ];

  buildPhase = ''
    runHook preBuild
    mkdir -p build
    cd build

    cp ${wlr-protocols}/share/wlr-protocols/unstable/wlr-layer-shell-unstable-v1.xml .
    cp ${wayland-protocols}/share/wayland-protocols/stable/xdg-shell/xdg-shell.xml .
    wayland-scanner client-header \
      wlr-layer-shell-unstable-v1.xml \
      wlr-layer-shell-unstable-v1-client-protocol.h
    wayland-scanner private-code \
      wlr-layer-shell-unstable-v1.xml \
      wlr-layer-shell-unstable-v1-protocol.c
    wayland-scanner client-header xdg-shell.xml xdg-shell-client-protocol.h
    wayland-scanner private-code xdg-shell.xml xdg-shell-protocol.c

    cc -O2 -Wall -Wextra -I. -I${./.} \
      ${./main.c} \
      ${./snapshot.c} \
      wlr-layer-shell-unstable-v1-protocol.c \
      xdg-shell-protocol.c \
      $(pkg-config --cflags --libs wayland-client cairo pangocairo json-c) \
      -lm \
      -o cosmic-meta-osd
    runHook postBuild
  '';

  installPhase = ''
    runHook preInstall
    install -Dm755 cosmic-meta-osd $out/bin/cosmic-meta-osd
    runHook postInstall
  '';

  meta = {
    description = "Lightweight hold-Meta workspace icon OSD (Wayland layer-shell frontend)";
    homepage = "https://github.com/aoterman12365/cosmic-meta-osd";
    license = lib.licenses.mit;
    platforms = lib.platforms.linux;
    mainProgram = "cosmic-meta-osd";
  };
}
