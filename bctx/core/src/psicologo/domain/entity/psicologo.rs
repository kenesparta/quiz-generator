use crate::postulante::domain::value_object::documento::Documento;
use crate::psicologo::domain::error::psicologo::PsicologoError;
use crate::psicologo::domain::value_object::id::PsicologoID;
use std::fmt;

/// Representa al psicologo que administra y revisa las evaluaciones.
pub struct Psicologo {
    pub id: PsicologoID,
    pub nombre: String,
    pub primer_apellido: String,
    pub segundo_apellido: String,
    pub documento: String,
    pub especialidad: String,
    pub colegiatura: String,
    pub password: Option<String>,
}

/// Omite `documento` (dato personal) y `password` (hash) para no filtrarlos a los logs.
impl fmt::Debug for Psicologo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Psicologo")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Psicologo {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: String,
        nombre: String,
        primer_apellido: String,
        segundo_apellido: String,
        documento: String,
        especialidad: String,
        colegiatura: String,
        password: String,
    ) -> Result<Self, PsicologoError> {
        Self::construir(
            id,
            nombre,
            primer_apellido,
            segundo_apellido,
            documento,
            especialidad,
            colegiatura,
            Some(password),
        )
    }

    /// Valida los datos para editar un psicólogo existente; si `password` es `None`, el
    /// repositorio conserva el hash actual.
    #[allow(clippy::too_many_arguments)]
    pub fn para_actualizar(
        id: String,
        nombre: String,
        primer_apellido: String,
        segundo_apellido: String,
        documento: String,
        especialidad: String,
        colegiatura: String,
        password: Option<String>,
    ) -> Result<Self, PsicologoError> {
        Self::construir(
            id,
            nombre,
            primer_apellido,
            segundo_apellido,
            documento,
            especialidad,
            colegiatura,
            password,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn construir(
        id: String,
        nombre: String,
        primer_apellido: String,
        segundo_apellido: String,
        documento: String,
        especialidad: String,
        colegiatura: String,
        password: Option<String>,
    ) -> Result<Self, PsicologoError> {
        let id = PsicologoID::new(&id)?;

        if nombre.trim().is_empty() {
            return Err(PsicologoError::NombreNoValido("nombre vacio".to_string()));
        }
        if primer_apellido.trim().is_empty() {
            return Err(PsicologoError::NombreNoValido(
                "primer apellido vacio".to_string(),
            ));
        }
        let documento_vo = Documento::new(&documento)?;
        if especialidad.trim().is_empty() {
            return Err(PsicologoError::EspecialidadVacia);
        }
        if colegiatura.trim().is_empty() {
            return Err(PsicologoError::ColegiaturaVacia);
        }
        if let Some(ref hash) = password
            && hash.trim().is_empty()
        {
            return Err(PsicologoError::HashVacio);
        }

        Ok(Psicologo {
            id,
            nombre: nombre.trim().to_string(),
            primer_apellido: primer_apellido.trim().to_string(),
            segundo_apellido: segundo_apellido.trim().to_string(),
            documento: documento_vo.value().clone(),
            especialidad: especialidad.trim().to_string(),
            colegiatura: colegiatura.trim().to_string(),
            password,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quizz_common::domain::value_objects::id::IdError;

    fn valid_id() -> String {
        "872c8c81-9fab-494a-9267-799876261bcb".to_string()
    }

    fn valid_password() -> String {
        "$2a$12$b0a7aabc6PcLyAMKifb3pOCSwi8zgqf0ylujb8DgF3I1r.xn.Mrn2".to_string()
    }

    fn valid_documento() -> String {
        "44556677".to_string()
    }

    fn valid_colegiatura() -> String {
        "CPP-12345".to_string()
    }

    #[test]
    fn test_new_success() {
        let result = Psicologo::new(
            valid_id(),
            "Maria".to_string(),
            "Garcia".to_string(),
            "Lopez".to_string(),
            valid_documento(),
            "Psicologia Clinica".to_string(),
            valid_colegiatura(),
            valid_password(),
        );
        assert!(result.is_ok());
        let psicologo = result.unwrap();
        assert_eq!(psicologo.nombre, "Maria");
        assert_eq!(psicologo.primer_apellido, "Garcia");
        assert_eq!(psicologo.documento, "44556677");
        assert_eq!(psicologo.especialidad, "Psicologia Clinica");
        assert_eq!(psicologo.colegiatura, "CPP-12345");
    }

    #[test]
    fn test_invalid_id() {
        let result = Psicologo::new(
            "not-a-valid-uuid".to_string(),
            "Maria".to_string(),
            "Garcia".to_string(),
            "Lopez".to_string(),
            valid_documento(),
            "Psicologia Clinica".to_string(),
            valid_colegiatura(),
            valid_password(),
        );
        assert!(matches!(
            result.unwrap_err(),
            PsicologoError::PsicologoIdError(IdError::FormatoNoValido)
        ));
    }

    #[test]
    fn test_empty_nombre() {
        let result = Psicologo::new(
            valid_id(),
            "".to_string(),
            "Garcia".to_string(),
            "Lopez".to_string(),
            valid_documento(),
            "Psicologia Clinica".to_string(),
            valid_colegiatura(),
            valid_password(),
        );
        assert!(matches!(
            result.unwrap_err(),
            PsicologoError::NombreNoValido(_)
        ));
    }

    #[test]
    fn test_empty_primer_apellido() {
        let result = Psicologo::new(
            valid_id(),
            "Maria".to_string(),
            "  ".to_string(),
            "Lopez".to_string(),
            valid_documento(),
            "Psicologia Clinica".to_string(),
            valid_colegiatura(),
            valid_password(),
        );
        assert!(matches!(
            result.unwrap_err(),
            PsicologoError::NombreNoValido(_)
        ));
    }

    #[test]
    fn test_empty_documento() {
        let result = Psicologo::new(
            valid_id(),
            "Maria".to_string(),
            "Garcia".to_string(),
            "Lopez".to_string(),
            "".to_string(),
            "Psicologia Clinica".to_string(),
            valid_colegiatura(),
            valid_password(),
        );
        assert!(matches!(
            result.unwrap_err(),
            PsicologoError::DocumentoNoValido(_)
        ));
    }

    #[test]
    fn test_invalid_documento() {
        use crate::postulante::domain::error::documento::DocumentoError;

        for (documento, esperado) in [
            ("12", DocumentoError::TamanioDocumentoNoPermitido),
            ("1234567", DocumentoError::TamanioDocumentoNoPermitido),
            ("123456789", DocumentoError::TamanioDocumentoNoPermitido),
            ("1234567A", DocumentoError::DocumentoNoValido),
            ("CE001234", DocumentoError::DocumentoNoValido),
        ] {
            let result = Psicologo::new(
                valid_id(),
                "Maria".to_string(),
                "Garcia".to_string(),
                "Lopez".to_string(),
                documento.to_string(),
                "Psicologia Clinica".to_string(),
                valid_colegiatura(),
                valid_password(),
            );
            assert!(
                matches!(
                    result.unwrap_err(),
                    PsicologoError::DocumentoNoValido(ref e) if *e == esperado
                ),
                "{documento}"
            );
        }
    }

    #[test]
    fn test_empty_especialidad() {
        let result = Psicologo::new(
            valid_id(),
            "Maria".to_string(),
            "Garcia".to_string(),
            "Lopez".to_string(),
            valid_documento(),
            "".to_string(),
            valid_colegiatura(),
            valid_password(),
        );
        assert!(matches!(
            result.unwrap_err(),
            PsicologoError::EspecialidadVacia
        ));
    }

    #[test]
    fn test_empty_colegiatura() {
        let result = Psicologo::new(
            valid_id(),
            "Maria".to_string(),
            "Garcia".to_string(),
            "Lopez".to_string(),
            valid_documento(),
            "Psicologia Clinica".to_string(),
            "".to_string(),
            valid_password(),
        );
        assert!(matches!(
            result.unwrap_err(),
            PsicologoError::ColegiaturaVacia
        ));
    }

    #[test]
    fn test_hash_vacio() {
        let result = Psicologo::new(
            valid_id(),
            "Maria".to_string(),
            "Garcia".to_string(),
            "Lopez".to_string(),
            valid_documento(),
            "Psicologia Clinica".to_string(),
            valid_colegiatura(),
            "".to_string(),
        );
        assert!(matches!(result.unwrap_err(), PsicologoError::HashVacio));
    }

    #[test]
    fn para_actualizar_permite_omitir_password_pero_rechaza_hash_vacio() {
        let sin_password = Psicologo::para_actualizar(
            valid_id(),
            " Maria ".to_string(),
            " Garcia ".to_string(),
            " Lopez ".to_string(),
            valid_documento(),
            "Psicologia Organizacional".to_string(),
            valid_colegiatura(),
            None,
        )
        .unwrap();
        assert!(sin_password.password.is_none());
        assert_eq!(sin_password.nombre, "Maria");

        let hash_vacio = Psicologo::para_actualizar(
            valid_id(),
            "Maria".to_string(),
            "Garcia".to_string(),
            "Lopez".to_string(),
            valid_documento(),
            "Psicologia Organizacional".to_string(),
            valid_colegiatura(),
            Some("   ".to_string()),
        );
        assert!(matches!(hash_vacio.unwrap_err(), PsicologoError::HashVacio));
    }
}
