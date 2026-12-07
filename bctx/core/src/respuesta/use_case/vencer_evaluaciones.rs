use crate::respuesta::domain::entity::respuesta::vencimiento_si_expiro;
use crate::respuesta::domain::error::respuesta::RespuestaError;
use crate::respuesta::provider::repositorio::{FiltroEnProceso, RepositorioVencimientoRespuesta};
use quizz_common::domain::value_objects::zona_horaria::FechaHora;

/// Pasa a `TiempoExcedido` (con `fecha_tiempo_fin = fecha_tiempo_inicio + 4 h`) todas las hojas
/// en `EnProceso` dentro de `filtro` cuyo plazo de 4 horas ya se agotó respecto a `ahora`.
///
/// Devuelve cuántas hojas cambiaron efectivamente de estado.
pub async fn vencer_hojas_en_proceso<R: RepositorioVencimientoRespuesta>(
    repo: &R,
    filtro: FiltroEnProceso<'_>,
    ahora: FechaHora,
) -> Result<usize, RespuestaError> {
    let en_proceso = repo.listar_en_proceso(filtro).await?;
    let mut vencidas = 0;
    for hoja in en_proceso {
        if let Some(fin) = vencimiento_si_expiro(&hoja.fecha_tiempo_inicio, ahora)
            && repo.vencer_en_proceso(&hoja.id, fin).await?
        {
            vencidas += 1;
        }
    }
    Ok(vencidas)
}

/// Cierra por vencimiento todas las evaluaciones en proceso cuyo límite de 4 horas expiró.
pub struct VencerEvaluaciones<R> {
    repo: R,
}

impl<R: RepositorioVencimientoRespuesta> VencerEvaluaciones<R> {
    pub fn new(repo: R) -> Self {
        Self { repo }
    }

    pub async fn ejecutar(&self, ahora: FechaHora) -> Result<usize, RespuestaError> {
        vencer_hojas_en_proceso(&self.repo, FiltroEnProceso::Todas, ahora).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::respuesta::domain::entity::respuesta::Estado;
    use crate::respuesta::domain::value_object::id::RespuestaID;
    use crate::respuesta::provider::repositorio::HojaEnProceso;
    use quizz_common::domain::value_objects::zona_horaria::formatear_rfc3339;
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    struct RegistroFalso {
        id: RespuestaID,
        estado: Estado,
        inicio: String,
        fin: String,
    }

    #[derive(Clone, Default)]
    struct RepoVencimientoFalso {
        hojas: Arc<Mutex<Vec<RegistroFalso>>>,
    }

    impl RepositorioVencimientoRespuesta for RepoVencimientoFalso {
        async fn listar_en_proceso(
            &self,
            filtro: FiltroEnProceso<'_>,
        ) -> Result<Vec<HojaEnProceso>, RespuestaError> {
            let guard = self.hojas.lock().unwrap();
            Ok(guard
                .iter()
                .filter(|h| h.estado == Estado::EnProceso)
                .filter(|h| match filtro {
                    FiltroEnProceso::Todas => true,
                    FiltroEnProceso::PorHoja(id) => &h.id == id,
                    FiltroEnProceso::PorPostulante(_) => true,
                })
                .map(|h| HojaEnProceso {
                    id: h.id,
                    fecha_tiempo_inicio: h.inicio.clone(),
                })
                .collect())
        }

        async fn vencer_en_proceso(
            &self,
            id: &RespuestaID,
            fecha_fin: FechaHora,
        ) -> Result<bool, RespuestaError> {
            let mut guard = self.hojas.lock().unwrap();
            let Some(hoja) = guard
                .iter_mut()
                .find(|h| &h.id == id && h.estado == Estado::EnProceso)
            else {
                return Ok(false);
            };
            hoja.estado = Estado::TiempoExcedido;
            hoja.fin = formatear_rfc3339(&fecha_fin);
            Ok(true)
        }
    }

    #[tokio::test]
    async fn vence_solo_las_hojas_que_superaron_las_cuatro_horas() {
        let vencida_id = RespuestaID::new("0b9f1a52-3d4e-4f60-8a7b-9c0d1e2f3a4b").unwrap();
        let vigente_id = RespuestaID::new("6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b").unwrap();
        let finalizada_id = RespuestaID::new("d4e92ac2-882a-4e46-ae56-b2361ac5327e").unwrap();

        let repo = RepoVencimientoFalso {
            hojas: Arc::new(Mutex::new(vec![
                RegistroFalso {
                    id: vencida_id,
                    estado: Estado::EnProceso,
                    inicio: "2026-10-08T08:00:00-05:00".to_string(),
                    fin: String::new(),
                },
                RegistroFalso {
                    id: vigente_id,
                    estado: Estado::EnProceso,
                    inicio: "2026-10-08T10:00:01-05:00".to_string(),
                    fin: String::new(),
                },
                RegistroFalso {
                    id: finalizada_id,
                    estado: Estado::Finalizado,
                    inicio: "2026-10-08T07:00:00-05:00".to_string(),
                    fin: "2026-10-08T07:30:00.000000-05:00".to_string(),
                },
            ])),
        };

        let ahora = FechaHora::parse_rfc3339("2026-10-08T14:00:00-05:00").unwrap();
        let vencidas = VencerEvaluaciones::new(repo.clone())
            .ejecutar(ahora)
            .await
            .unwrap();
        assert_eq!(vencidas, 1);

        // Ejecutar de nuevo es idempotente: ya no queda ninguna vencida en proceso.
        let segunda_pasada = VencerEvaluaciones::new(repo.clone())
            .ejecutar(ahora)
            .await
            .unwrap();
        assert_eq!(segunda_pasada, 0);

        let guard = repo.hojas.lock().unwrap();
        assert_eq!(guard[0].estado, Estado::TiempoExcedido);
        assert_eq!(guard[0].fin, "2026-10-08T12:00:00.000000-05:00");
        assert_eq!(guard[1].estado, Estado::EnProceso);
        assert_eq!(guard[1].fin, "");
        assert_eq!(guard[2].estado, Estado::Finalizado);
    }
}
