.PHONY: fmt lint test check cobertura audit deny hooks dev mongo-audit mongo-indices run run-log postman

PYTHON ?= python3

# Formatear el workspace
fmt:
	cargo fmt --all

# Clippy sobre todo el código, incluidos los tests, sin avisos
lint:
	cargo clippy --workspace --all-targets -- -D warnings

# Tests (los e2e necesitan Docker)
test:
	cargo test --workspace

# Lo mismo que exige CI antes de dar un cambio por terminado
check:
	cargo fmt --all -- --check
	$(MAKE) lint
	$(MAKE) test

# Cobertura con las líneas no cubiertas
cobertura:
	cargo llvm-cov --workspace --show-missing-lines

audit:
	cargo audit

deny:
	cargo deny check

# Activa el hook de pre-commit del repositorio (formato)
hooks:
	git config core.hooksPath hooks

# MongoDB y Redis de desarrollo
dev:
	docker compose -f docker-compose.dev.yml up -d --build

# Audita duplicados en el MongoDB local antes de aplicar índices únicos (solo lectura)
mongo-audit:
	docker exec -i quizz-mongodb mongosh -u quizz -p quizz --authenticationDatabase admin quizz --quiet --file /dev/stdin < scripts/mongo/auditar_duplicados.js

# Crea o actualiza todos los índices en el MongoDB local (idempotente)
mongo-indices:
	docker exec -i quizz-mongodb mongosh -u quizz -p quizz --authenticationDatabase admin quizz --quiet --file /dev/stdin < scripts/mongo/01_indices.js

run:
	RUST_LOG=info cargo run -p quizz-api --bin quizz

run-log:
	RUST_LOG=quizz_api=info cargo run -p quizz-api --bin quizz

# Regenera la colección Postman desde cmd/api/http/dev/*.http (en Windows: make postman PYTHON=python)
postman:
	$(PYTHON) postman/http_a_postman.py
