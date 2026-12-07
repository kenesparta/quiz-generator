use crate::respuesta::domain::entity::respuesta::Estado;
use crate::respuesta::domain::error::respuesta::RespuestaError;
use crate::respuesta::provider::repositorio::{
    FiltroEnProceso, RepositorioRespuestaRevision, RepositorioVencimientoRespuesta,
};
use crate::respuesta::use_case::vencer_evaluaciones::vencer_hojas_en_proceso;
use quizz_common::domain::value_objects::zona_horaria::FechaHora;

pub struct OutputData {
    pub revision_id: String,
    pub nombre_evaluacion: String,
    pub descripcion_evaluacion: String,
    pub estado: Estado,
    pub estado_revision: String,
    pub postulante_id: String,
    pub fecha_tiempo_fin: String,
}

/// Lista las hojas ya cerradas (`Finalizado` o `TiempoExcedido`) listas o calificadas en revisión.
pub struct RespuestaRevision<R> {
    repo: R,
}

impl<R: RepositorioRespuestaRevision + RepositorioVencimientoRespuesta> RespuestaRevision<R> {
    pub fn new(repo: R) -> Self {
        Self { repo }
    }

    pub async fn ejecutar(&self, ahora: FechaHora) -> Result<Vec<OutputData>, RespuestaError> {
        vencer_hojas_en_proceso(&self.repo, FiltroEnProceso::Todas, ahora).await?;
        self.repo
            .obtener_respuesta_revision(&[Estado::Finalizado, Estado::TiempoExcedido])
            .await
    }
}
