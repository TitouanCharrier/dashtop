# Chevauchement : fmt + lints sévères + tests.
check: fmt clippy test

fmt:
	cargo fmt --check

clippy:
	cargo clippy --all-targets --all-features -- -D warnings

test:
	cargo nextest run

watch:
	cargo watch -x check

# Le binaire ne doit dépendre d'aucune lib C (Architecture.md).
unused-deps:
	cargo machete

# `nix fmt` appelle nixfmt sans `-` (déprécié, il lit stdin) : on passe les fichiers nous-mêmes.
fmt-nix:
	find . -name '*.nix' -not -path './target/*' -not -path './result/*' -print0 | xargs -0 nixfmt

# L'app n'est pas packagée : elle se lance depuis l'arbre (devshells : `nix develop`).
run:
	cargo run
