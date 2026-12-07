# Quiz Generator (Quizz API)

A Rust workspace that exposes an HTTP API for creating exams, composing evaluations, assigning them to candidates (postulantes), collecting their answers, and grading them. It uses Actix Web for the API, MongoDB for persistence, Redis for session management, and JWT + Casbin for authentication and RBAC.

- Language: Rust (2024 edition)
- Web: Actix Web
- Database: MongoDB
- Session store: Redis
- Auth: JWT + Casbin (RBAC)
- Runtime: Tokio
- Workspace crates: core domain, common, auth, and API (cmd/api)


## Repository layout

- `bctx/core`, `bctx/common`, `bctx/auth`: core and supporting domain crates organized by bounded context
- `cmd/api`: HTTP API service (binary name: `quizz`)
- `rbac/`: Casbin RBAC model (`model.conf`) and policies (`policy.csv`)
- `configuration.yaml(.example)`: application configuration
- `docker-compose.dev.yml`: local MongoDB and Redis for development
- `Makefile`: dev helpers (format, test, compose, etc.)


## Prerequisites

- Rust toolchain (rustup) and Cargo
- Docker and Docker Compose (for local MongoDB and Redis)

Recommended developer tooling:
- `rustup component add clippy`
- `rustup component add rustfmt`
- `rustup component add llvm-tools-preview`
- `cargo install cargo-llvm-cov`
- `cargo install cargo-audit`


## Quick start (local dev)

1) Start MongoDB and Redis with Docker Compose (development profile):

```bash
make dev
# or
docker compose -f docker-compose.dev.yml up -d --build
```

This starts MongoDB on `localhost:27017` (credentials `quizz`/`quizz`, database `quizz`) and Redis on `localhost:6379`.

2) Create your app configuration from the example and set a JWT secret:

```bash
cp configuration.yaml.example configuration.yaml
export QUIZZ_JWT__SECRET="$(openssl rand -base64 48)"
```

`configuration.yaml.example` documents every key. Any key can be overridden with a `QUIZZ_<SECTION>__<KEY>` environment variable (for example `QUIZZ_DATABASE__PASSWORD`); in deployed environments, pass secrets that way. The server refuses to start with a JWT secret shorter than 32 bytes.

3) Run the API:

```bash
cargo run -p quizz-api --bin quizz
```

The server binds to `application_host:application_port` (defaults to `0.0.0.0:8008`).

4) Health check:

```bash
curl -i http://localhost:8008/health-check
```


## Authentication and Authorization

The API uses a **single universal login** endpoint and JWT-based sessions tracked in Redis.

- `POST /login` accepts `{ "documento": "...", "password": "..." }` and searches across `admin → psicologo → postulante` collections to find the user. Returns a JWT containing the appropriate role.
- `POST /login` gives the same `401` (and takes the same time) for an unknown `documento` and for a wrong password. Attempts are limited per client IP and failures per `documento` (defaults: 20 attempts and 10 failures per 15 minutes, see `login:` in `configuration.yaml.example`); over the limit it answers `429` with `Retry-After`. Passwords longer than 72 bytes are rejected (bcrypt would ignore the rest).
- Every token carries a session id (`jti`). Redis keeps the open session of each user (`sesion:{user id}`), and every protected request checks it: a token is accepted only while its session is open. Logging in again replaces the previous session.
- `POST /logout` requires `Authorization: Bearer <token>` and closes that session, so the token is rejected (`401`) from then on, even before it expires. It responds with `204` even if the token is already expired or closed (so clients can clean up local state).

Authorization is enforced by an Actix middleware that verifies the JWT and consults a **Casbin RBAC enforcer** built from `rbac/model.conf` and `rbac/policy.csv`. Roles:

- `admin` — full access to all resources, except grading: it reads revisiones but only a `psicologo` grades them (the review carries their signature)
- `psicologo` — manage exams, evaluations, candidates, and reviews
- `postulante` — read/write/update own `respuestas` only

