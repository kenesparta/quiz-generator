use crate::postulante::domain::value_object::id::PostulanteID;
use crate::respuesta::domain::entity::evaluacion::Evaluacion;
use crate::respuesta::domain::entity::examen::Examen;
use crate::respuesta::domain::entity::pregunta::Pregunta;
use crate::respuesta::domain::entity::respuesta::Estado;
use crate::respuesta::domain::error::respuesta::RespuestaError;
use crate::respuesta::domain::value_object::id::RespuestaID;
use crate::respuesta::provider::repositorio::{
    RepositorioRespuestaLectura, RepositorioVencimientoRespuesta,
};
use quizz_common::domain::value_objects::zona_horaria::FechaHora;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct InputData {
    pub respuesta_id: String,
    /// `Some(dueño)` en la lectura de un postulante: solo obtiene su propia hoja. `None` en la
    /// lectura del personal, que puede ver cualquiera.
    pub postulante_id: Option<String>,
    pub ahora: FechaHora,
}

pub struct OutputData {
    pub id: String,
    pub postulante_id: String,
    pub fecha_tiempo_inicio: String,
    /// Segundos dedicados (hasta el fin, o hasta ahora si sigue en proceso).
    pub fecha_tiempo_transcurrido: Option<i64>,
    pub fecha_tiempo_fin: String,
    pub estado: Estado,
    pub evaluacion: OutputEvaluacion,
    pub revision: String,
    pub resultado: String,
}

pub struct OutputEvaluacion {
    pub id: String,
    pub nombre: String,
    pub descripcion: String,
    pub examenes: Vec<OutputExamen>,
}

impl From<Evaluacion> for OutputEvaluacion {
    fn from(evaluacion: Evaluacion) -> Self {
        Self {
            id: evaluacion.id.to_string(),
            nombre: evaluacion.nombre,
            descripcion: evaluacion.descripcion,
            examenes: evaluacion
                .examenes
                .into_iter()
                .map(|examen| examen.into())
                .collect(),
        }
    }
}

pub struct OutputExamen {
    pub id: String,
    pub titulo: String,
    pub descripcion: String,
    pub instrucciones: String,
    pub preguntas: Vec<OutputPregunta>,
    pub puntos_obtenidos: i64,
    pub observacion: String,
}

impl From<Examen> for OutputExamen {
    fn from(examen: Examen) -> Self {
        let puntos_obtenidos = examen.puntos_obtenidos();
        Self {
            id: examen.id.to_string(),
            titulo: examen.titulo,
            descripcion: examen.descripcion,
            instrucciones: examen.instrucciones,
            preguntas: examen
                .preguntas
                .into_iter()
                .map(|pregunta| pregunta.into())
                .collect(),
            puntos_obtenidos,
            observacion: examen.observacion,
        }
    }
}

pub struct OutputPregunta {
    pub id: String,
    pub contenido: String,
    pub tipo_de_pregunta: String,
    pub imagen_ref: String,
    pub alternativas: HashMap<String, String>,
    pub respuestas: Option<Vec<String>>,
    pub puntos: i64,
}

impl From<Pregunta> for OutputPregunta {
    fn from(pregunta: Pregunta) -> Self {
        Self {
            id: pregunta.id.to_string(),
            contenido: pregunta.contenido,
            tipo_de_pregunta: pregunta.tipo_de_pregunta.to_string(),
            imagen_ref: pregunta.imagen_ref.to_string(),
            alternativas: pregunta.alternativas,
            respuestas: pregunta.respuestas,
            puntos: pregunta.puntos,
        }
    }
}

/// Una hoja de respuestas con su evaluación, para el postulante dueño o para el personal.
pub struct ObtenerRespuesta<R> {
    repositorio: R,
}

impl<R: RepositorioRespuestaLectura + RepositorioVencimientoRespuesta> ObtenerRespuesta<R> {
    pub fn new(repositorio: R) -> Self {
        Self { repositorio }
    }

