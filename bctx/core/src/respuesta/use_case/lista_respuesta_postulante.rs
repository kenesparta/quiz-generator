use crate::postulante::domain::value_object::id::PostulanteID;
use crate::respuesta::domain::entity::respuesta::Estado;
use crate::respuesta::domain::error::respuesta::RespuestaError;
use crate::respuesta::provider::repositorio::{
    FiltroEnProceso, RepositorioListaRespuestaPostulante, RepositorioVencimientoRespuesta,
};
use crate::respuesta::use_case::vencer_evaluaciones::vencer_hojas_en_proceso;
use quizz_common::domain::value_objects::zona_horaria::FechaHora;

pub struct InputData {
    pub postulante_id: String,
    pub ahora: FechaHora,
}

pub struct OutputData {
    pub respuesta_id: String,
    pub nombre_evaluacion: String,
    pub descripcion_evaluacion: String,
    pub estado: Estado,
}

pub struct ListaRespuestaPostulante<R> {
    repo: R,
}

impl<R: RepositorioListaRespuestaPostulante + RepositorioVencimientoRespuesta>
    ListaRespuestaPostulante<R>
{
    pub fn new(repo: R) -> Self {
        Self { repo }
    }

    pub async fn ejecutar(&self, input: InputData) -> Result<Vec<OutputData>, RespuestaError> {
        let postulante_id = PostulanteID::new(&input.postulante_id)?;
        vencer_hojas_en_proceso(
            &self.repo,
            FiltroEnProceso::PorPostulante(&postulante_id),
            input.ahora,
        )
        .await?;

        let respuestas = self
            .repo
            .obtener_respuestas_por_postulante(postulante_id)
            .await?;

        Ok(respuestas)
    }
}
