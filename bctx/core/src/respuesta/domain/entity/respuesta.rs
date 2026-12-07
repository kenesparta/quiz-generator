use crate::postulante::domain::value_object::id::PostulanteID;
use crate::respuesta::domain::entity::evaluacion::Evaluacion;
use crate::respuesta::domain::entity::revision::Firma;
use crate::respuesta::domain::error::respuesta::{EstadoErr, RevisionErr};
use crate::respuesta::domain::value_object::id::RespuestaID;
use quizz_common::domain::value_objects::zona_horaria::{FechaHora, formatear_rfc3339};
use std::fmt;
use std::str::FromStr;

/// Duración máxima permitida desde que el postulante inicia la evaluación (4 horas).
pub const DURACION_MAXIMA_EVALUACION_SEGUNDOS: i64 = 4 * 60 * 60;

/// Si han transcurrido al menos [`DURACION_MAXIMA_EVALUACION_SEGUNDOS`] desde
/// `fecha_tiempo_inicio` en `ahora`, devuelve el instante exacto en que se agotó el plazo
/// (`inicio + 4 h`). Devuelve `None` si aún está dentro del plazo o si `fecha_tiempo_inicio` no
/// es un RFC 3339 válido.
pub fn vencimiento_si_expiro(fecha_tiempo_inicio: &str, ahora: FechaHora) -> Option<FechaHora> {
    let inicio = FechaHora::parse_rfc3339(fecha_tiempo_inicio).ok()?;
    let limite = inicio.sumar_segundos(DURACION_MAXIMA_EVALUACION_SEGUNDOS)?;
    (ahora >= limite).then_some(limite)
}

pub struct Respuesta {
    pub id: RespuestaID,
    pub estado: Estado,
    /// RFC 3339; vacío mientras no empezó.
    pub fecha_tiempo_inicio: String,
    /// RFC 3339; vacío mientras no finalizó ni venció.
    pub fecha_tiempo_fin: String,
    pub evaluacion: Evaluacion,
    pub postulante: PostulanteID,
    pub revision: Revision,
    pub resultado: String,
    /// Quién calificó la hoja; `None` si no se calificó o se calificó antes de registrarlo.
    pub revisado_por: Option<String>,
    /// La firma guardada al calificar; `None` si se calificó antes de guardar las firmas o
    /// cuando también calificaba un admin.
    pub firma: Option<Firma>,
    pub fecha_revision: Option<String>,
}

impl Respuesta {
    /// Segundos dedicados al examen: desde el inicio hasta el fin o, si sigue en proceso, hasta
    /// `ahora`. `None` si no empezó o si las fechas guardadas no se pueden leer.
    pub fn segundos_transcurridos(&self, ahora: FechaHora) -> Option<i64> {
        let inicio = FechaHora::parse_rfc3339(&self.fecha_tiempo_inicio).ok()?;
        let fin = match self.fecha_tiempo_fin.as_str() {
            "" => ahora,
            fin => FechaHora::parse_rfc3339(fin).ok()?,
        };
        Some(fin.segundos_desde(inicio))
    }

    /// Si la hoja sigue en `EnProceso` y ya agotó sus 4 horas respecto a `ahora`, pasa a
    /// `TiempoExcedido` fijando `fecha_tiempo_fin` al instante exacto de vencimiento
    /// (`inicio + 4 h`) y lo devuelve para persistirlo.
    pub fn aplicar_vencimiento(&mut self, ahora: FechaHora) -> Option<FechaHora> {
        if self.estado != Estado::EnProceso {
            return None;
        }
        let fin = vencimiento_si_expiro(&self.fecha_tiempo_inicio, ahora)?;
        self.estado = Estado::TiempoExcedido;
        self.fecha_tiempo_fin = formatear_rfc3339(&fin);
        Some(fin)
    }
}

