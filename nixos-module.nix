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
  options.services.dashtop = {
    enable = lib.mkEnableOption "dashtop, exportateur JSON des services et containers";

    package = lib.mkOption {
      type = lib.types.package;
      description = "Le paquet dashtop utilisé par le service.";
      default = pkgs.dashtop;
      defaultText = lib.literalExpression "pkgs.dashtop";
    };

    interval = lib.mkOption {
      type = lib.types.float;
      default = 30.0;
      # `dashtop` borne lui-même l'intervalle : pas de clamp à redéclarer ici.
      description = "Secondes entre deux échantillons écrits dans le journal du service.";
    };

    logFile = lib.mkOption {
      type = lib.types.str;
      default = "/var/lib/dashtop/snapshots.jsonl";
      description = "Un échantillon `--json` par ligne, pour scripter dessus.";
    };

    stylix = lib.mkEnableOption "palette Stylix comme thème de dashtop";
  };

  config = lib.mkMerge [
    # Stylix : la palette base16 du thème système devient un thème dashtop nommé `stylix`, écrit
    # dans la config système que dashtop lit en repli de `$XDG_CONFIG_HOME`. Indépendant du service
    # d'export : le TUI se THEME sans daemon.
    (lib.mkIf (cfg.stylix && (config.stylix.enable or false)) {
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
      # Stylix demandé = le TUI est lancé à la main : le binaire doit être dans le PATH.
      environment.systemPackages = [ cfg.package ];
    })

    # Le service d'export : le journal système et docker.sock sont les deux portes verrouillées du
    # dashboard, sans ces groupes l'app tourne et ampute (affiché à l'écran, pas caché).
    (lib.mkIf cfg.enable {
      users.users.dashtop = {
        isSystemUser = true;
        group = "dashtop";
        home = "/var/lib/dashtop";
        createHome = true;
      };
      users.groups.dashtop = { };
      users.groups."systemd-journal".members = [ "dashtop" ];
      # Le groupe `docker` n'est créé que là où Docker est activé : l'ajouter partout est un non-sens.
      users.groups.docker.members = lib.mkIf config.virtualisation.docker.enable [ "dashtop" ];

      systemd.services.dashtop = {
        description = "dashtop --json, un échantillon par intervalle";
        wantedBy = [ "multi-user.target" ];
        # shortcut: le fichier grossit à chaque intervalle, tourner la logFile par logrotate
        # si l'export reste en place longtemps.
        serviceConfig = {
          # `dashtop --json` = UN échantillon puis sortie (c'est la sortie d'un script). La boucle
          # est ici : sans elle l'unité rend la main, Restart=always la relance 5 s après, et le
          # dashboard la lit en « activating » (Starting) presque tout le temps.
          ExecStart = "${pkgs.writeShellScript "dashtop-export" ''
            while :; do
              ${cfg.package}/bin/dashtop --json >> ${cfg.logFile}
              sleep ${lib.toString cfg.interval}
            done
          ''}";
          User = "dashtop";
          Group = "dashtop";
          StateDirectory = "dashtop";
          Restart = "always";
          RestartSec = 5;
          # Lecture seule : dashtop n'écrit que dans logFile (stdout redirigé).
          # `/run/docker.sock` est absent sur les hôtes sans Docker : le lister ici casserait
          # le montage du service, l'accès se règle par le groupe.
          ReadOnlyPaths = [
            "/proc"
            "/sys"
          ];
          NoNewPrivileges = true;
          PrivateTmp = true;
        };
      };

      # Le binaire doit être trouvable par l'admin qui lance le TUI à la main.
      environment.systemPackages = [ cfg.package ];
    })
  ];
}
