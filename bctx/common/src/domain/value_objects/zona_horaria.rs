use jiff::civil::{Date, DateTime};
use jiff::fmt::temporal::Pieces;
use jiff::tz::{Offset, TimeZone};
use jiff::{Error as JiffError, Timestamp, Zoned};

fn zona_lima() -> TimeZone {
    jiff::tz::get!("America/Lima")
}

/// Instante exacto junto al desplazamiento horario con el que se registró o leyó.
///
/// La igualdad y el orden comparan el instante real (`timestamp`), mientras que el formateo
/// RFC 3339 conserva su `offset`.
#[derive(Clone, Copy, Debug)]
pub struct FechaHora {
    timestamp: Timestamp,
    offset: Offset,
}

impl PartialEq for FechaHora {
    fn eq(&self, other: &Self) -> bool {
        self.timestamp == other.timestamp
    }
}

impl Eq for FechaHora {}

impl PartialOrd for FechaHora {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for FechaHora {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.timestamp.cmp(&other.timestamp)
    }
}

impl FechaHora {
    fn desde_zoned(zdt: &Zoned) -> Self {
        Self {
            timestamp: zdt.timestamp(),
            offset: zdt.offset(),
        }
    }

    /// Lee un texto RFC 3339 con desplazamiento explícito (`Z`, `+HH:MM`, `-HH:MM`).
    pub fn parse_rfc3339(s: &str) -> Result<Self, JiffError> {
        let timestamp: Timestamp = s.parse()?;
        let pieces = Pieces::parse(s)?;
        let offset = pieces
            .offset()
            .map(|o| o.to_numeric_offset())
            .unwrap_or(Offset::UTC);
        Ok(Self { timestamp, offset })
    }

    /// Fecha civil (`AAAA-MM-DD`) en el propio desplazamiento horario de este instante.
    pub fn fecha_civil(self) -> Date {
        self.offset.to_datetime(self.timestamp).date()
    }

    /// Desplazamiento respecto a UTC en segundos (p. ej. `-18000` para `-05:00`).
    pub fn offset_segundos(self) -> i32 {
        self.offset.seconds()
    }

    /// Segundos enteros transcurridos desde `inicio` hasta `self`.
    pub fn segundos_desde(self, inicio: Self) -> i64 {
        self.timestamp.duration_since(inicio.timestamp).as_secs()
    }

    /// Instante resultante de sumar `segundos`, conservando el mismo desplazamiento horario.
    /// `None` si sale del rango representable.
    pub fn sumar_segundos(self, segundos: i64) -> Option<Self> {
        let timestamp = self
            .timestamp
            .checked_add(jiff::SignedDuration::from_secs(segundos))
            .ok()?;
        Some(Self {
            timestamp,
            offset: self.offset,
        })
    }

    /// `true` si este instante es posterior al reloj actual en UTC.
    pub fn es_futura(self) -> bool {
        self.timestamp > Timestamp::now()
    }
}

/// Segundos actuales desde la época Unix (`1970-01-01T00:00:00Z`), para claims `iat`/`exp`.
pub fn ahora_unix_segundos() -> i64 {
    Timestamp::now().as_second()
}

pub fn ahora_lima() -> FechaHora {
    FechaHora::desde_zoned(&Timestamp::now().to_zoned(zona_lima()))
}

pub fn utc_a_lima(utc: Timestamp) -> FechaHora {
    FechaHora::desde_zoned(&utc.to_zoned(zona_lima()))
}

/// Convierte milisegundos desde la época Unix (incluidos negativos anteriores a 1970) a hora de
/// Lima.
pub fn milis_utc_a_lima(milis: i64) -> Option<FechaHora> {
    Timestamp::from_millisecond(milis).ok().map(utc_a_lima)
}

/// Una fecha y hora sin zona (`"%Y-%m-%d %H:%M:%S"`) interpretada como hora de Lima. `None` si el
/// formato no coincide o si la hora no existe / es ambigua en esa zona.
pub fn hora_de_lima_str(texto: &str) -> Option<FechaHora> {
    let local = DateTime::strptime("%Y-%m-%d %H:%M:%S", texto).ok()?;
    hora_de_lima(local)
}

/// Una fecha y hora civil sin zona interpretada como hora de Lima. `None` si no existe o es
/// ambigua en esa zona.
pub fn hora_de_lima(local: DateTime) -> Option<FechaHora> {
    zona_lima()
        .to_ambiguous_zoned(local)
        .unambiguous()
        .ok()
        .map(|zdt| FechaHora::desde_zoned(&zdt))
}

pub fn formatear_rfc3339(dt: &FechaHora) -> String {
    let civil: DateTime = dt.offset.to_datetime(dt.timestamp);
    let micros = civil.subsec_nanosecond() / 1_000;
    let total_seg = dt.offset.seconds();
    let signo = if total_seg < 0 { '-' } else { '+' };
    let abs_seg = total_seg.unsigned_abs();
    let horas_off = abs_seg / 3_600;
    let min_off = (abs_seg % 3_600) / 60;
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{micros:06}{signo}{horas_off:02}:{min_off:02}",
        civil.year(),
        civil.month(),
        civil.day(),
        civil.hour(),
        civil.minute(),
        civil.second(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMA_OFFSET_SECONDS: i32 = -5 * 3600;

    #[test]
    fn test_ahora_lima_tiene_offset_menos_5() {
        let ahora = ahora_lima();
        assert_eq!(ahora.offset_segundos(), LIMA_OFFSET_SECONDS);
    }

    #[test]
    fn test_formato_rfc3339_contiene_offset() {
        let ahora = ahora_lima();
        let formatted = formatear_rfc3339(&ahora);
        assert!(formatted.contains("-05:00"));
        assert!(formatted.contains('T'));
    }

    #[test]
    fn test_utc_a_lima_convierte_correctamente() {
        let utc = Timestamp::now();
        let lima = utc_a_lima(utc);
        assert_eq!(lima.offset_segundos(), LIMA_OFFSET_SECONDS);
    }

    #[test]
    fn interpreta_una_hora_local_como_hora_de_lima() {
        let lima = hora_de_lima_str("2026-01-05 10:00:00").unwrap();
        assert_eq!(lima.offset_segundos(), LIMA_OFFSET_SECONDS);
        assert_eq!(formatear_rfc3339(&lima), "2026-01-05T10:00:00.000000-05:00");
    }

    #[test]
    fn sumar_segundos_conserva_el_offset_y_cruza_medianoche() {
        let inicio = FechaHora::parse_rfc3339("2026-10-05T22:30:00-05:00").unwrap();
        let fin = inicio.sumar_segundos(4 * 3600).unwrap();
        assert_eq!(fin.offset_segundos(), LIMA_OFFSET_SECONDS);
        assert_eq!(fin.segundos_desde(inicio), 14_400);
        assert_eq!(formatear_rfc3339(&fin), "2026-10-06T02:30:00.000000-05:00");
    }
}
