use crate::postulante::domain::value_object::id::PostulanteID;
use crate::respuesta::domain::entity::respuesta::{Estado, vencimiento_si_expiro};
use crate::respuesta::domain::error::respuesta::RespuestaError;
use crate::respuesta::domain::value_object::id::RespuestaID;
use crate::respuesta::provider::repositorio::{EstadoHoja, RepositorioEstadoRespuesta};
use quizz_common::domain::value_objects::zona_horaria::FechaHora;

pub struct InputData {
    pub id: String,
    /// Dueño de la hoja, tomado del token.
    pub postulante_id: String,
    pub ahora: FechaHora,
}

/// Inicia el examen: `Creado` -> `EnProceso` y registra la hora de inicio.
///
/// Es idempotente mientras siga dentro de las 4 horas (empezar un examen en proceso vigente no
/// hace nada) y atómico: si dos peticiones llegan a la vez, solo una registra la hora. Falla con
/// `RespuestaNoEncontrada` si la hoja no es del postulante, con `EvaluacionFinalizada` si ya
/// terminó y con `TiempoExcedido` si ya agotó su tiempo (pasándola a `TiempoExcedido` si aún
/// figuraba en `EnProceso`).
pub struct EmpezarExamen<R> {
    repositorio: R,
}

impl<R: RepositorioEstadoRespuesta> EmpezarExamen<R> {
    pub fn new(repositorio: R) -> Self {
        Self { repositorio }
    }

    pub async fn ejecutar(&self, in_: InputData) -> Result<(), RespuestaError> {
        let id = RespuestaID::new(&in_.id)?;
        let postulante_id = PostulanteID::new(&in_.postulante_id)?;

        let empezado = self
            .repositorio
            .transicionar(
                &id,
                &postulante_id,
                Estado::Creado,
                Estado::EnProceso,
                in_.ahora,
            )
            .await?;
        if empezado {
            return Ok(());
        }

        match self.repositorio.obtener_estado(&id, &postulante_id).await? {
            None => Err(RespuestaError::RespuestaNoEncontrada),
            Some(EstadoHoja {
                estado: Estado::EnProceso,
                fecha_tiempo_inicio,
            }) => {
                if let Some(fin) = vencimiento_si_expiro(&fecha_tiempo_inicio, in_.ahora) {
                    let _ = self
                        .repositorio
                        .transicionar(
                            &id,
                            &postulante_id,
                            Estado::EnProceso,
                            Estado::TiempoExcedido,
                            fin,
                        )
                        .await?;
                    Err(RespuestaError::TiempoExcedido)
                } else {
                    Ok(())
                }
            }
            Some(EstadoHoja {
                estado: Estado::Finalizado,
                ..
            }) => Err(RespuestaError::EvaluacionFinalizada),
            Some(EstadoHoja {
                estado: Estado::TiempoExcedido,
                ..
            }) => Err(RespuestaError::TiempoExcedido),
            Some(EstadoHoja {
                estado: Estado::Creado,
                ..
            }) => Err(RespuestaError::TransicionNoAplicada),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::respuesta::use_case::transicion_estado::{DUENO, HOJA, HojaEnMemoria, OTRO, ahora};

    async fn empezar(hoja: &HojaEnMemoria, postulante_id: &str) -> Result<(), RespuestaError> {
        EmpezarExamen::new(hoja.clone())
            .ejecutar(InputData {
                id: HOJA.to_string(),
                postulante_id: postulante_id.to_string(),
                ahora: ahora(),
            })
            .await
    }

    #[tokio::test]
    async fn empezar_pasa_a_en_proceso_y_registra_la_hora() {
        let hoja = HojaEnMemoria::en(Estado::Creado);
        empezar(&hoja, DUENO).await.unwrap();
        assert_eq!(hoja.estado(), Estado::EnProceso);
        assert_eq!(hoja.fecha(), Some(ahora()));
    }

    #[tokio::test]
    async fn empezar_un_examen_en_proceso_no_cambia_la_hora() {
        let hoja = HojaEnMemoria::en(Estado::EnProceso);
        empezar(&hoja, DUENO).await.unwrap();
        assert_eq!(hoja.fecha(), None);
    }

    #[tokio::test]
    async fn no_se_puede_empezar_un_examen_finalizado() {
        let hoja = HojaEnMemoria::en(Estado::Finalizado);
        let resultado = empezar(&hoja, DUENO).await;
        assert!(matches!(
            resultado,
            Err(RespuestaError::EvaluacionFinalizada)
        ));
    }

    #[tokio::test]
    async fn otro_postulante_no_puede_empezar_la_hoja() {
        let hoja = HojaEnMemoria::en(Estado::Creado);
        let resultado = empezar(&hoja, OTRO).await;
        assert!(matches!(
            resultado,
            Err(RespuestaError::RespuestaNoEncontrada)
        ));
        assert_eq!(hoja.estado(), Estado::Creado);
    }

    #[tokio::test]
    async fn si_otra_peticion_lo_empezo_primero_es_idempotente() {
        let mut hoja = HojaEnMemoria::en(Estado::Creado);
        hoja.perder_carrera = Some(Estado::EnProceso);
        empezar(&hoja, DUENO).await.unwrap();
        assert_eq!(hoja.fecha(), None);
    }

    #[tokio::test]
    async fn empezar_un_examen_cuyo_tiempo_ya_expiro_lo_pasa_a_tiempo_excedido() {
        let hoja = HojaEnMemoria::en_proceso_desde("2026-10-08T06:00:00-05:00");
        let resultado = empezar(&hoja, DUENO).await;
        assert!(matches!(resultado, Err(RespuestaError::TiempoExcedido)));
        assert_eq!(hoja.estado(), Estado::TiempoExcedido);
        assert_eq!(hoja.fecha(), Some(ahora()));
    }

    #[tokio::test]
    async fn no_se_puede_empezar_un_examen_con_tiempo_excedido() {
        let hoja = HojaEnMemoria::en(Estado::TiempoExcedido);
        let resultado = empezar(&hoja, DUENO).await;
        assert!(matches!(resultado, Err(RespuestaError::TiempoExcedido)));
    }
}
