use crate::postulante::domain::value_object::id::PostulanteID;
use crate::respuesta::domain::entity::pregunta::corregir_respuesta;
use crate::respuesta::domain::entity::respuesta::{
    Estado, RespuestaEvaluacion, vencimiento_si_expiro,
};
use crate::respuesta::domain::error::respuesta::RespuestaError;
use crate::respuesta::domain::value_object::id::RespuestaID;
use crate::respuesta::provider::repositorio::RepositorioRespuestaEscritura;
use quizz_common::domain::value_objects::zona_horaria::FechaHora;

#[derive(Debug, Clone)]
pub struct InputData {
    pub id: String,
    /// Dueño de la hoja, tomado del token: nunca del cuerpo ni de la ruta.
    pub postulante_id: String,
    pub examen_id: String,
    pub pregunta_id: String,
    pub respuestas: Vec<String>,
    pub ahora: FechaHora,
}

/// Guarda la contestación de una pregunta con sus puntos.
///
/// Solo el dueño de la hoja puede contestar, y solo mientras está en proceso y dentro de las 4
/// horas desde `fecha_tiempo_inicio`: si el tiempo ya se agotó, pasa la hoja a `TiempoExcedido` y
/// rechaza la contestación sin guardarla.
pub struct ResponderEvaluacion<R> {
    repositorio: R,
}

impl<R: RepositorioRespuestaEscritura> ResponderEvaluacion<R> {
    pub fn new(repositorio: R) -> Self {
        Self { repositorio }
    }

