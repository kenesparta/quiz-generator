use crate::psicologo::domain::entity::psicologo::Psicologo;
use crate::psicologo::domain::error::psicologo::PsicologoError;
use crate::psicologo::provider::repositorio::RepositorioPsicologoEscritura;
use crate::psicologo::provider::sesion::SesionPsicologo;
use quizz_common::domain::value_objects::password_plano::PasswordPlano;
use quizz_common::provider::seguridad::Cifrador;

pub struct InputData {
    pub id: String,
    pub nombre: String,
    pub primer_apellido: String,
    pub segundo_apellido: String,
    pub documento: String,
    pub especialidad: String,
    pub colegiatura: String,
    pub password: Option<String>,
}

/// Edita los datos de un psicólogo existente.
///
/// Todas las validaciones de dominio se ejecutan antes de calcular el hash o tocar la base de
/// datos. Si se envía una nueva contraseña (`Some`), se valida en texto plano, se cifra, se
/// actualiza el registro y se revoca su sesión abierta en Redis para invalidar cualquier token
/// anterior en el acto; si `password` es `None`, se conserva el hash actual sin cerrar su sesión.
pub struct ActualizarPsicologo<C, R, S> {
    password_crypto: C,
    repositorio: R,
    sesion: S,
}

impl<C, R, S> ActualizarPsicologo<C, R, S>
where
    C: Cifrador,
    R: RepositorioPsicologoEscritura,
    S: SesionPsicologo,
{
    pub fn new(password_crypto: C, repositorio: R, sesion: S) -> Self {
        Self {
            password_crypto,
            repositorio,
            sesion,
        }
    }

    pub async fn ejecutar(&self, in_: InputData) -> Result<(), PsicologoError> {
        let password_plano = in_.password.map(PasswordPlano::new).transpose()?;
        let mut psicologo = Psicologo::para_actualizar(
            in_.id,
            in_.nombre,
            in_.primer_apellido,
            in_.segundo_apellido,
            in_.documento,
            in_.especialidad,
            in_.colegiatura,
            None,
        )?;

        if let Some(plano) = password_plano {
            let hash = self.password_crypto.cifrar(plano.into_inner()).await?;
            psicologo.password = Some(hash);
        }

        let id = psicologo.id;
        let cambio_password = psicologo.password.is_some();
        self.repositorio.actualizar_psicologo(psicologo).await?;

        if cambio_password {
            self.sesion.cerrar(id).await?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postulante::domain::error::documento::DocumentoError;
    use crate::psicologo::domain::error::psicologo::RepositorioError;
    use crate::psicologo::domain::value_object::id::PsicologoID;
    use quizz_common::domain::value_objects::id::IdError;
    use quizz_common::domain::value_objects::password_plano::PasswordPlanoError;
    use quizz_common::provider::seguridad::CifradoError;
    use std::sync::{Arc, Mutex};

    const ID: &str = "22d1adea-d489-486b-badf-8e0580ddd0c3";
    const HASH_NUEVO: &str = "$2a$12$/4Ikr2l8lEXk/1iHtiUN7.p/agp333D1PdZjhSzx22PaH0v6rZcZS";

    #[derive(Clone, Default)]
    struct CifradorFalso(Arc<Mutex<Vec<String>>>);

    impl Cifrador for CifradorFalso {
        async fn cifrar(&self, password: String) -> Result<String, CifradoError> {
            self.0.lock().unwrap().push(password);
            Ok(HASH_NUEVO.to_string())
        }

        async fn verificar(&self, _: String, _: String) -> Result<bool, CifradoError> {
            Ok(false)
        }

        async fn simular_verificacion(&self, _: String) {}
    }

    #[derive(Clone, Default)]
    struct RepositorioFalso {
        actualizados: Arc<Mutex<Vec<Psicologo>>>,
        fallo: Arc<Mutex<Option<RepositorioError>>>,
    }

    impl RepositorioPsicologoEscritura for RepositorioFalso {
        async fn registrar_psicologo(&self, _: Psicologo) -> Result<(), PsicologoError> {
            Ok(())
        }

        async fn actualizar_psicologo(&self, psicologo: Psicologo) -> Result<(), PsicologoError> {
            if let Some(err) = self.fallo.lock().unwrap().take() {
                return Err(PsicologoError::PsicologoRepositorioError(err));
            }
            self.actualizados.lock().unwrap().push(psicologo);
            Ok(())
        }

        async fn marcar_eliminado(&self, _: PsicologoID) -> Result<(), PsicologoError> {
            Ok(())
        }

        async fn eliminar_psicologo(&self, _: PsicologoID) -> Result<(), PsicologoError> {
            Ok(())
        }
    }

    #[derive(Clone, Default)]
    struct SesionFalsa {
        cerradas: Arc<Mutex<Vec<PsicologoID>>>,
        falla: bool,
    }

    impl SesionPsicologo for SesionFalsa {
        async fn cerrar(&self, id: PsicologoID) -> Result<(), PsicologoError> {
            if self.falla {
                return Err(PsicologoError::SesionNoCerrada);
            }
            self.cerradas.lock().unwrap().push(id);
            Ok(())
        }
    }

    fn entrada(password: Option<&str>) -> InputData {
        InputData {
            id: ID.to_string(),
            nombre: "Maria".to_string(),
            primer_apellido: "Garcia".to_string(),
            segundo_apellido: "Lopez".to_string(),
            documento: "44556677".to_string(),
            especialidad: "Psicologia Organizacional".to_string(),
            colegiatura: "CPsP-99999".to_string(),
            password: password.map(str::to_string),
        }
    }

    #[tokio::test]
    async fn sin_password_actualiza_perfil_sin_cifrar_ni_cerrar_sesion() {
        let (cifrador, repositorio, sesion) = (
            CifradorFalso::default(),
            RepositorioFalso::default(),
            SesionFalsa::default(),
        );
        ActualizarPsicologo::new(cifrador.clone(), repositorio.clone(), sesion.clone())
            .ejecutar(entrada(None))
            .await
            .unwrap();

        assert!(cifrador.0.lock().unwrap().is_empty());
        assert!(sesion.cerradas.lock().unwrap().is_empty());
        let actualizados = repositorio.actualizados.lock().unwrap();
        assert_eq!(actualizados.len(), 1);
        assert!(actualizados[0].password.is_none());
        assert_eq!(actualizados[0].especialidad, "Psicologia Organizacional");
        assert_eq!(actualizados[0].colegiatura, "CPsP-99999");
    }

    #[tokio::test]
    async fn con_password_guarda_el_hash_y_cierra_la_sesion_con_id_canonico() {
        let (cifrador, repositorio, sesion) = (
            CifradorFalso::default(),
            RepositorioFalso::default(),
            SesionFalsa::default(),
        );
        let mut datos = entrada(Some("nueva-clave-segura"));
        datos.id = ID.to_uppercase();

        ActualizarPsicologo::new(cifrador.clone(), repositorio.clone(), sesion.clone())
            .ejecutar(datos)
            .await
            .unwrap();

        assert_eq!(*cifrador.0.lock().unwrap(), ["nueva-clave-segura"]);
        let actualizados = repositorio.actualizados.lock().unwrap();
        assert_eq!(actualizados[0].password.as_deref(), Some(HASH_NUEVO));
        let cerradas = sesion.cerradas.lock().unwrap();
        assert_eq!(cerradas.len(), 1);
        assert_eq!(cerradas[0].to_string(), ID);
    }

    #[tokio::test]
    async fn datos_no_validos_se_rechazan_sin_cifrar_ni_tocar_repositorio_o_sesion() {
        let mut id_malo = entrada(Some("nueva-clave-segura"));
        id_malo.id = "no-es-uuid".to_string();

        let mut dni_corto = entrada(Some("nueva-clave-segura"));
        dni_corto.documento = "1234567".to_string();

        let mut dni_letras = entrada(Some("nueva-clave-segura"));
        dni_letras.documento = "1234567A".to_string();

        let mut sin_colegiatura = entrada(Some("nueva-clave-segura"));
        sin_colegiatura.colegiatura = "  ".to_string();

        type PredicadoError = fn(&PsicologoError) -> bool;
        let casos: [(InputData, PredicadoError); 6] = [
            (entrada(Some("")), |e| {
                matches!(
                    e,
                    PsicologoError::PasswordNoValido(PasswordPlanoError::Vacio)
                )
            }),
            (entrada(Some("corta")), |e| {
                matches!(
                    e,
                    PsicologoError::PasswordNoValido(PasswordPlanoError::MuyCorto)
                )
            }),
            (id_malo, |e| {
                matches!(
                    e,
                    PsicologoError::PsicologoIdError(IdError::FormatoNoValido)
                )
            }),
            (dni_corto, |e| {
                matches!(
                    e,
                    PsicologoError::DocumentoNoValido(DocumentoError::TamanioDocumentoNoPermitido)
                )
            }),
            (dni_letras, |e| {
                matches!(
                    e,
                    PsicologoError::DocumentoNoValido(DocumentoError::DocumentoNoValido)
                )
            }),
            (sin_colegiatura, |e| {
                matches!(e, PsicologoError::ColegiaturaVacia)
            }),
        ];

        for (datos, coincide) in casos {
            let (cifrador, repositorio, sesion) = (
                CifradorFalso::default(),
                RepositorioFalso::default(),
                SesionFalsa::default(),
            );
            let resultado =
                ActualizarPsicologo::new(cifrador.clone(), repositorio.clone(), sesion.clone())
                    .ejecutar(datos)
                    .await;

            let err = resultado.expect_err("debía fallar");
            assert!(coincide(&err), "{err:?}");
            assert!(cifrador.0.lock().unwrap().is_empty());
            assert!(repositorio.actualizados.lock().unwrap().is_empty());
            assert!(sesion.cerradas.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn si_no_existe_o_hay_conflicto_unico_no_cierra_ninguna_sesion() {
        for error_repo in [
            RepositorioError::RegistroNoEncontrado,
            RepositorioError::RegistroDuplicado,
            RepositorioError::ColegiaturaDuplicada,
        ] {
            let repositorio = RepositorioFalso {
                actualizados: Arc::default(),
                fallo: Arc::new(Mutex::new(Some(error_repo))),
            };
            let sesion = SesionFalsa::default();
            let resultado =
                ActualizarPsicologo::new(CifradorFalso::default(), repositorio, sesion.clone())
                    .ejecutar(entrada(Some("nueva-clave-segura")))
                    .await;

            assert!(matches!(
                resultado,
                Err(PsicologoError::PsicologoRepositorioError(_))
            ));
            assert!(sesion.cerradas.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn si_falla_cerrar_la_sesion_tras_cambiar_password_devuelve_error() {
        let sesion = SesionFalsa {
            cerradas: Arc::default(),
            falla: true,
        };
        let resultado = ActualizarPsicologo::new(
            CifradorFalso::default(),
            RepositorioFalso::default(),
            sesion,
        )
        .ejecutar(entrada(Some("nueva-clave-segura")))
        .await;

        assert!(matches!(resultado, Err(PsicologoError::SesionNoCerrada)));
    }
}
