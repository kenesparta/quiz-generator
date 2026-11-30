// Índices de MongoDB de quiz-generator (idempotente).
//
// Fuente gemela de `cmd/api/src/indices.rs`: crear un índice que ya existe con las mismas
// opciones no hace nada en MongoDB. Se puede ejecutar:
//   1. Automáticamente en el primer arranque de un volumen vacío (`/docker-entrypoint-initdb.d/`).
//   2. En cualquier momento sobre una base existente o remota con `mongosh`:
//        mongosh "mongodb://quizz:quizz@127.0.0.1:27017/quizz?authSource=admin" --file scripts/mongo/01_indices.js
//        make mongo-indices

const nombreBase =
  process.env.MONGO_DB ||
  (db.getName() !== "test"
    ? db.getName()
    : process.env.MONGO_INITDB_DATABASE || "quizz");

const base = db.getSiblingDB(nombreBase);

// Los índices no únicos van primero (nunca fallan por datos previos).
// Los índices únicos van después y hacen cumplir invariantes ante peticiones concurrentes.
const definiciones = [
  {
    coleccion: "respuesta",
    claves: { postulante_id: 1, estado: 1 },
    unico: false,
    motivo: "hojas de un postulante por estado (GET /respuestas)",
  },
  {
    coleccion: "respuesta",
    claves: { estado: 1, fecha_tiempo_fin: -1 },
    unico: false,
    motivo: "hojas finalizadas para revisar (GET /revisiones)",
  },
  {
    coleccion: "admin",
    claves: { documento: 1 },
    unico: true,
    motivo: "un documento identifica a una sola cuenta (y se busca en cada login)",
  },
  {
    coleccion: "psicologo",
    claves: { documento: 1 },
    unico: true,
    motivo: "un documento identifica a una sola cuenta (y se busca en cada login)",
  },
  {
    coleccion: "psicologo",
    claves: { colegiatura: 1 },
    unico: true,
    motivo: "una colegiatura identifica a un solo psicologo",
  },
  {
    coleccion: "postulante",
    claves: { documento: 1 },
    unico: true,
    motivo: "un documento identifica a una sola cuenta (y se busca en cada login)",
  },
  {
    coleccion: "respuesta",
    claves: { postulante_id: 1, "evaluacion._id": 1 },
    unico: true,
    motivo: "una evaluacion se asigna una sola vez a cada postulante",
  },
];

print(`[indices] Base de datos destino: ${nombreBase}`);

let fallos = 0;

for (const def of definiciones) {
  const opciones = def.unico ? { unique: true } : {};
  const etiqueta = `${def.coleccion} ${JSON.stringify(def.claves)}${def.unico ? " [unique]" : ""}`;
  try {
    const nombreIndice = base
      .getCollection(def.coleccion)
      .createIndex(def.claves, opciones);
    print(`  [OK] ${etiqueta} -> ${nombreIndice}`);
  } catch (err) {
    fallos += 1;
    // No se imprime `err` completo cuando es E11000 porque MongoDB incluye el valor en `dup key`
    // (que en `documento` es un DNI). Para localizar los `_id` en conflicto usar
    // `scripts/mongo/auditar_duplicados.js`.
    const codigo = err && err.code ? `codigo=${err.code}` : "error";
    print(
      `  [ERROR] No se pudo crear ${etiqueta} (${def.motivo}): ${codigo}. Ejecute scripts/mongo/auditar_duplicados.js para ver los _id duplicados.`,
    );
  }
}

if (fallos > 0) {
  print(`[indices] Terminado con ${fallos} error(es).`);
  process.exitCode = 1;
} else {
  print(`[indices] Todos los indices (${definiciones.length}) estan listos.`);
}
