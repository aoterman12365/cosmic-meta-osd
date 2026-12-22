{
  lib,
  rustPlatform,
}:

rustPlatform.buildRustPackage {
  pname = "meta-shell";
  version = "0.4.0";

  src = lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;

  meta = {
    description = "Lightweight hold-Meta system, workspace and media OSD for Wayland layer-shell";
    homepage = "https://github.com/aoterman12365/meta-shell";
    license = lib.licenses.mit;
    platforms = lib.platforms.linux;
    mainProgram = "meta-shell";
  };
}
