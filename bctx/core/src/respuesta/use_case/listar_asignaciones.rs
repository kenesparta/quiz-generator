use crate::evaluacion::value_object::id::EvaluacionID;
use crate::postulante::domain::value_object::id::PostulanteID;
use crate::respuesta::domain::error::respuesta::RespuestaError;
use crate::respuesta::provider::repositorio::{
    FiltroEnProceso, RepositorioListarAsignaciones, RepositorioVencimientoRespuesta,
};
use crate::respuesta::use_case::vencer_evaluaciones::vencer_hojas_en_proceso;
use quizz_common::domain::value_objects::zona_horaria::FechaHora;

pub struct InputData {
    pub postulante_id: Option<String>,
    pub evaluacion_id: Option<String>,
    pub ahora: FechaHora,
}

pub struct OutputData {
    pub respuesta_id: String,
    pub estado: String,
    pub fecha_tiempo_inicio: String,
    pub fecha_tiempo_fin: String,
    pub evaluacion_id: String,
    pub evaluacion_nombre: String,
    pub evaluacion_descripcion: String,
    pub postulante_id: String,
    pub postulante_documento: String,
    pub postulante_nombre: String,
    pub postulante_primer_apellido: String,
    pub postulante_segundo_apellido: String,
}

pub struct ListarAsignaciones<R> {
    repo: R,
}

impl<R: RepositorioListarAsignaciones + RepositorioVencimientoRespuesta> ListarAsignaciones<R> {
    pub fn new(repo: R) -> Self {
        Self { repo }
    }

    /// Los filtros se validan como ids: uno mal formado es un error, no un listado vacío, y
    /// uno en mayúsculas encuentra los registros guardados en minúsculas. Antes de listar, cierra
    /// las hojas en proceso cuyo plazo de 4 horas ya venció.
    pub async fn ejecutar(&self, input: InputData) -> Result<Vec<OutputData>, RespuestaError> {
        let postulante_id = input
            .postulante_id
            .as_deref()
            .map(PostulanteID::new)
            .transpose()?;
        let evaluacion_id = input
            .evaluacion_id
            .as_deref()
            .map(EvaluacionID::new)
            .transpose()?;
        let filtro = match postulante_id.as_ref() {
            Some(id) => FiltroEnProceso::PorPostulante(id),
            None => FiltroEnProceso::Todas,
        };
        vencer_hojas_en_proceso(&self.repo, filtro, input.ahora).await?;
        self.repo.listar(postulante_id, evaluacion_id).await
    }
}
