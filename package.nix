{
  lib,
  rustPlatform,
}:

rustPlatform.buildRustPackage {
  pname = "cosmic-meta-osd";
  version = "0.4.0";

  src = lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;

  meta = {
    description = "Lightweight hold-Meta workspace, scratchpad and media OSD for Wayland layer-shell";
    homepage = "https://github.com/aoterman12365/cosmic-meta-osd";
    license = lib.licenses.mit;
    platforms = lib.platforms.linux;
    mainProgram = "cosmic-meta-osd";
  };
}
