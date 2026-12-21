{
  description = "Lightweight hold-Meta workspace, scratchpad and MPRIS media OSD for Wayland layer-shell compositors";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems =
        f: nixpkgs.lib.genAttrs systems (system: f system nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (
        system: pkgs:
        let
          pkg = pkgs.callPackage ./package.nix { };
        in
        {
          default = pkg;
          cosmic-meta-osd = pkg;
        }
      );

      apps = forAllSystems (
        system: pkgs:
        let
          pkg = self.packages.${system}.default;
        in
        {
          default = {
            type = "app";
            program = "${pkg}/bin/cosmic-meta-osd";
          };
        }
      );

      checks = forAllSystems (
        system: pkgs: {
          default = self.packages.${system}.default;
        }
      );

      devShells = forAllSystems (
        system: pkgs:
        let
          pkg = pkgs.callPackage ./package.nix { };
        in
        {
          default = pkgs.mkShell {
            inputsFrom = [ pkg ];
          };
        }
      );
    };
}
