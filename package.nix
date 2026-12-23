{
  lib,
  rustPlatform,
  dejavu_fonts,
}:

rustPlatform.buildRustPackage {
  pname = "meta-shell";
  version = "0.4.0";

  src = lib.cleanSource ./.;
  cargoLock.lockFile = ./Cargo.lock;

  preCheck = ''
    export FONTCONFIG_FILE="$PWD/meta-shell-fonts.conf"
    cat > "$FONTCONFIG_FILE" <<EOF
    <?xml version="1.0"?>
    <!DOCTYPE fontconfig SYSTEM "fonts.dtd">
    <fontconfig>
      <dir>${dejavu_fonts}/share/fonts</dir>
    </fontconfig>
    EOF
  '';

  meta = {
    description = "Lightweight hold-Meta system, workspace and media OSD for Wayland layer-shell";
    homepage = "https://github.com/aoterman12365/meta-shell";
    license = lib.licenses.mit;
    platforms = lib.platforms.linux;
    mainProgram = "meta-shell";
  };
}
