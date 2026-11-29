use crate::cache::sesiones::SesionDePsicologo;
use crate::controller::cifrado::Bcrypt;
use crate::controller::error::ApiError;
use crate::controller::psicologo::dto::ActualizarPsicologoDTO;
use crate::mongo::psicologo::write::PsicologoMongo;
use actix_web::{HttpResponse, web};
use quizz_auth::universal::provider::repositorio::Sesiones;
use quizz_core::psicologo::use_case::actualizar_psicologo::{ActualizarPsicologo, InputData};

pub struct ActualizarPsicologoController;

impl ActualizarPsicologoController {
    /// `PUT /psicologos/{id}`. Exclusivo para `admin` (`psicologo`, `actualizar` en la política
    /// RBAC). Si `password` viene presente, actualiza el hash y cierra la sesión activa del
    /// psicólogo.
    pub async fn update(
        id: web::Path<String>,
        body: web::Json<ActualizarPsicologoDTO>,
        db: web::Data<mongodb::Database>,
        sesiones: web::Data<dyn Sesiones>,
    ) -> Result<HttpResponse, ApiError> {
        let dto = body.into_inner();
        ActualizarPsicologo::new(
            Bcrypt::default(),
            PsicologoMongo::new(db),
            SesionDePsicologo(sesiones),
        )
        .ejecutar(InputData {
            id: id.into_inner(),
            nombre: dto.nombre,
            primer_apellido: dto.primer_apellido,
            segundo_apellido: dto.segundo_apellido,
            documento: dto.documento,
            especialidad: dto.especialidad,
            colegiatura: dto.colegiatura,
            password: dto.password,
        })
        .await?;
        Ok(HttpResponse::Ok().finish())
    }
}
