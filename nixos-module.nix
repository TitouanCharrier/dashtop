{
  config,
  pkgs,
  lib,
  ...
}:
let
  cfg = config.services.dashtop;
in
{
  # Le module ne fournit QUE le thème : dashtop est un TUI que l'admin lance à la main, il n'a
  # besoin d'aucun daemon pour tourner. L'export horodaté se demande à la main (`dashtop --json`).
  options.services.dashtop = {
    package = lib.mkOption {
      type = lib.types.package;
      description = "Le paquet dashtop mis dans le PATH et utilisé par le thème Stylix.";
      default = pkgs.dashtop;
      defaultText = lib.literalExpression "pkgs.dashtop";
    };

    stylix = lib.mkEnableOption "palette Stylix comme thème de dashtop";
  };

  config = lib.mkIf (cfg.stylix && (config.stylix.enable or false)) {
    # Stylix : la palette base16 du thème système devient un thème dashtop nommé `stylix`, écrit
    # dans la config système que dashtop lit en repli de `$XDG_CONFIG_HOME`.
    environment.etc."dashtop/config.toml".source =
      let
        # Stylix sans palette (stylix appliqué côté home-manager seul) : des chaînes vides,
        # dashtop garde alors les couleurs du terminal. Jamais d'attribut manquant à l'éval.
        c = config.lib.stylix.colors or { };
      in
      (pkgs.formats.toml { }).generate "dashtop-config.toml" {
        theme = "stylix";
        themes.stylix = {
          base = "nord";
          # Mapped by base16 role: fond, texte, texte discret, accent, sélection, vert, jaune, rouge.
          bg = c.base00 or "";
          ink = c.base05 or "";
          muted = c.base03 or "";
          accent = c.base0D or "";
          selected = c.base02 or "";
          good = c.base0B or "";
          warn = c.base0A or "";
          bad = c.base08 or "";
        };
      };
    # Le TUI se lance à la main : le binaire doit être dans le PATH.
    environment.systemPackages = [ cfg.package ];
  };
}
