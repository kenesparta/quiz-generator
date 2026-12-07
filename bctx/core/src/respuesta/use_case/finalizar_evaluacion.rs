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

/// Finaliza el examen: `EnProceso` -> `Finalizado` y registra la hora de fin.
///
/// Si han pasado 4 horas o más desde el inicio, no permite cerrarlo como `Finalizado`: pasa la
/// hoja a `TiempoExcedido` con `fecha_tiempo_fin = inicio + 4 h` y responde `TiempoExcedido`.
/// Es idempotente cuando ya estaba en `Finalizado`.
pub struct FinalizarEvaluacion<R> {
    repositorio: R,
}

impl<R: RepositorioEstadoRespuesta> FinalizarEvaluacion<R> {
    pub fn new(repositorio: R) -> Self {
        Self { repositorio }
    }

    pub async fn ejecutar(&self, in_: InputData) -> Result<(), RespuestaError> {
        let id = RespuestaID::new(&in_.id)?;
        let postulante_id = PostulanteID::new(&in_.postulante_id)?;

        let Some(actual) = self.repositorio.obtener_estado(&id, &postulante_id).await? else {
            return Err(RespuestaError::RespuestaNoEncontrada);
        };

        match actual.estado {
            Estado::Finalizado => return Ok(()),
            Estado::TiempoExcedido => return Err(RespuestaError::TiempoExcedido),
            Estado::Creado => return Err(RespuestaError::EvaluacionNoEstaEnProceso),
            Estado::EnProceso => {}
        }

        if let Some(fin) = vencimiento_si_expiro(&actual.fecha_tiempo_inicio, in_.ahora) {
            if self
                .repositorio
                .transicionar(
                    &id,
                    &postulante_id,
                    Estado::EnProceso,
                    Estado::TiempoExcedido,
                    fin,
                )
                .await?
            {
                return Err(RespuestaError::TiempoExcedido);
            }
        } else if self
            .repositorio
            .transicionar(
                &id,
                &postulante_id,
                Estado::EnProceso,
                Estado::Finalizado,
                in_.ahora,
            )
            .await?
        {
            return Ok(());
        }

        match self.repositorio.obtener_estado(&id, &postulante_id).await? {
            None => Err(RespuestaError::RespuestaNoEncontrada),
            Some(EstadoHoja {
                estado: Estado::Finalizado,
                ..
            }) => Ok(()),
            Some(EstadoHoja {
                estado: Estado::TiempoExcedido,
                ..
            }) => Err(RespuestaError::TiempoExcedido),
            Some(EstadoHoja {
                estado: Estado::Creado,
                ..
            }) => Err(RespuestaError::EvaluacionNoEstaEnProceso),
            Some(EstadoHoja {
                estado: Estado::EnProceso,
                ..
            }) => Err(RespuestaError::TransicionNoAplicada),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::respuesta::use_case::transicion_estado::{DUENO, HOJA, HojaEnMemoria, OTRO, ahora};

    async fn finalizar(hoja: &HojaEnMemoria, postulante_id: &str) -> Result<(), RespuestaError> {
        FinalizarEvaluacion::new(hoja.clone())
            .ejecutar(InputData {
                id: HOJA.to_string(),
                postulante_id: postulante_id.to_string(),
                ahora: ahora(),
            })
            .await
    }

    #[tokio::test]
    async fn finalizar_pasa_a_finalizado_y_registra_la_hora() {
        let hoja = HojaEnMemoria::en(Estado::EnProceso);
        finalizar(&hoja, DUENO).await.unwrap();
        assert_eq!(hoja.estado(), Estado::Finalizado);
        assert_eq!(hoja.fecha(), Some(ahora()));
    }

    #[tokio::test]
    async fn finalizar_dos_veces_no_cambia_la_hora() {
        let hoja = HojaEnMemoria::en(Estado::Finalizado);
        finalizar(&hoja, DUENO).await.unwrap();
        assert_eq!(hoja.fecha(), None);
    }

    #[tokio::test]
    async fn no_se_puede_finalizar_sin_empezar() {
        let hoja = HojaEnMemoria::en(Estado::Creado);
        let resultado = finalizar(&hoja, DUENO).await;
        assert!(matches!(
            resultado,
            Err(RespuestaError::EvaluacionNoEstaEnProceso)
        ));
        assert_eq!(hoja.estado(), Estado::Creado);
    }

    #[tokio::test]
    async fn otro_postulante_no_puede_finalizar_la_hoja() {
        let hoja = HojaEnMemoria::en(Estado::EnProceso);
        let resultado = finalizar(&hoja, OTRO).await;
        assert!(matches!(
            resultado,
            Err(RespuestaError::RespuestaNoEncontrada)
        ));
        assert_eq!(hoja.estado(), Estado::EnProceso);
    }

    #[tokio::test]
    async fn finalizar_pasadas_las_cuatro_horas_marca_tiempo_excedido_con_hora_limite() {
        let hoja = HojaEnMemoria::en_proceso_desde("2026-10-08T05:30:00-05:00");
        let resultado = finalizar(&hoja, DUENO).await;
        assert!(matches!(resultado, Err(RespuestaError::TiempoExcedido)));
        assert_eq!(hoja.estado(), Estado::TiempoExcedido);
        let limite = FechaHora::parse_rfc3339("2026-10-08T09:30:00-05:00").unwrap();
        assert_eq!(hoja.fecha(), Some(limite));
    }

    #[tokio::test]
    async fn finalizar_una_hoja_ya_en_tiempo_excedido_falla_con_tiempo_excedido() {
        let hoja = HojaEnMemoria::en(Estado::TiempoExcedido);
        let resultado = finalizar(&hoja, DUENO).await;
        assert!(matches!(resultado, Err(RespuestaError::TiempoExcedido)));
        assert_eq!(hoja.fecha(), None);
    }
}
