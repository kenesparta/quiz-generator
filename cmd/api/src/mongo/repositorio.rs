use actix_web::web;
use mongodb::bson::Document;
use mongodb::error::{ErrorKind, WriteFailure};
use mongodb::{Collection, Database};

/// Campo que marca una cuenta mientras se elimina (ver `EliminarPsicologo`): con él ya no
/// puede iniciar sesión, aunque el documento sigue ahí hasta que se cierra su sesión.
pub const CAMPO_ELIMINADO: &str = "eliminado";

/// `true` si la escritura violó un índice único (error E11000 de MongoDB).
pub fn es_clave_duplicada(error: &mongodb::error::Error) -> bool {
    matches!(
        error.kind.as_ref(),
        ErrorKind::Write(WriteFailure::WriteError(e)) if e.code == 11000
    )
}

/// `true` si el error E11000 corresponde al índice único sobre `campo` (p. ej. `colegiatura_1`).
///
/// Solo inspecciona el nombre del índice o la clave en memoria; nunca registra ni expone el
/// mensaje bruto de MongoDB (que contiene el valor en `dup key`, potencialmente dato personal).
pub fn es_clave_duplicada_en(error: &mongodb::error::Error, campo: &str) -> bool {
    let ErrorKind::Write(WriteFailure::WriteError(e)) = error.kind.as_ref() else {
        return false;
    };
    if e.code != 11000 {
        return false;
    }
    let indice = format!("index: {campo}_1");
    let clave = format!("{{ {campo}:");
    e.message.contains(&indice) || e.message.contains(&clave)
}

/// Acceso a la colección de un adaptador dentro de la base de datos configurada
/// (`database.database_name`).
pub trait MongoRepository {
    fn get_collection_name(&self) -> &str;
    fn get_db(&self) -> &web::Data<Database>;

    fn get_collection(&self) -> Collection<Document> {
        self.get_db()
            .collection::<Document>(self.get_collection_name())
    }
}
