use crate::psicologo::domain::entity::psicologo::Psicologo;
use crate::psicologo::domain::error::psicologo::PsicologoError;
use crate::psicologo::domain::value_object::id::PsicologoID;
use crate::psicologo::use_case::listar_psicologos::OutputData;

pub trait RepositorioPsicologoEscritura: Send + Sync {
    fn registrar_psicologo(
        &self,
        psicologo: Psicologo,
    ) -> impl Future<Output = Result<(), PsicologoError>> + Send;

    /// Actualiza los datos de un psicólogo activo. Si `psicologo.password` es `Some`, reemplaza
    /// también su hash; si es `None`, conserva el guardado. Falla con `RegistroNoEncontrado` si
    /// no existe (o está marcado para eliminarse), con `RegistroDuplicado` si otro psicólogo ya
    /// usa ese `documento` y con `ColegiaturaDuplicada` si otro psicólogo ya usa esa
    /// `colegiatura`.
    fn actualizar_psicologo(
        &self,
        psicologo: Psicologo,
    ) -> impl Future<Output = Result<(), PsicologoError>> + Send;

    /// Marca al psicólogo para eliminarlo: desde ese momento no puede iniciar sesión, aunque
    /// el registro sigue ahí. Es idempotente. Si no existe, `RegistroNoEncontrado`.
    fn marcar_eliminado(
        &self,
        id: PsicologoID,
    ) -> impl Future<Output = Result<(), PsicologoError>> + Send;

    /// Borra al psicólogo si está marcado. Es idempotente: si ya no está, no hace nada.
    fn eliminar_psicologo(
        &self,
        id: PsicologoID,
    ) -> impl Future<Output = Result<(), PsicologoError>> + Send;
}

pub trait RepositorioPsicologoListar: Send + Sync {
    fn listar_psicologos(
        &self,
    ) -> impl Future<Output = Result<Vec<OutputData>, PsicologoError>> + Send;
}