/// La contestación de una pregunta por el dueño de la hoja de respuestas.
pub struct RespuestaEvaluacion {
    pub id: RespuestaID,
    /// Dueño de la hoja, tomado del token: el repositorio solo escribe si la hoja es suya.
    pub postulante_id: PostulanteID,
    pub examen_id: String,
    pub pregunta_id: String,
    pub respuestas: Vec<String>,
    pub puntos: u32,
}

/// Ciclo de vida de una hoja de respuestas:
/// `Creado` -> `EnProceso` -> `Finalizado` | `TiempoExcedido`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Estado {
    Creado,
    EnProceso,
    Finalizado,
    TiempoExcedido,
}

impl Estado {
    pub const TODOS: [Self; 4] = [
        Self::Creado,
        Self::EnProceso,
        Self::Finalizado,
        Self::TiempoExcedido,
    ];

    /// `true` cuando la evaluación ya se cerró (`Finalizado` o `TiempoExcedido`): el postulante
    /// ya no puede contestar y el psicólogo puede calificarla.
    pub const fn ha_terminado(self) -> bool {
        matches!(self, Self::Finalizado | Self::TiempoExcedido)
    }
}

impl fmt::Display for Estado {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Creado => write!(f, "creado"),
            Self::EnProceso => write!(f, "en_proceso"),
            Self::Finalizado => write!(f, "finalizado"),
            Self::TiempoExcedido => write!(f, "tiempo_excedido"),
        }
    }
}

impl FromStr for Estado {
    type Err = EstadoErr;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "creado" => Ok(Estado::Creado),
            "en_proceso" => Ok(Estado::EnProceso),
            "finalizado" => Ok(Estado::Finalizado),
            "tiempo_excedido" => Ok(Estado::TiempoExcedido),
            _ => Err(EstadoErr::NoValido),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Revision {
    SinIniciar,
    EnProgreso,
    Finalizada,
    Default,
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SinIniciar => write!(f, "sin_iniciar"),
            Self::EnProgreso => write!(f, "en_proceso"),
            Self::Finalizada => write!(f, "finalizada"),
            Self::Default => write!(f, ""),
        }
    }
}

impl FromStr for Revision {
    type Err = RevisionErr;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "sin_iniciar" => Ok(Revision::SinIniciar),
            "en_proceso" => Ok(Revision::EnProgreso),
            "finalizada" => Ok(Revision::Finalizada),
            "" => Ok(Revision::Default),
            _ => Err(RevisionErr::NoValido),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evaluacion::value_object::id::EvaluacionID;
    use crate::respuesta::domain::entity::evaluacion::Evaluacion;

    fn hoja(inicio: &str, fin: &str) -> Respuesta {
        Respuesta {
            id: RespuestaID::new_v4(),
            estado: Estado::EnProceso,
            fecha_tiempo_inicio: inicio.to_string(),
            fecha_tiempo_fin: fin.to_string(),
            evaluacion: Evaluacion {
                id: EvaluacionID::new("2cf52b7a-0ee3-43a9-9b89-4a8baaa22250").unwrap(),
                nombre: String::new(),
                descripcion: String::new(),
                examenes: Vec::new(),
            },
            postulante: PostulanteID::new("e17439e0-79e1-47e3-b5f9-5b54367fa290").unwrap(),
            revision: Revision::SinIniciar,
            resultado: String::new(),
            revisado_por: None,
            firma: None,
            fecha_revision: None,
        }
    }

    fn fecha(s: &str) -> FechaHora {
        FechaHora::parse_rfc3339(s).unwrap()
    }

    #[test]
    fn un_examen_finalizado_mide_hasta_el_fin_y_no_hasta_ahora() {
        let finalizado = hoja("2026-10-05T10:00:00-05:00", "2026-10-05T10:45:00-05:00");
        let dos_dias_despues = fecha("2026-10-07T10:00:00-05:00");
        assert_eq!(
            finalizado.segundos_transcurridos(dos_dias_despues),
            Some(2700)
        );
    }

