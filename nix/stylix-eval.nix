# Le module NixOS écrit la palette Stylix dans `/etc/dashtop/config.toml`. Ce fichier doit rester
# celui que les tests de la config lisent : `tests/fixtures/stylix.toml` (palette) et
# `tests/fixtures/stylix-vide.toml` (palette absente). Vérifié par `nix build
# .#checks.x86_64-linux.stylix`.
{
  pkgs,
  lib,
  system,
  module,
}:
let
  # Une palette base16 complète, celle que Stylix rend.
  palette = {
    base00 = "1e1e2e";
    base01 = "181825";
    base02 = "313244";
    base03 = "45475a";
    base04 = "585b70";
    base05 = "cdd6f4";
    base06 = "e3e7f4";
    base07 = "e3e7f4";
    base08 = "f38ba8";
    base09 = "fab387";
    base0A = "f9e2af";
    base0B = "a6e3a1";
    base0C = "94e2d5";
    base0D = "89b4fa";
    base0E = "cba6f7";
    base0F = "f5e0dc";
  };
  # Le strict minimum de NixOS et de Stylix que le module de dashtop consomme.
  stubs = {
    options = {
      environment.etc = lib.mkOption {
        type = lib.types.attrsOf (
          lib.types.submodule {
            options = {
              source = lib.mkOption { type = lib.types.path; };
              text = lib.mkOption {
                type = lib.types.str;
                default = "";
              };
              mode = lib.mkOption {
                type = lib.types.str;
                default = "0644";
              };
            };
          }
        );
        default = { };
      };
      stylix.enable = lib.mkEnableOption "stylix";
      lib.stylix.colors = lib.mkOption {
        type = lib.types.attrs;
        internal = true;
        default = { };
      };
    };
  };
  entry =
    enable: stylixEnable: stylixColors:
    let
      etc =
        (lib.evalModules {
          specialArgs = { inherit pkgs lib system; };
          modules = [
            stubs
            module
            {
              _module.check = false;
              services.dashtop.enable = enable;
              services.dashtop.stylix = stylixEnable;
              stylix.enable = stylixEnable;
              lib.stylix.colors = stylixColors;
            }
          ];
        }).config.environment.etc;
    in
    etc."dashtop/config.toml" or { };
in
{
  theme = (entry true true palette).source;
  vide = (entry true true { }).source;
  # Le thème s'écrit sans le service d'export : `stylix = true` suffit pour le TUI.
  sansService = (entry false true palette).source;
  # Stylix désactivé : rien d'écrit, l'attribut reste absent -> chaîne vide.
  rien = (entry true false palette).source or "";
}
