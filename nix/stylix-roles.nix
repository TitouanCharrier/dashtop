# Rôles dashtop <- clés base16/Stylix, les mêmes dans nixos-module.nix et nix/stylix-theme.nix.
# base00 fond, base05 texte, base03 texte discret, base0D accent, base02 sélection,
# base0B vert, base0A jaune, base08 rouge.
{ }:
{
  roles = {
    bg = "00";
    ink = "05";
    muted = "03";
    accent = "0D";
    selected = "02";
    good = "0B";
    warn = "0A";
    bad = "08";
  };
}
