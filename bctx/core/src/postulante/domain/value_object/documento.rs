use crate::postulante::domain::error::documento::DocumentoError;
use std::fmt;

pub const LONGITUD_DNI: usize = 8;
const ULTIMOS_DIGITOS_PASSWORD: usize = 4;

/// Número de DNI peruano (exactamente 8 dígitos ASCII).
/// Esta propiedad debe ser única en el contexto de la aplicación.
///
/// Es un dato personal: `Debug` no lo muestra, para que un `{:?}` no lo lleve a los logs.
#[derive(Clone, PartialEq, Eq)]
pub struct Documento(String);

impl fmt::Debug for Documento {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Documento(***)")
    }
}

impl fmt::Display for Documento {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Documento {
    pub fn new(value: &str) -> Result<Self, DocumentoError> {
        let document = Documento(value.trim().to_string());
        document.asegurar_documento_es_valido()?;
        Ok(document)
    }

    /// Solo dígitos ASCII (`0-9`) y exactamente 8 caracteres (DNI peruano). Al ser ASCII, cada
    /// carácter ocupa un byte y recortar el texto nunca puede caer a mitad de un carácter.
    /// También evita que `"1234-5678"` y `"12345678"` cuenten como documentos distintos.
    pub fn asegurar_documento_es_valido(&self) -> Result<(), DocumentoError> {
        if self.0.is_empty() || !self.0.bytes().all(|b| b.is_ascii_digit()) {
            return Err(DocumentoError::DocumentoNoValido);
        }

        if self.0.len() != LONGITUD_DNI {
            return Err(DocumentoError::TamanioDocumentoNoPermitido);
        }

        Ok(())
    }

    pub fn obtener_ultimos_cuatro_caracteres(&self) -> Result<String, DocumentoError> {
        self.asegurar_documento_es_valido()?;
        let inicio = self
            .0
            .len()
            .checked_sub(ULTIMOS_DIGITOS_PASSWORD)
            .ok_or(DocumentoError::TamanioDocumentoNoPermitido)?;
        let last_four = self
            .0
            .get(inicio..)
            .ok_or(DocumentoError::DocumentoNoValido)?;
        Ok(last_four.to_string())
    }

    pub fn value(&self) -> &String {
        &self.0
    }
}

#[cfg(test)]
mod test_documento {
    use super::*;

    #[test]
    fn test_crear_documento_valido() {
        let documento = Documento::new("12345678").unwrap();
        assert_eq!(documento.value(), "12345678");
    }

    #[test]
    fn acepta_dni_con_cero_inicial_y_recorta_espacios_extremos() {
        let documento = Documento::new("  04009988  ").unwrap();
        assert_eq!(documento.value(), "04009988");
        assert_eq!(
            documento.obtener_ultimos_cuatro_caracteres().unwrap(),
            "9988"
        );
    }

    #[test]
    fn test_crear_documento_vacio() {
        let result = Documento::new("");
        assert_eq!(result, Err(DocumentoError::DocumentoNoValido));
    }

    #[test]
    fn test_crear_documento_solo_espacios() {
        let result = Documento::new("   ");
        assert_eq!(result, Err(DocumentoError::DocumentoNoValido));
    }

    #[test]
    fn test_validar_documento() {
        let documento = Documento("12345678".to_string());
        assert!(documento.asegurar_documento_es_valido().is_ok());
    }

    #[test]
    fn test_get_last_four_characters_success() {
        let documento = Documento::new("12345678").unwrap();
        assert_eq!(
            documento.obtener_ultimos_cuatro_caracteres().unwrap(),
            "5678"
        );
    }

    #[test]
    fn rechaza_letras_signos_separadores_y_digitos_no_ascii() {
        for documento in [
            "1234567a",
            "CE001234",
            "abcdefgh",
            "ñ1234567",
            "1234-567",
            "12 34567",
            "-1234567",
            "+1234567",
            "x&y=z123",
            "1€€45678",
            "１２３４５６７８",
        ] {
            assert_eq!(
                Documento::new(documento),
                Err(DocumentoError::DocumentoNoValido),
                "{documento}"
            );
        }
    }

    #[test]
    fn solo_acepta_exactamente_ocho_digitos() {
        for invalido in ["1", "123", "1234", "1234567", "123456789", "123456789012"] {
            assert_eq!(
                Documento::new(invalido),
                Err(DocumentoError::TamanioDocumentoNoPermitido),
                "{invalido}"
            );
        }
        assert!(Documento::new(&"9".repeat(LONGITUD_DNI)).is_ok());
    }

    #[test]
    fn debug_oculta_el_dni() {
        let documento = Documento::new("12345678").unwrap();
        assert_eq!(format!("{documento:?}"), "Documento(***)");
    }
}