    #[test]
    fn un_examen_en_proceso_mide_hasta_ahora() {
        let en_proceso = hoja("2026-10-05T10:00:00-05:00", "");
        let ahora = fecha("2026-10-05T10:10:00-05:00");
        assert_eq!(en_proceso.segundos_transcurridos(ahora), Some(600));
    }

    #[test]
    fn un_examen_sin_empezar_no_tiene_tiempo() {
        let ahora = fecha("2026-10-05T10:10:00-05:00");
        assert_eq!(hoja("", "").segundos_transcurridos(ahora), None);
    }

    #[test]
    fn mezcla_fechas_guardadas_en_utc_y_en_hora_de_lima() {
        let mixta = hoja("2026-10-05T15:00:00+00:00", "2026-10-05T10:30:00-05:00");
        let ahora = fecha("2026-10-06T00:00:00-05:00");
        assert_eq!(mixta.segundos_transcurridos(ahora), Some(1800));
    }

    #[test]
    fn estado_tiempo_excedido_ida_y_vuelta_y_es_cerrado() {
        assert_eq!(Estado::TiempoExcedido.to_string(), "tiempo_excedido");
        assert_eq!(
            "tiempo_excedido".parse::<Estado>().unwrap(),
            Estado::TiempoExcedido
        );
        assert!(Estado::TiempoExcedido.ha_terminado());
        assert!(Estado::Finalizado.ha_terminado());
        assert!(!Estado::Creado.ha_terminado());
        assert!(!Estado::EnProceso.ha_terminado());
    }

    #[test]
    fn no_vence_un_segundo_antes_de_las_cuatro_horas() {
        let mut en_proceso = hoja("2026-10-05T10:00:00-05:00", "");
        let un_segundo_antes = fecha("2026-10-05T13:59:59-05:00");

        assert_eq!(en_proceso.aplicar_vencimiento(un_segundo_antes), None);
        assert_eq!(en_proceso.estado, Estado::EnProceso);
        assert_eq!(en_proceso.fecha_tiempo_fin, "");
    }

    #[test]
    fn vence_exactamente_a_las_cuatro_horas_y_fija_inicio_mas_cuatro_horas() {
        let mut a_tiempo_exacto = hoja("2026-10-05T10:00:00-05:00", "");
        let cuatro_horas = fecha("2026-10-05T14:00:00-05:00");
        let vencimiento = a_tiempo_exacto.aplicar_vencimiento(cuatro_horas);

        assert_eq!(vencimiento, Some(cuatro_horas));
        assert_eq!(a_tiempo_exacto.estado, Estado::TiempoExcedido);
        assert_eq!(
            a_tiempo_exacto.fecha_tiempo_fin,
            "2026-10-05T14:00:00.000000-05:00"
        );

        let mut dias_despues = hoja("2026-10-05T10:00:00-05:00", "");
        let lectura_tardia = fecha("2026-10-07T09:00:00-05:00");
        assert_eq!(
            dias_despues.aplicar_vencimiento(lectura_tardia),
            Some(cuatro_horas)
        );
        assert_eq!(
            dias_despues.segundos_transcurridos(lectura_tardia),
            Some(DURACION_MAXIMA_EVALUACION_SEGUNDOS)
        );
    }

    #[test]
    fn hojas_creadas_finalizadas_o_ya_vencidas_no_cambian_al_evaluar_vencimiento() {
        let mucho_despues = fecha("2026-10-06T10:00:00-05:00");
        for estado in [Estado::Creado, Estado::Finalizado, Estado::TiempoExcedido] {
            let mut h = hoja(
                "2026-10-05T10:00:00-05:00",
                "2026-10-05T11:00:00.000000-05:00",
            );
            h.estado = estado;
            assert_eq!(h.aplicar_vencimiento(mucho_despues), None);
            assert_eq!(h.estado, estado);
            assert_eq!(h.fecha_tiempo_fin, "2026-10-05T11:00:00.000000-05:00");
        }
    }
}
