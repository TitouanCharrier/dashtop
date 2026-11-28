---
description: Avancer la todolist dashtop
---

!`grep -n '^- \[ \]' TODO.md | head -12`

Travailler dans TODO.md (spécification : Architecture.md).

Si des arguments sont donnés, traiter exactement ces cases. Sinon prendre la **première case
non cochée** dans l'ordre et l'implémenter en entier : code + tests + mise à jour des appelants.

À la fin : cocher la case dans TODO.md (`- [x]`), dire ce qui a été fait, et signaler ce qui est
reporté. Ne pas cocher une case dont le critère d'acceptation n'est pas vérifié.

$ARGUMENTS