    pub async fn ejecutar(&self, input: InputData) -> Result<OutputData, RespuestaError> {
        let respuesta_id = RespuestaID::new(&input.respuesta_id)?;
        let postulante_id = input
            .postulante_id
            .as_deref()
            .map(PostulanteID::new)
            .transpose()?;

        let mut respuesta = self
            .repositorio
            .obtener(&respuesta_id, postulante_id.as_ref())
            .await?;

        if let Some(fin) = respuesta.aplicar_vencimiento(input.ahora)
            && !self
                .repositorio
                .vencer_en_proceso(&respuesta.id, fin)
                .await?
        {
            respuesta = self
                .repositorio
                .obtener(&respuesta_id, postulante_id.as_ref())
                .await?;
        }

        Ok(OutputData {
            fecha_tiempo_transcurrido: respuesta.segundos_transcurridos(input.ahora),
            id: respuesta.id.to_string(),
            postulante_id: respuesta.postulante.to_string(),
            fecha_tiempo_inicio: respuesta.fecha_tiempo_inicio,
            fecha_tiempo_fin: respuesta.fecha_tiempo_fin,
            estado: respuesta.estado,
            evaluacion: respuesta.evaluacion.into(),
            revision: respuesta.revision.to_string(),
            resultado: respuesta.resultado,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evaluacion::value_object::id::EvaluacionID;
    use crate::respuesta::domain::entity::respuesta::{
        DURACION_MAXIMA_EVALUACION_SEGUNDOS, Respuesta, Revision,
    };
    use crate::respuesta::provider::repositorio::{FiltroEnProceso, HojaEnProceso};
    use quizz_common::domain::value_objects::zona_horaria::formatear_rfc3339;
    use std::sync::{Arc, Mutex};

    const HOJA: &str = "0b9f1a52-3d4e-4f60-8a7b-9c0d1e2f3a4b";
    const DUENO: &str = "6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b";

    #[derive(Clone)]
    struct RepoLecturaFalso {
        estado: Arc<Mutex<Estado>>,
        inicio: String,
        fin: Arc<Mutex<String>>,
    }

    impl RepositorioRespuestaLectura for RepoLecturaFalso {
        async fn obtener(
            &self,
            respuesta_id: &RespuestaID,
            _postulante_id: Option<&PostulanteID>,
        ) -> Result<Respuesta, RespuestaError> {
            Ok(Respuesta {
                id: *respuesta_id,
                estado: *self.estado.lock().unwrap(),
                fecha_tiempo_inicio: self.inicio.clone(),
                fecha_tiempo_fin: self.fin.lock().unwrap().clone(),
                evaluacion: Evaluacion {
                    id: EvaluacionID::new("2cf52b7a-0ee3-43a9-9b89-4a8baaa22250").unwrap(),
                    nombre: "N".to_string(),
                    descripcion: "D".to_string(),
                    examenes: Vec::new(),
                },
                postulante: PostulanteID::new(DUENO).unwrap(),
                revision: Revision::SinIniciar,
                resultado: String::new(),
                revisado_por: None,
                firma: None,
                fecha_revision: None,
            })
        }
    }

    impl RepositorioVencimientoRespuesta for RepoLecturaFalso {
        async fn listar_en_proceso(
            &self,
            _: FiltroEnProceso<'_>,
        ) -> Result<Vec<HojaEnProceso>, RespuestaError> {
            Ok(Vec::new())
        }

        async fn vencer_en_proceso(
            &self,
            _: &RespuestaID,
            fecha_fin: FechaHora,
        ) -> Result<bool, RespuestaError> {
            let mut estado = self.estado.lock().unwrap();
            if *estado != Estado::EnProceso {
                return Ok(false);
            }
            *estado = Estado::TiempoExcedido;
            *self.fin.lock().unwrap() = formatear_rfc3339(&fecha_fin);
            Ok(true)
        }
    }

    #[tokio::test]
    async fn obtener_una_hoja_en_proceso_vencida_persiste_y_devuelve_tiempo_excedido() {
        let repo = RepoLecturaFalso {
            estado: Arc::new(Mutex::new(Estado::EnProceso)),
            inicio: "2026-10-08T08:00:00-05:00".to_string(),
            fin: Arc::new(Mutex::new(String::new())),
        };
        let salida = ObtenerRespuesta::new(repo.clone())
            .ejecutar(InputData {
                respuesta_id: HOJA.to_string(),
                postulante_id: Some(DUENO.to_string()),
                ahora: FechaHora::parse_rfc3339("2026-10-08T15:00:00-05:00").unwrap(),
            })
            .await
            .unwrap();

        assert_eq!(salida.estado, Estado::TiempoExcedido);
        assert_eq!(salida.fecha_tiempo_fin, "2026-10-08T12:00:00.000000-05:00");
        assert_eq!(
            salida.fecha_tiempo_transcurrido,
            Some(DURACION_MAXIMA_EVALUACION_SEGUNDOS)
        );
        assert_eq!(*repo.estado.lock().unwrap(), Estado::TiempoExcedido);
    }
}
