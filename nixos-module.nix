{
  config,
  pkgs,
  lib,
  ...
}:
let
  cfg = config.programs.dashtop;
in
{
  # Dashtop est une appli de terminal lancée à la main, pas un daemon : le module n'installe
  # qu'un paquet et écrit un fichier de configuration. Aucun service systemd, aucun utilisateur.
  options.programs.dashtop = {
    enable = lib.mkEnableOption "dashtop, dashboard TUI des services systemd et des containers";

    package = lib.mkOption {
      type = lib.types.package;
      description = "Le paquet dashtop mis dans le PATH et utilisé par le thème Stylix.";
      default = pkgs.dashtop;
      defaultText = lib.literalExpression "pkgs.dashtop";
    };

    stylix = lib.mkEnableOption "palette Stylix comme thème de dashtop";
  };

  config = lib.mkMerge [
    (lib.mkIf cfg.enable {
      environment.systemPackages = [ cfg.package ];
    })
    (lib.mkIf (cfg.enable && cfg.stylix && (config.stylix.enable or false)) (
      let
        # Stylix : la palette base16 du thème système devient un thème dashtop nommé `stylix`, écrit
        # dans la config système que dashtop lit en repli de `$XDG_CONFIG_HOME`.
        # Stylix sans palette (stylix appliqué côté home-manager seul) : des chaînes vides, dashtop
        # garde alors les couleurs du terminal. Jamais d'attribut manquant à l'éval.
        c = config.lib.stylix.colors or { };
      in
      {
        environment.etc."dashtop/config.toml".source =
          (pkgs.formats.toml { }).generate "dashtop-config.toml"
            {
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
      }
    ))
  ];
}
