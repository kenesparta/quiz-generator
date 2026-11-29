use crate::postulante::domain::entity::postulante::Postulante;
use crate::postulante::domain::error::postulante::PostulanteError;
use crate::postulante::domain::service::password::obtener_password_del_documento;
use crate::postulante::domain::value_object::documento::Documento;
use crate::postulante::domain::value_object::genero::Genero;
use crate::postulante::domain::value_object::grado_instruccion::GradoInstruccion;
use crate::postulante::provider::repositorio::RepositorioPostulanteEscritura;
use quizz_common::provider::seguridad::Cifrador;
use std::str::FromStr;

pub struct InputData {
    pub id: String,
    pub documento: String,
    pub nombre: String,
    pub primer_apellido: String,
    pub segundo_apellido: String,
    pub fecha_nacimiento: String,
    pub grado_instruccion: String,
    pub genero: String,
}

pub struct RegistrarPostulantePasswordTemporal<C, R> {
    password_crypto: C,
    repositorio: R,
}

impl<C: Cifrador, R: RepositorioPostulanteEscritura> RegistrarPostulantePasswordTemporal<C, R> {
    pub fn new(password_crypto: C, repositorio: R) -> Self {
        Self {
            password_crypto,
            repositorio,
        }
    }

    pub async fn ejecutar(&self, in_: InputData) -> Result<(), PostulanteError> {
        let grado_instruccion = GradoInstruccion::from_str(&in_.grado_instruccion)?;
        let genero = Genero::from_str(&in_.genero)?;
        let documento = Documento::new(&in_.documento)?;
        let password = self
            .password_crypto
            .cifrar(obtener_password_del_documento(documento)?.to_string())
            .await?;
        let postulante = Postulante::new(
            in_.id,
            in_.documento,
            in_.nombre,
            in_.primer_apellido,
            in_.segundo_apellido,
            in_.fecha_nacimiento,
            grado_instruccion,
            genero,
            password,
        )?;
        self.repositorio.registrar_postulante(postulante).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postulante::domain::error::postulante::RepositorioError;

    fn no_usada() -> PostulanteError {
        PostulanteError::PostulanteRepositorioError(RepositorioError::LecturaNoFinalizada)
    }
    use crate::postulante::domain::value_object::id::PostulanteID;
    use quizz_common::provider::seguridad::CifradoError;
    use std::sync::Mutex;

    struct MockSeguridadPassword {
        _cifrar_result: Result<String, PostulanteError>,
    }

    impl Cifrador for MockSeguridadPassword {
        async fn cifrar(&self, _password: String) -> Result<String, CifradoError> {
            Ok("$2a$12$/4Ikr2l8lEXk/1iHtiUN7.p/agp333D1PdZjhSzx22PaH0v6rZcZS".to_string())
        }

        async fn verificar(&self, _password: String, _hash: String) -> Result<bool, CifradoError> {
            Ok(false)
        }

        async fn simular_verificacion(&self, _: String) {}
    }

    struct MockRepositorioPostulante {
        _postulante: Mutex<Option<Postulante>>,
        _result: Result<(), PostulanteError>,
    }

    impl RepositorioPostulanteEscritura for MockRepositorioPostulante {
        async fn registrar_postulante(
            &self,
            _postulante: Postulante,
        ) -> Result<(), PostulanteError> {
            Ok(())
        }

        async fn actualizar_postulante(
            &self,
            _postulante: Postulante,
        ) -> Result<(), PostulanteError> {
            // Este test no usa esta operación.
            Err(no_usada())
        }

        async fn eliminar_postulante(
            &self,
            _postulante_id: PostulanteID,
        ) -> Result<(), PostulanteError> {
            // Este test no usa esta operación.
            Err(no_usada())
        }
    }

    #[tokio::test]
    async fn test_registrar_postulante_success() {
        let password_crypto = MockSeguridadPassword {
            _cifrar_result: Ok(
                "$2a$12$/4Ikr2l8lEXk/1iHtiUN7.p/agp333D1PdZjhSzx22PaH0v6rZcZS".to_string(),
            ),
        };

        let repositorio = MockRepositorioPostulante {
            _postulante: Mutex::new(None),
            _result: Ok(()),
        };

        let use_case = RegistrarPostulantePasswordTemporal::new(password_crypto, repositorio);

        let result = use_case
            .ejecutar(InputData {
                id: "22d1adea-d489-486b-badf-8e0580ddd0c3".to_string(),
                documento: "12345678".to_string(),
                nombre: "John".to_string(),
                primer_apellido: "Doe".to_string(),
                segundo_apellido: "Smith".to_string(),
                fecha_nacimiento: "1990-01-01".to_string(),
                grado_instruccion: "SECUNDARIA".to_string(),
                genero: "MASCULINO".to_string(),
            })
            .await;

        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn test_registrar_postulante_invalid_documento() {
        use crate::postulante::domain::error::documento::DocumentoError;

        for (documento, esperado) in [
            ("", DocumentoError::DocumentoNoValido),
            ("1234567a", DocumentoError::DocumentoNoValido),
            ("123", DocumentoError::TamanioDocumentoNoPermitido),
            ("1234567", DocumentoError::TamanioDocumentoNoPermitido),
            ("123456789", DocumentoError::TamanioDocumentoNoPermitido),
        ] {
            let password_crypto = MockSeguridadPassword {
                _cifrar_result: Ok("hashed_password".to_string()),
            };

            let repositorio = MockRepositorioPostulante {
                _postulante: Mutex::new(None),
                _result: Ok(()),
            };

            let use_case = RegistrarPostulantePasswordTemporal::new(password_crypto, repositorio);

            let result = use_case
                .ejecutar(InputData {
                    id: "22d1adea-d489-486b-badf-8e0580ddd0c3".to_string(),
                    documento: documento.to_string(),
                    nombre: "John".to_string(),
                    primer_apellido: "Doe".to_string(),
                    segundo_apellido: "Smith".to_string(),
                    fecha_nacimiento: "1990-01-01".to_string(),
                    grado_instruccion: "SECUNDARIA".to_string(),
                    genero: "MASCULINO".to_string(),
                })
                .await;

            assert!(
                matches!(
                    result,
                    Err(PostulanteError::PostulanteDocumentoError(ref e)) if *e == esperado
                ),
                "{documento}"
            );
        }
    }

    #[tokio::test]
    async fn test_registrar_postulante_invalid_genero() {
        let password_crypto = MockSeguridadPassword {
            _cifrar_result: Ok("hashed_password".to_string()),
        };

        let repositorio = MockRepositorioPostulante {
            _postulante: Mutex::new(None),
            _result: Ok(()),
        };

        let use_case = RegistrarPostulantePasswordTemporal::new(password_crypto, repositorio);

        let result = use_case
            .ejecutar(InputData {
                id: "1".to_string(),
                documento: "12345678".to_string(),
                nombre: "John".to_string(),
                primer_apellido: "Doe".to_string(),
                segundo_apellido: "Smith".to_string(),
                fecha_nacimiento: "1990-01-01".to_string(),
                grado_instruccion: "SECUNDARIA".to_string(),
                genero: "INVALID".to_string(),
            })
            .await;

        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_registrar_postulante_invalid_grado() {
        let password_crypto = MockSeguridadPassword {
            _cifrar_result: Ok("hashed_password".to_string()),
        };

        let repositorio = MockRepositorioPostulante {
            _postulante: Mutex::new(None),
            _result: Ok(()),
        };

        let use_case = RegistrarPostulantePasswordTemporal::new(password_crypto, repositorio);

        let result = use_case
            .ejecutar(InputData {
                id: "1".to_string(),
                documento: "12345678".to_string(),
                nombre: "John".to_string(),
                primer_apellido: "Doe".to_string(),
                segundo_apellido: "Smith".to_string(),
                fecha_nacimiento: "1990-01-01".to_string(),
                grado_instruccion: "INVALID".to_string(),
                genero: "MASCULINO".to_string(),
            })
            .await;

        assert!(result.is_err());
    }
}
