use crate::mongo::evaluacion::write::EvaluacionMongo;
use crate::mongo::postulante::write::PostulanteMongo;
use crate::mongo::repositorio::{MongoRepository, es_clave_duplicada};
use crate::mongo::respuesta::RespuestaMongo;
use crate::mongo::respuesta::documento::{EvaluacionMongoDTO, RespuestaMongoDTO};
use futures::TryStreamExt;
use mongodb::bson;
use mongodb::bson::{Bson, Document, doc};
use quizz_common::domain::value_objects::zona_horaria::{FechaHora, formatear_rfc3339};
use quizz_core::evaluacion::domain::value_object::evaluacion_estado::EvaluacionEstado;
use quizz_core::evaluacion::value_object::id::EvaluacionID;
use quizz_core::postulante::domain::value_object::id::PostulanteID;
use quizz_core::pregunta::domain::value_object::tipo_pregunta::TipoPregunta;
use quizz_core::respuesta::domain::entity::pregunta::{PreguntaACorregir, Puntaje};
use quizz_core::respuesta::domain::entity::respuesta::{Estado, RespuestaEvaluacion, Revision};
use quizz_core::respuesta::domain::error::respuesta::RespuestaError;
use quizz_core::respuesta::domain::value_object::id::RespuestaID;
use quizz_core::respuesta::provider::repositorio::{
    EstadoHoja, FiltroEnProceso, HojaEnProceso, RepositorioEstadoRespuesta,
    RepositorioRespuestaEscritura, RepositorioVencimientoRespuesta,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::str::FromStr;
use tracing::error;

/// Registra el error del driver (que de otro modo se perdería) y lo traduce a un error del
/// dominio sin detalles.
fn error_bd(contexto: &'static str) -> impl FnOnce(mongodb::error::Error) -> RespuestaError {
    move |e| {
        error!("mongo, {contexto}: {e}");
        RespuestaError::DatabaseError
    }
}

/// Filtro de una hoja de respuestas de un postulante: toda lectura o escritura de la hoja en
/// nombre del postulante lo usa, así nunca toca la hoja de otro.
fn filtro_hoja(id: &RespuestaID, postulante_id: &PostulanteID) -> Document {
    doc! { "_id": id.to_string(), "postulante_id": postulante_id.to_string() }
}

/// La parte de la hoja que hace falta para corregir (sin enunciados ni imágenes).
#[derive(Deserialize)]
struct HojaParaCorregir {
    estado: String,
    #[serde(default)]
    fecha_tiempo_inicio: String,
    evaluacion: EvaluacionParaCorregir,
}

#[derive(Deserialize)]
struct FilaEstadoHoja {
    estado: String,
    #[serde(default)]
    fecha_tiempo_inicio: String,
}

#[derive(Deserialize)]
struct FilaEnProceso {
    #[serde(rename = "_id")]
    id: String,
    #[serde(default)]
    fecha_tiempo_inicio: String,
}

#[derive(Deserialize)]
struct EvaluacionParaCorregir {
    examenes: Vec<ExamenParaCorregir>,
}

#[derive(Deserialize)]
struct ExamenParaCorregir {
    #[serde(rename = "_id")]
    id: String,
    #[serde(default)]
    preguntas: Vec<PreguntaParaCorregir>,
}

#[derive(Deserialize)]
struct PreguntaParaCorregir {
    #[serde(rename = "_id")]
    id: String,
    tipo_de_pregunta: String,
    #[serde(default)]
    alternativas: HashMap<String, String>,
    #[serde(default)]
    puntaje: HashMap<String, Bson>,
}

/// Puntos guardados como entero de 32 o 64 bits; un valor negativo o fuera de rango es un dato
/// corrupto, no se trunca.
fn leer_puntos(valor: &Bson) -> Option<u32> {
    match valor {
        Bson::Int32(n) => u32::try_from(*n).ok(),
        Bson::Int64(n) => u32::try_from(*n).ok(),
        _ => None,
    }
}

impl RepositorioRespuestaEscritura for RespuestaMongo {
    async fn asignar_evaluacion(
        &self,
        id: &RespuestaID,
        evaluacion_id: EvaluacionID,
        postulante_id: PostulanteID,
    ) -> Result<(), RespuestaError> {
        let (evaluacion_id, postulante_id) = (evaluacion_id.to_string(), postulante_id.to_string());
        let (respuestas, postulantes, evaluaciones) = (
            self.get_collection(),
            PostulanteMongo::new(self.get_db().clone()).get_collection(),
            EvaluacionMongo::new(self.get_db().clone()).get_collection(),
        );

        // Lecturas independientes, en paralelo. La comprobación de duplicados es solo un
        // atajo para responder rápido: quien lo garantiza es el índice único.
        let (existente, postulante, evaluacion) = tokio::try_join!(
            respuestas
                .find_one(
                    doc! { "postulante_id": &postulante_id, "evaluacion._id": &evaluacion_id }
                )
                .projection(doc! { "_id": 1 }),
            postulantes
                .find_one(doc! { "_id": &postulante_id })
                .projection(doc! { "_id": 1 }),
            evaluaciones.find_one(doc! { "_id": &evaluacion_id }),
        )
        .map_err(error_bd("leer los datos de la asignacion"))?;

        if existente.is_some() {
            return Err(RespuestaError::EvaluacionAlreadyAssigned);
        }
        if postulante.is_none() {
            return Err(RespuestaError::PostulanteRespuestaNotFound);
        }
        let evaluacion = evaluacion.ok_or(RespuestaError::EvaluacionRespuestaNotFound)?;
        // Un borrador guarda solo ids de exámenes: no se puede copiar a una hoja.
        if evaluacion.get_str("estado").ok() != Some(&EvaluacionEstado::Publicado.to_string()) {
            return Err(RespuestaError::EvaluacionNoPublicada);
        }
        let evaluacion: EvaluacionMongoDTO = bson::from_document(evaluacion).map_err(|e| {
            error!("evaluacion publicada {evaluacion_id} ilegible: {e}");
            RespuestaError::DatabaseError
        })?;

        let hoja = bson::to_document(&RespuestaMongoDTO {
            id: id.to_string(),
            evaluacion,
            postulante_id,
            fecha_tiempo_inicio: String::new(),
            fecha_tiempo_fin: String::new(),
            estado: Estado::Creado.to_string(),
            revision: Revision::SinIniciar.to_string(),
        })
        .map_err(|e| {
            error!("no se pudo serializar la hoja {id}: {e}");
            RespuestaError::DatabaseError
        })?;

        match respuestas.insert_one(hoja).await {
            Ok(_) => Ok(()),
            Err(e) if es_clave_duplicada(&e) => Err(RespuestaError::EvaluacionAlreadyAssigned),
            Err(e) => Err(error_bd("guardar la asignacion")(e)),
        }
    }

    async fn responder_evaluacion(
        &self,
        contestacion: &RespuestaEvaluacion,
    ) -> Result<bool, RespuestaError> {
        let mut filtro = filtro_hoja(&contestacion.id, &contestacion.postulante_id);
        filtro.insert("estado", Estado::EnProceso.to_string());
        filtro.insert("evaluacion.examenes._id", &contestacion.examen_id);
        filtro.insert(
            "evaluacion.examenes.preguntas._id",
            &contestacion.pregunta_id,
        );

        let actualizacion = doc! {
            "$set": {
                "evaluacion.examenes.$[examen].preguntas.$[pregunta].respuestas": &contestacion.respuestas,
                "evaluacion.examenes.$[examen].preguntas.$[pregunta].puntos": i64::from(contestacion.puntos),
            }
        };
        let array_filters = vec![
            doc! { "examen._id": &contestacion.examen_id },
            doc! { "pregunta._id": &contestacion.pregunta_id },
        ];

        let resultado = self
            .get_collection()
            .update_one(filtro, actualizacion)
            .array_filters(array_filters)
            .await
            .map_err(error_bd("guardar la contestacion"))?;
        Ok(resultado.matched_count > 0)
    }

    async fn obtener_pregunta(
        &self,
        contestacion: &RespuestaEvaluacion,
    ) -> Result<PreguntaACorregir, RespuestaError> {
        let documento = self
            .get_collection()
            .find_one(filtro_hoja(&contestacion.id, &contestacion.postulante_id))
            .projection(doc! {
                "estado": 1,
                "fecha_tiempo_inicio": 1,
                "evaluacion.examenes._id": 1,
                "evaluacion.examenes.preguntas._id": 1,
                "evaluacion.examenes.preguntas.tipo_de_pregunta": 1,
                "evaluacion.examenes.preguntas.alternativas": 1,
                "evaluacion.examenes.preguntas.puntaje": 1,
            })
            .await
            .map_err(error_bd("leer la pregunta a corregir"))?
            .ok_or(RespuestaError::RespuestaNoEncontrada)?;

        let hoja: HojaParaCorregir = bson::from_document(documento).map_err(|e| {
            error!("hoja {} ilegible: {e}", contestacion.id);
            RespuestaError::DatabaseError
        })?;

        let pregunta = hoja
            .evaluacion
            .examenes
            .into_iter()
            .find(|examen| examen.id == contestacion.examen_id)
            .ok_or(RespuestaError::ExamenNotFound)?
            .preguntas
            .into_iter()
            .find(|pregunta| pregunta.id == contestacion.pregunta_id)
            .ok_or(RespuestaError::PreguntaNotFound)?;

        let dato_corrupto = |campo: &str| {
            error!("hoja {}: {campo} no valido", contestacion.id);
            RespuestaError::DatabaseError
        };
        let puntaje = pregunta
            .puntaje
            .iter()
            .map(|(clave, valor)| Some((clave.clone(), leer_puntos(valor)?)))
            .collect::<Option<Puntaje>>()
            .ok_or_else(|| dato_corrupto("puntaje"))?;

        Ok(PreguntaACorregir {
            estado: Estado::from_str(&hoja.estado).map_err(|_| dato_corrupto("estado"))?,
            fecha_tiempo_inicio: hoja.fecha_tiempo_inicio,
            tipo_de_pregunta: TipoPregunta::from_str(&pregunta.tipo_de_pregunta)
                .map_err(|_| dato_corrupto("tipo_de_pregunta"))?,
            alternativas: pregunta.alternativas,
            puntaje,
        })
    }

    async fn marcar_tiempo_excedido(
        &self,
        id: &RespuestaID,
        postulante_id: &PostulanteID,
        fecha_fin: FechaHora,
    ) -> Result<bool, RespuestaError> {
        <Self as RepositorioEstadoRespuesta>::transicionar(
            self,
            id,
            postulante_id,
            Estado::EnProceso,
            Estado::TiempoExcedido,
            fecha_fin,
        )
        .await
    }
}

/// Estado de las hojas de respuestas: lecturas y transiciones siempre filtradas por el dueño.
impl RepositorioEstadoRespuesta for RespuestaMongo {
    async fn obtener_estado(
        &self,
        id: &RespuestaID,
        postulante_id: &PostulanteID,
    ) -> Result<Option<EstadoHoja>, RespuestaError> {
        let Some(fila) = self
            .get_collection()
            .clone_with_type::<FilaEstadoHoja>()
            .find_one(filtro_hoja(id, postulante_id))
            .projection(doc! { "estado": 1, "fecha_tiempo_inicio": 1 })
            .await
            .map_err(error_bd("leer el estado"))?
        else {
            return Ok(None);
        };

        let estado = Estado::from_str(&fila.estado).map_err(|_| {
            error!("hoja {id}: estado no valido");
            RespuestaError::DatabaseError
        })?;
        Ok(Some(EstadoHoja {
            estado,
            fecha_tiempo_inicio: fila.fecha_tiempo_inicio,
        }))
    }

    async fn transicionar(
        &self,
        id: &RespuestaID,
        postulante_id: &PostulanteID,
        desde: Estado,
        hacia: Estado,
        fecha: FechaHora,
    ) -> Result<bool, RespuestaError> {
        let campo_fecha = match hacia {
            Estado::EnProceso => "fecha_tiempo_inicio",
            Estado::Finalizado | Estado::TiempoExcedido => "fecha_tiempo_fin",
            Estado::Creado => return Err(RespuestaError::TransicionNoAplicada),
        };

        // El estado esperado va en el filtro: comprobar y escribir es una sola operación, así
        // dos peticiones simultáneas no pueden aplicar la misma transición dos veces.
        let mut filtro = filtro_hoja(id, postulante_id);
        filtro.insert("estado", desde.to_string());
        let actualizacion = doc! {
            "$set": { "estado": hacia.to_string(), campo_fecha: formatear_rfc3339(&fecha) }
        };

        let resultado = self
            .get_collection()
            .update_one(filtro, actualizacion)
            .await
            .map_err(error_bd("cambiar el estado"))?;
        Ok(resultado.matched_count > 0)
    }
}

impl RepositorioVencimientoRespuesta for RespuestaMongo {
    async fn listar_en_proceso(
        &self,
        filtro: FiltroEnProceso<'_>,
    ) -> Result<Vec<HojaEnProceso>, RespuestaError> {
        let mut consulta = doc! { "estado": Estado::EnProceso.to_string() };
        match filtro {
            FiltroEnProceso::Todas => {}
            FiltroEnProceso::PorHoja(id) => {
                consulta.insert("_id", id.to_string());
            }
            FiltroEnProceso::PorPostulante(postulante_id) => {
                consulta.insert("postulante_id", postulante_id.to_string());
            }
        }

        let filas: Vec<FilaEnProceso> = self
            .get_collection()
            .clone_with_type::<FilaEnProceso>()
            .find(consulta)
            .projection(doc! { "_id": 1, "fecha_tiempo_inicio": 1 })
            .await
            .map_err(error_bd("listar hojas en proceso"))?
            .try_collect()
            .await
            .map_err(error_bd("leer hojas en proceso"))?;

        filas
            .into_iter()
            .map(|fila| {
                let id = RespuestaID::new(&fila.id).map_err(|_| {
                    error!("hoja en proceso con _id no valido: {:?}", fila.id);
                    RespuestaError::DatabaseError
                })?;
                Ok(HojaEnProceso {
                    id,
                    fecha_tiempo_inicio: fila.fecha_tiempo_inicio,
                })
            })
            .collect()
    }

    async fn vencer_en_proceso(
        &self,
        id: &RespuestaID,
        fecha_fin: FechaHora,
    ) -> Result<bool, RespuestaError> {
        let filtro = doc! {
            "_id": id.to_string(),
            "estado": Estado::EnProceso.to_string(),
        };
        let actualizacion = doc! {
            "$set": {
                "estado": Estado::TiempoExcedido.to_string(),
                "fecha_tiempo_fin": formatear_rfc3339(&fecha_fin),
            }
        };

        let resultado = self
            .get_collection()
            .update_one(filtro, actualizacion)
            .await
            .map_err(error_bd("marcar tiempo excedido"))?;
        Ok(resultado.matched_count > 0)
    }
}
