# Scripts de MongoDB (`scripts/mongo/`)

Scripts de `mongosh` idempotentes para auditar duplicados y crear todos los índices de `quiz-generator`.

## ¿Cómo se relacionan con `cmd/api/src/indices.rs` y Docker?

1. **En cada arranque de la API (`cmd/api/src/indices.rs`):** el binario `quizz` ejecuta `crear_indices(&database)` automáticamente. Esa es la garantía principal en desarrollo, tests `api_e2e` (`testcontainers`) y despliegues con imagen *distroless* (donde no existe `mongosh`).
2. **Primer arranque en Docker Compose (`docker-compose.dev.yml`):** `01_indices.js` se monta en `/docker-entrypoint-initdb.d/`. **Importante:** la imagen oficial de `mongo` solo ejecuta `/docker-entrypoint-initdb.d/` cuando el volumen `/data/db` se crea vacío por primera vez; si el volumen `mongodb_data` ya existía, Docker no vuelve a correrlo.
3. **Ejecución manual / compartida (`mongosh`):** estos scripts sirven para compartirlos con el equipo o aplicarlos antes de un despliegue sobre una base de datos que ya tiene registros (local, staging o MongoDB Atlas).

## Índices gestionados

| Colección | Clave | Único | Propósito |
|---|---|---|---|
| `admin` | `{ documento: 1 }` | Sí | Un DNI por cuenta de administrador y búsqueda en `/login` |
| `psicologo` | `{ documento: 1 }` | Sí | Un DNI por psicólogo y búsqueda en `/login` |
| `psicologo` | `{ colegiatura: 1 }` | Sí | Una colegiatura por psicólogo |
| `postulante` | `{ documento: 1 }` | Sí | Un DNI por postulante y búsqueda en `/login` |
| `respuesta` | `{ postulante_id: 1, "evaluacion._id": 1 }` | Sí | Evitar asignar dos veces la misma evaluación a un postulante |
| `respuesta` | `{ postulante_id: 1, estado: 1 }` | No | Listado de hojas pendientes del postulante (`GET /respuestas`) |
| `respuesta` | `{ estado: 1, fecha_tiempo_fin: -1 }` | No | Listado de hojas finalizadas para calificar (`GET /revisiones`) |

## Uso rápido

### Con el contenedor local (`docker-compose.dev.yml`)

```bash
# 1. Revisar si existen duplicados (solo lectura; muestra únicamente los _id en conflicto)
make mongo-audit

# 2. Crear o actualizar todos los índices de forma idempotente
make mongo-indices
```

### Contra cualquier instancia remota o MongoDB Atlas

```bash
# Auditar duplicados primero
mongosh "mongodb+srv://<usuario>:<password>@<cluster>/<base_de_datos>" \
  --file scripts/mongo/auditar_duplicados.js

# Aplicar índices
mongosh "mongodb+srv://<usuario>:<password>@<cluster>/<base_de_datos>" \
  --file scripts/mongo/01_indices.js
```

Si la URI no incluye el nombre de la base de datos (por lo que `mongosh` conectaría a `test`), puedes indicarla con `MONGO_DB=<nombre>`:

```bash
MONGO_DB=quizz mongosh "mongodb://127.0.0.1:27017/?authSource=admin" \
  --file scripts/mongo/01_indices.js
```
