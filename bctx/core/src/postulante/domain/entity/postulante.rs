use crate::postulante::domain::error::postulante::PostulanteError;
use crate::postulante::domain::value_object::documento::Documento;
use crate::postulante::domain::value_object::genero::Genero;
use crate::postulante::domain::value_object::grado_instruccion::GradoInstruccion;
use crate::postulante::domain::value_object::id::PostulanteID;
use crate::postulante::domain::value_object::nombre::Nombre;
use crate::postulante::domain::value_object::password::Password;
use quizz_common::domain::value_objects::fecha_nacimiento::FechaNacimiento;
use quizz_common::domain::value_objects::fecha_registro::FechaRegistro;

/// Representa al postulante para obtener la licencia de conducir.
#[derive(Debug)]
pub struct Postulante {
    pub id: PostulanteID,
    pub documento: Documento,
    pub nombre_completo: Nombre,
    pub fecha_nacimiento: FechaNacimiento,
    pub grado_instruccion: GradoInstruccion,
    pub genero: Genero,
    pub password: Option<Password>,
    pub fecha_registro: FechaRegistro,
}

impl Postulante {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: String,
        documento: String,
        nombre: String,
        primer_apellido: String,
        segundo_apellido: String,
        fecha_nacimiento: String,
        grado_instruccion: GradoInstruccion,
        genero: Genero,
        password: String,
    ) -> Result<Self, PostulanteError> {
        let id = PostulanteID::new(&id)?;
        let documento = Documento::new(documento.as_str())?;
        let nombre_completo = Nombre::new(nombre, primer_apellido, segundo_apellido)?;
        let fecha_nacimiento = FechaNacimiento::new(fecha_nacimiento.as_str())?;
        let password = Password::new(password)?;
        let fecha_registro = FechaRegistro::ahora();
        Ok(Postulante {
            id,
            documento,
            nombre_completo,
            fecha_nacimiento,
            grado_instruccion,
            genero,
            password: Some(password),
            fecha_registro,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postulante::domain::error::documento::DocumentoError;
    use crate::postulante::domain::error::nombre::NombreError;
    use quizz_common::domain::value_objects::fecha_nacimiento::FechaNacimientoError;
    use quizz_common::domain::value_objects::id::IdError;

    #[test]
    fn test_new_postulante_success() {
        let result = Postulante::new(
            "872c8c81-9fab-494a-9267-799876261bcb".to_string(),
            "12345678".to_string(),
            "John".to_string(),
            "Doe".to_string(),
            "Smith".to_string(),
            "1990-01-01".to_string(),
            GradoInstruccion::Primaria,
            Genero::Masculino,
            "$2a$12$b0a7aabc6PcLyAMKifb3pOCSwi8zgqf0ylujb8DgF3I1r.xn.Mrn2".to_string(),
        );
        assert!(result.is_ok());
    }

    #[test]
    fn test_new_postulante_invalid_uuid_id() {
        let result = Postulante::new(
            "123e4567-e89b-12d3-a456".to_string(),
            "12345678".to_string(),
            "John".to_string(),
            "Doe".to_string(),
            "Smith".to_string(),
            "1990-01-01".to_string(),
            GradoInstruccion::Primaria,
            Genero::Masculino,
            "$2a$12$b0a7aabc6PcLyAMKifb3pOCSwi8zgqf0ylujb8DgF3I1r.xn.Mrn2".to_string(),
        );
        assert!(matches!(
            result.unwrap_err(),
            PostulanteError::PostulanteIdError(IdError::FormatoNoValido)
        ));
    }

    #[test]
    fn test_new_postulante_invalid_documento() {
        for (documento, esperado) in [
            ("", DocumentoError::DocumentoNoValido),
            ("1234567A", DocumentoError::DocumentoNoValido),
            ("CE001234", DocumentoError::DocumentoNoValido),
            ("1234567", DocumentoError::TamanioDocumentoNoPermitido),
            ("123456789", DocumentoError::TamanioDocumentoNoPermitido),
        ] {
            let result = Postulante::new(
                "e8635835-57fc-458f-8308-2f1bf8c1a0f4".to_string(),
                documento.to_string(),
                "John".to_string(),
                "Doe".to_string(),
                "Smith".to_string(),
                "1990-01-01".to_string(),
                GradoInstruccion::Secundaria,
                Genero::Masculino,
                "$2a$12$b0a7aabc6PcLyAMKifb3pOCSwi8zgqf0ylujb8DgF3I1r.xn.Mrn2".to_string(),
            );
            assert!(
                matches!(
                    result.unwrap_err(),
                    PostulanteError::PostulanteDocumentoError(ref e) if *e == esperado
                ),
                "{documento}"
            );
        }
    }

    #[test]
    fn test_new_postulante_invalid_nombre() {
        let result = Postulante::new(
            "e3e0081d-19ef-4b7b-8994-84e4aeaa3a49".to_string(),
            "99900099".to_string(),
            "".to_string(),
            "Doe".to_string(),
            "Smith".to_string(),
            "1990-01-01".to_string(),
            GradoInstruccion::Superior,
            Genero::Masculino,
            "$2a$12$b0a7aabc6PcLyAMKifb3pOCSwi8zgqf0ylujb8DgF3I1r.xn.Mrn2".to_string(),
        );
        assert!(matches!(
            result.unwrap_err(),
            PostulanteError::PostulanteNombreError(NombreError::NombreVacio)
        ));
    }

    #[test]
    fn test_new_postulante_invalid_fecha_nacimiento() {
        let result = Postulante::new(
            "500ebdcd-d1c1-4ae8-bb0f-0e7f01547c73".to_string(),
            "45345345".to_string(),
            "John".to_string(),
            "Doe".to_string(),
            "Smith".to_string(),
            "1990-12-0".to_string(),
            GradoInstruccion::Ninguno,
            Genero::Masculino,
            "$2a$12$b0a7aabc6PcLyAMKifb3pOCSwi8zgqf0ylujb8DgF3I1r.xn.Mrn2".to_string(),
        );
        assert!(matches!(
            result.unwrap_err(),
            PostulanteError::PostulanteFechaNacimientoError(FechaNacimientoError::FormatoNoValido(
                _
            ))
        ));
    }
}