**Public routes** (no auth): `/health-check`, `/login`.
**Protected routes** (JWT + RBAC): everything else.


## API overview

Routes are grouped by scope; each `cmd/api/src/controller/*/route.rs` is the source of truth. List endpoints return HATEOAS-style responses embedding `_links`. Errors are always `{"error": "..."}`.

- `GET /health-check`
- `/examenes`
  - `GET /examenes` — list exams (with question count)
  - `POST /examenes/{id}` — create an exam (`409` if the id exists)
  - `PUT /examenes/{id}` — add questions (images: PNG/JPEG/WebP data URIs up to 512 KiB)
- `/evaluaciones`
  - `GET /evaluaciones` — list evaluations
  - `POST /evaluaciones/{id}` — create an evaluation
  - `PUT /evaluaciones/{id}` — associate existing exams with a draft evaluation (`409` once published)
  - `PATCH /evaluaciones/{id}` — publish (once, and only with questions)
  - `POST /evaluaciones/{evaluacion_id}/respuestas` — assign a published evaluation to a candidate; returns the new respuesta id (`409` if already assigned)
- `/postulantes`
  - `GET /postulantes` — staff: by `id` or `documento`, or the whole list; a candidate always gets their own record
  - `PUT /postulantes` — update a candidate (identified by `documento` in the body)
  - `POST /postulantes/{id}` — create a candidate (`409` if the id or `documento` exists)
  - `DELETE /postulantes/{id}` — not implemented yet (`501`)
- `/psicologos` (admin only)
  - `GET /psicologos` — list psychologists (never the password hash)
  - `POST /psicologos/{id}` — create a psychologist (`409` if the id, `documento` or `colegiatura` exists)
  - `PUT /psicologos/{id}` — update a psychologist (`404` if not found, `409` if `documento` or `colegiatura` exists); `password` is optional and, when provided, replaces the hash and revokes their active session (`401` at once)
  - `DELETE /psicologos/{id}` — delete a psychologist and close their session, so their token is rejected (`401`) at once (`204`; `404` if it does not exist). Reviews they graded keep their signature. If the session cannot be closed it answers `503` and the psychologist stays marked (they cannot log in, they still appear in the list): repeat the request to finish
- `/respuestas`
  - `GET /respuestas` — pending respuestas (`creado`, `en_proceso`) of a candidate (a candidate gets their own; staff pass `postulante_id`); evaluations in `en_proceso` that reach 4 hours automatically transition to `tiempo_excedido` (`fecha_tiempo_fin = fecha_tiempo_inicio + 4 h`, both on access and via a 60 s background sweep) and leave this list
  - `GET /respuestas/asignaciones` — assignments with their evaluation context (staff)
  - `GET /respuestas/{id}` — a candidate reads only their own, without points (and without questions before starting); staff read any, complete
  - `PATCH /respuestas/{id}/estado` — owner only; body `{"accion":"empezar"}` or `{"accion":"finalizar"}`
    - `empezar`: `creado → en_proceso` (sets `fecha_tiempo_inicio`)
    - `finalizar`: `en_proceso → finalizado` (sets `fecha_tiempo_fin`; `409` if the 4-hour window already expired, transitioning to `tiempo_excedido`)
  - `POST /respuestas/{id}/examenes/{examen_id}/preguntas/{pregunta_id}/contestaciones` — owner only, while `en_proceso` and within 4 hours (`409` once expired); one answer per question
- `/revisiones`
  - `GET /revisiones` — closed respuestas (`finalizado` and `tiempo_excedido`) to grade
  - `GET /revisiones/{respuesta_id}` — a closed respuesta, with the signature (name and colegiatura) of the psychologist who graded it
  - `POST /revisiones/{respuesta_id}` — grade a `finalizado` or `tiempo_excedido` respuesta (also accepts `PATCH`). Only a psychologist grades (an admin gets `403`): the review is signed with their name and colegiatura at that moment, stored in the respuesta and returned as `psicologo`
- `POST /login` — universal login (returns JWT with role)
- `POST /logout` — close the session (the token stops working)

