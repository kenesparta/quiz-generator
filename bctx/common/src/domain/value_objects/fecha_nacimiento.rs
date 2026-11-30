use crate::domain::value_objects::zona_horaria::ahora_lima;
use jiff::Error as JiffError;
use jiff::civil::Date;
use std::fmt::{Display, Formatter};
use thiserror::Error;

/// La regla es "mayor a 10 años": se exigen 11 años cumplidos.
const EDAD_MINIMA: i16 = 10;
const DATE_FORMAT: &str = "%Y-%m-%d";

#[derive(Error, Debug)]
pub enum FechaNacimientoError {
    #[error("Formato de fecha no válido")]
    FormatoNoValido(#[from] JiffError),

    #[error("La edad debe ser mayor a 10 años")]
    EdadMinima,
}

#[derive(Debug)]
pub struct FechaNacimiento {
    value: Date,
}

impl Display for FechaNacimiento {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02}",
            self.value.year(),
            self.value.month(),
            self.value.day()
        )
    }
}

fn anios_cumplidos(nacimiento: Date, hoy: Date) -> Option<i16> {
    if hoy < nacimiento {
        return None;
    }
    let mut anios = hoy.year() - nacimiento.year();
    if (hoy.month(), hoy.day()) < (nacimiento.month(), nacimiento.day()) {
        anios -= 1;
    }
    Some(anios)
}

impl FechaNacimiento {
    /// Fecha de nacimiento de alguien que ya cumplió más de [`EDAD_MINIMA`] años hoy (hora de
    /// Lima).
    pub fn new(fecha: &str) -> Result<Self, FechaNacimientoError> {
        Self::new_al(fecha, ahora_lima().fecha_civil())
    }

    /// Como [`FechaNacimiento::new`], con la fecha de referencia explícita (los tests no
    /// dependen del reloj).
    pub fn new_al(fecha: &str, hoy: Date) -> Result<Self, FechaNacimientoError> {
        let value = Date::strptime(DATE_FORMAT, fecha)?;
        let edad_suficiente = anios_cumplidos(value, hoy).is_some_and(|edad| edad > EDAD_MINIMA);
        if !edad_suficiente {
            return Err(FechaNacimientoError::EdadMinima);
        }
        Ok(FechaNacimiento { value })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hoy() -> Date {
        Date::constant(2026, 2, 15)
    }

    #[test]
    fn test_fecha_valida() {
        assert!(FechaNacimiento::new_al("2000-02-15", hoy()).is_ok());
    }

    #[test]
    fn test_fecha_invalida() {
        let fecha = FechaNacimiento::new_al("fecha-invalida", hoy());
        assert!(matches!(
            fecha.unwrap_err(),
            FechaNacimientoError::FormatoNoValido(_)
        ));
    }

    #[test]
    fn con_exactamente_10_anios_todavia_no_alcanza() {
        // Cumplió 10 años ayer y la regla es "mayor a 10".
        let fecha = FechaNacimiento::new_al("2015-02-16", hoy());
        assert!(matches!(
            fecha.unwrap_err(),
            FechaNacimientoError::EdadMinima
        ));
    }

    #[test]
    fn con_11_anios_cumplidos_alcanza() {
        assert!(FechaNacimiento::new_al("2015-02-15", hoy()).is_ok());
    }

    #[test]
    fn una_fecha_futura_no_alcanza() {
        let fecha = FechaNacimiento::new_al("2030-01-01", hoy());
        assert!(matches!(
            fecha.unwrap_err(),
            FechaNacimientoError::EdadMinima
        ));
    }

    #[test]
    fn new_usa_la_fecha_de_hoy() {
        assert!(FechaNacimiento::new("1990-01-01").is_ok());
    }
}
