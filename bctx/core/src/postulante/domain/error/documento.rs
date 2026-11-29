use thiserror::Error;

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum DocumentoError {
    #[error("El documento enviado no es válido")]
    DocumentoNoValido,

    #[error("El documento debe tener 8 dígitos")]
    TamanioDocumentoNoPermitido,
}
