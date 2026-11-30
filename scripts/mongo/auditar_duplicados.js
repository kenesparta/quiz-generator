// Auditoría de duplicados previa a crear índices únicos (solo lectura).
//
// Verifica las cinco invariantes de unicidad de quiz-generator e informa únicamente los `_id`
// en conflicto (nunca vuelca DNIs ni otros datos personales a la consola).
//
// Uso:
//   mongosh "mongodb://quizz:quizz@127.0.0.1:27017/quizz?authSource=admin" --file scripts/mongo/auditar_duplicados.js
//   make mongo-audit

const nombreBase =
  process.env.MONGO_DB ||
  (db.getName() !== "test"
    ? db.getName()
    : process.env.MONGO_INITDB_DATABASE || "quizz");

const base = db.getSiblingDB(nombreBase);

const reglas = [
  {
    coleccion: "admin",
    descripcion: "admin.documento unico",
    agruparPor: "$documento",
  },
  {
    coleccion: "psicologo",
    descripcion: "psicologo.documento (DNI) unico",
    agruparPor: "$documento",
  },
  {
    coleccion: "psicologo",
    descripcion: "psicologo.colegiatura unica",
    agruparPor: "$colegiatura",
  },
  {
    coleccion: "postulante",
    descripcion: "postulante.documento (DNI) unico",
    agruparPor: "$documento",
  },
  {
    coleccion: "respuesta",
    descripcion: "respuesta.{postulante_id, evaluacion._id} unica",
    agruparPor: {
      postulante_id: "$postulante_id",
      evaluacion_id: "$evaluacion._id",
    },
  },
];

print(`[auditoria] Revisando duplicados en la base: ${nombreBase}`);

let totalGrupos = 0;

for (const regla of reglas) {
  const duplicados = base
    .getCollection(regla.coleccion)
    .aggregate([
      {
        $group: {
          _id: regla.agruparPor,
          cantidad: { $sum: 1 },
          ids: { $push: "$_id" },
        },
      },
      { $match: { cantidad: { $gt: 1 } } },
      { $project: { _id: 0, cantidad: 1, ids: 1 } },
    ])
    .toArray();

  if (duplicados.length === 0) {
    print(`  [OK] ${regla.descripcion}: sin duplicados`);
  } else {
    totalGrupos += duplicados.length;
    print(
      `  [CONFLICTO] ${regla.descripcion}: ${duplicados.length} grupo(s) duplicado(s)`,
    );
    for (const grupo of duplicados) {
      print(
        `    - ${grupo.cantidad} registros comparten valor -> _id: ${JSON.stringify(grupo.ids)}`,
      );
    }
  }
}

if (totalGrupos > 0) {
  print(
    `[auditoria] Se encontraron ${totalGrupos} grupo(s) con duplicados. Resuelvalos antes de crear los indices unicos.`,
  );
  process.exitCode = 1;
} else {
  print("[auditoria] Todo limpio: los indices unicos pueden aplicarse sin conflicto.");
}