Example requests are provided as HTTP files for the JetBrains HTTP Client under `cmd/api/http/dev/`:

- `examen1.http`, `examen2.http`, `examen3_entrevista.http`
- `evaluacion.http`
- `postulante.http`, `psicologo.http`, `admin.http`
- `respuesta.http`
- `auth/`, `revision/`

Run `auth/login.http` first and paste the `token` of each response into the `@token_postulante`, `@token_psicologo` or `@token_admin` variable at the top of the file you are going to use. Tokens are not stored automatically. Never commit them: leave the variables empty.

The same requests are available as a Postman collection in `cmd/api/http/postman/quiz-generator.postman_collection.json` (one folder per file; there the logins do store the tokens, as collection variables). It is generated from the HTTP files: after changing one, run `make postman` (Python 3; on Windows `make postman PYTHON=python`) and commit both.


## Development

- Format code: `cargo fmt --all` (check only: `cargo fmt --all -- --check`).

- Lint with clippy, including test code, failing on warnings:
  - `cargo clippy --workspace --all-targets -- -D warnings`

- Tests:
  - `cargo test --workspace` runs the unit tests and the end-to-end test `cmd/api/tests/api_e2e.rs`, which starts throwaway MongoDB and Redis containers with testcontainers, so **Docker must be running**. Run it alone with `cargo test -p quizz-api --test api_e2e`.

- Code coverage (needs `llvm-tools-preview` and `cargo-llvm-cov`): `make cobertura`.

- Dependency advisories and licenses: `cargo deny check` (or `cargo audit`).

Make targets:
- `make check` — format check, clippy and tests: what CI requires
- `make fmt`, `make lint`, `make test`, `make cobertura`, `make audit`, `make deny`
- `make hooks` — enable the repository's pre-commit hook (formatting)
- `make dev` — start MongoDB and Redis dev containers (bound to 127.0.0.1)
- `make run` — run the API with `RUST_LOG=info`


## Docker

The `Dockerfile` builds a release binary with cargo-chef (dependency layers are cached) and copies it into a distroless, non-root runtime image (~90 MB). The RBAC policy is embedded in the binary; the configuration is not baked into the image.

```bash
docker build -t quizz-api:local .

# Configuration from a mounted file...
docker run --rm -p 8008:8008 \
  -v "$PWD/configuration.yaml":/app/configuration.yaml:ro \
  quizz-api:local

# ...or from QUIZZ_* environment variables (preferred for secrets)
docker run --rm -p 8008:8008 \
  -e QUIZZ_DATABASE__URI=mongodb://user:pass@mongo:27017 \
  -e QUIZZ_DATABASE__DATABASE_NAME=quizz \
  -e QUIZZ_REDIS__URI=redis://redis:6379 \
  -e QUIZZ_JWT__SECRET="$(openssl rand -base64 48)" \
  -e QUIZZ_JWT__EXPIRATION_SECONDS=36000 \
  -e QUIZZ_APPLICATION_HOST=0.0.0.0 -e QUIZZ_APPLICATION_PORT=8008 \
  quizz-api:local
```

The runtime image has no shell; use the `gcr.io/distroless/cc-debian13:debug-nonroot` base to debug. `docker-compose.dev.yml` only includes MongoDB and Redis.


## Troubleshooting

- Connection refused to MongoDB or Redis:
  - Ensure `docker compose -f docker-compose.dev.yml up -d` is running and check ports `27017` and `6379`
  - Verify `configuration.yaml` matches the compose credentials and host

- Address already in use on port 8008:
  - Change `application_port` in `configuration.yaml` or stop the blocking process

- 401/403 errors on protected routes:
  - Make sure you are sending `Authorization: Bearer <token>` and that the role mapped to your JWT has permission for the resource/action in `rbac/policy.csv`

- 404/405 errors on API calls:
  - Verify the route and HTTP method match the route definitions listed above


## License

This project is provided as-is. Add your license information here if applicable.
