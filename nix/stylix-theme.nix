# Thème « stylix » sur une machine de dev, sans NixOS : la palette base16 d'un schéma de
# pkgs.base16-schemes (ou d'un fichier .yaml), écrite en config dashtop.
#   SCHEME=gruvbox-dark-hard nix eval --raw --file nix/stylix-theme.nix > palette.toml
#   dashtop --config palette.toml
# `just stylix gruvbox-dark-hard` fait les deux. Rôles identiques à nixos-module.nix : base00 fond,
# base05 texte, base03 discret, base0D accent, base02 sélection, base0B/0A/08 vert/jaune/rouge.
let
  # Le schéma vient de l'environnement : `--file` refuse une fonction, et `--arg` est pénible à quoting.
  scheme = if builtins.getEnv "SCHEME" == "" then "nord" else builtins.getEnv "SCHEME";
  pkgs = import <nixpkgs> {
    config = { };
    overlays = [ ];
    system = "x86_64-linux";
  };
  inherit (pkgs.lib) strings;
  # Nom court du schéma : "gruvbox-dark-hard", ou le nom du fichier si on donne un chemin.
  name =
    if strings.hasPrefix "/" scheme then
      builtins.baseNameOf (strings.removeSuffix ".yaml" scheme)
    else
      scheme;
  yaml =
    if strings.hasPrefix "/" scheme then
      scheme
    else
      "${pkgs.base16-schemes}/share/themes/${scheme}.yaml";
  # Les fichiers de base16 sont plats : `  base00: "#2E3440" # ----`. Un match par ligne, pas de parser.
  entry =
    line:
    let
      m = builtins.match ''^ *(base)?([0-9A-Fa-f]{2}): *["']?#?([0-9A-Fa-f]{6})["']?.*$'' line;
    in
    if m == null then
      null
    else
      {
        name = builtins.elemAt m 1;
        value = builtins.elemAt m 2;
      };
  palette = builtins.listToAttrs (
    builtins.filter (e: e != null) (map entry (strings.splitString "\n" (builtins.readFile yaml)))
  );
  at = k: palette.${k} or "";
in
# Une palette base16 a 16 couleurs ; rien trouvé = YAML d'une autre forme, on le dit tout de suite.
assert builtins.length (builtins.attrNames palette) >= 16;
''
  # Palette base16 de ${name} : le thème que le module NixOS écrirait dans /etc/dashtop/config.toml.
  theme = "stylix"

  [themes.stylix]
  base = "${name}"
  bg = "${at "00"}"
  ink = "${at "05"}"
  muted = "${at "03"}"
  accent = "${at "0D"}"
  selected = "${at "02"}"
  good = "${at "0B"}"
  warn = "${at "0A"}"
  bad = "${at "08"}"
''