    pub async fn ejecutar(&self, in_: InputData) -> Result<(), RespuestaError> {
        let mut contestacion = RespuestaEvaluacion {
            id: RespuestaID::new(&in_.id)?,
            postulante_id: PostulanteID::new(&in_.postulante_id)?,
            examen_id: in_.examen_id,
            pregunta_id: in_.pregunta_id,
            puntos: 0,
            respuestas: in_.respuestas,
        };

        let pregunta = self.repositorio.obtener_pregunta(&contestacion).await?;
        match pregunta.estado {
            Estado::EnProceso => {
                if let Some(fin) = vencimiento_si_expiro(&pregunta.fecha_tiempo_inicio, in_.ahora) {
                    let _ = self
                        .repositorio
                        .marcar_tiempo_excedido(&contestacion.id, &contestacion.postulante_id, fin)
                        .await?;
                    return Err(RespuestaError::TiempoExcedido);
                }
            }
            Estado::Finalizado => return Err(RespuestaError::EvaluacionFinalizada),
            Estado::TiempoExcedido => return Err(RespuestaError::TiempoExcedido),
            Estado::Creado => return Err(RespuestaError::EvaluacionNoEstaEnProceso),
        }

        contestacion.puntos = corregir_respuesta(
            &pregunta.tipo_de_pregunta,
            &contestacion.respuestas,
            &pregunta.alternativas,
            &pregunta.puntaje,
        )?;

        if !self.repositorio.responder_evaluacion(&contestacion).await? {
            // La hoja dejó de estar en proceso entre la lectura y la escritura.
            return match self
                .repositorio
                .obtener_pregunta(&contestacion)
                .await
                .map(|p| p.estado)
            {
                Ok(Estado::TiempoExcedido) => Err(RespuestaError::TiempoExcedido),
                _ => Err(RespuestaError::EvaluacionFinalizada),
            };
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evaluacion::value_object::id::EvaluacionID;
    use crate::pregunta::domain::value_object::tipo_pregunta::TipoPregunta;
    use crate::respuesta::domain::entity::pregunta::PreguntaACorregir;
    use crate::respuesta::use_case::transicion_estado::{DUENO, HOJA, OTRO, ahora};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    /// Contestaciones guardadas: respuestas y puntos.
    type Guardadas = Arc<Mutex<Vec<(Vec<String>, u32)>>>;

    /// Una hoja de `DUENO` con una pregunta cuya respuesta correcta es "A" (4 puntos).
    #[derive(Clone)]
    struct HojaFalsa {
        estado: Arc<Mutex<Estado>>,
        inicio: String,
        vencida_en: Arc<Mutex<Option<FechaHora>>>,
        /// El estado al escribir, si otra petición lo cambió entre la lectura y la escritura.
        estado_al_escribir: Option<Estado>,
        guardadas: Guardadas,
    }

    impl HojaFalsa {
        fn en(estado: Estado) -> Self {
            Self {
                estado: Arc::new(Mutex::new(estado)),
                inicio: "2026-10-08T09:00:00-05:00".to_string(),
                vencida_en: Arc::default(),
                estado_al_escribir: None,
                guardadas: Arc::default(),
            }
        }

        fn en_proceso_desde(inicio: &str) -> Self {
            Self {
                inicio: inicio.to_string(),
                ..Self::en(Estado::EnProceso)
            }
        }

        fn es_del_dueno(contestacion: &RespuestaEvaluacion) -> bool {
            contestacion.id.to_string() == HOJA && contestacion.postulante_id.to_string() == DUENO
        }
    }

    impl RepositorioRespuestaEscritura for HojaFalsa {
        async fn asignar_evaluacion(
            &self,
            _: &RespuestaID,
            _: EvaluacionID,
            _: PostulanteID,
        ) -> Result<(), RespuestaError> {
            Err(RespuestaError::DatabaseError)
        }

        async fn responder_evaluacion(
            &self,
            contestacion: &RespuestaEvaluacion,
        ) -> Result<bool, RespuestaError> {
            if let Some(nuevo) = self.estado_al_escribir {
                *self.estado.lock().unwrap() = nuevo;
            }
            let estado = *self.estado.lock().unwrap();
            if !Self::es_del_dueno(contestacion) || estado != Estado::EnProceso {
                return Ok(false);
            }
            self.guardadas
                .lock()
                .unwrap()
                .push((contestacion.respuestas.clone(), contestacion.puntos));
            Ok(true)
        }

        async fn obtener_pregunta(
            &self,
            contestacion: &RespuestaEvaluacion,
        ) -> Result<PreguntaACorregir, RespuestaError> {
            if !Self::es_del_dueno(contestacion) {
                return Err(RespuestaError::RespuestaNoEncontrada);
            }
            Ok(PreguntaACorregir {
                estado: *self.estado.lock().unwrap(),
                fecha_tiempo_inicio: self.inicio.clone(),
                tipo_de_pregunta: TipoPregunta::AlternativaUnica,
                alternativas: HashMap::from([
                    ("A".to_string(), "Sí".to_string()),
                    ("B".to_string(), "No".to_string()),
                ]),
                puntaje: HashMap::from([("A".to_string(), 4)]),
            })
        }

        async fn marcar_tiempo_excedido(
            &self,
            id: &RespuestaID,
            postulante_id: &PostulanteID,
            fecha_fin: FechaHora,
        ) -> Result<bool, RespuestaError> {
            let mut estado = self.estado.lock().unwrap();
            if id.to_string() != HOJA
                || postulante_id.to_string() != DUENO
                || *estado != Estado::EnProceso
            {
                return Ok(false);
            }
            *estado = Estado::TiempoExcedido;
            *self.vencida_en.lock().unwrap() = Some(fecha_fin);
            Ok(true)
        }
    }

    async fn contestar(hoja: &HojaFalsa, postulante_id: &str) -> Result<(), RespuestaError> {
        ResponderEvaluacion::new(hoja.clone())
            .ejecutar(InputData {
                id: HOJA.to_string(),
                postulante_id: postulante_id.to_string(),
                examen_id: "examen".to_string(),
                pregunta_id: "pregunta".to_string(),
                respuestas: vec!["A".to_string()],
                ahora: ahora(),
            })
            .await
    }

    #[tokio::test]
    async fn guarda_la_respuesta_con_sus_puntos() {
        let hoja = HojaFalsa::en(Estado::EnProceso);
        contestar(&hoja, DUENO).await.unwrap();
        assert_eq!(
            *hoja.guardadas.lock().unwrap(),
            [(vec!["A".to_string()], 4)]
        );
    }

    #[tokio::test]
    async fn una_respuesta_no_valida_no_se_guarda() {
        let hoja = HojaFalsa::en(Estado::EnProceso);
        let resultado = ResponderEvaluacion::new(hoja.clone())
            .ejecutar(InputData {
                id: HOJA.to_string(),
                postulante_id: DUENO.to_string(),
                examen_id: "examen".to_string(),
                pregunta_id: "pregunta".to_string(),
                respuestas: vec!["A".to_string(), "A".to_string()],
                ahora: ahora(),
            })
            .await;
        assert!(matches!(
            resultado,
            Err(RespuestaError::CantidadDeRespuestasNoValida)
        ));
        assert!(hoja.guardadas.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn otro_postulante_no_puede_contestar_la_hoja() {
        let hoja = HojaFalsa::en(Estado::EnProceso);
        let resultado = contestar(&hoja, OTRO).await;
        assert!(matches!(
            resultado,
            Err(RespuestaError::RespuestaNoEncontrada)
        ));
        assert!(hoja.guardadas.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn no_se_puede_contestar_antes_de_empezar_ni_despues_de_cerrar() {
        for (estado, esperado) in [
            (Estado::Creado, "no esta en proceso"),
            (Estado::Finalizado, "finalizada"),
            (Estado::TiempoExcedido, "excedido"),
        ] {
            let hoja = HojaFalsa::en(estado);
            let error = contestar(&hoja, DUENO).await.unwrap_err();
            assert!(error.to_string().contains(esperado), "{estado}: {error}");
            assert!(hoja.guardadas.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn contestar_pasadas_las_cuatro_horas_marca_tiempo_excedido_y_no_guarda() {
        let hoja = HojaFalsa::en_proceso_desde("2026-10-08T06:00:00-05:00");
        let resultado = contestar(&hoja, DUENO).await;
        assert!(matches!(resultado, Err(RespuestaError::TiempoExcedido)));
        assert_eq!(*hoja.estado.lock().unwrap(), Estado::TiempoExcedido);
        assert_eq!(*hoja.vencida_en.lock().unwrap(), Some(ahora()));
        assert!(hoja.guardadas.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn si_se_finaliza_mientras_contesta_la_respuesta_se_rechaza() {
        let mut hoja = HojaFalsa::en(Estado::EnProceso);
        hoja.estado_al_escribir = Some(Estado::Finalizado);
        let resultado = contestar(&hoja, DUENO).await;
        assert!(matches!(
            resultado,
            Err(RespuestaError::EvaluacionFinalizada)
        ));
    }

    #[tokio::test]
    async fn si_vence_mientras_contesta_la_respuesta_se_rechaza_con_tiempo_excedido() {
        let mut hoja = HojaFalsa::en(Estado::EnProceso);
        hoja.estado_al_escribir = Some(Estado::TiempoExcedido);
        let resultado = contestar(&hoja, DUENO).await;
        assert!(matches!(resultado, Err(RespuestaError::TiempoExcedido)));
    }
}
