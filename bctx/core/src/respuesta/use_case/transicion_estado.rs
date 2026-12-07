//! Fakes compartidos por los tests de las transiciones de estado.
#![cfg(test)]

use crate::postulante::domain::value_object::id::PostulanteID;
use crate::respuesta::domain::entity::respuesta::Estado;
use crate::respuesta::domain::error::respuesta::RespuestaError;
use crate::respuesta::domain::value_object::id::RespuestaID;
use crate::respuesta::provider::repositorio::{EstadoHoja, RepositorioEstadoRespuesta};
use quizz_common::domain::value_objects::zona_horaria::{FechaHora, formatear_rfc3339};
use std::sync::{Arc, Mutex};

pub const HOJA: &str = "0b9f1a52-3d4e-4f60-8a7b-9c0d1e2f3a4b";
pub const DUENO: &str = "6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b";
pub const OTRO: &str = "d4e92ac2-882a-4e46-ae56-b2361ac5327e";

pub fn ahora() -> FechaHora {
    FechaHora::parse_rfc3339("2026-10-08T10:00:00-05:00").unwrap()
}

/// Una hoja de `DUENO` en memoria, con compare-and-set real. Los clones comparten la hoja,
/// así el test conserva uno para inspeccionarla. `perder_carrera` simula que otra petición
/// cambió el estado justo antes de la escritura.
#[derive(Clone)]
pub struct HojaEnMemoria {
    pub estado: Arc<Mutex<Estado>>,
    pub inicio: Arc<Mutex<String>>,
    pub fecha: Arc<Mutex<Option<FechaHora>>>,
    pub perder_carrera: Option<Estado>,
}

impl HojaEnMemoria {
    pub fn en(estado: Estado) -> Self {
        let inicio = if estado == Estado::EnProceso {
            "2026-10-08T09:00:00-05:00".to_string()
        } else {
            String::new()
        };
        Self {
            estado: Arc::new(Mutex::new(estado)),
            inicio: Arc::new(Mutex::new(inicio)),
            fecha: Arc::new(Mutex::new(None)),
            perder_carrera: None,
        }
    }

    pub fn en_proceso_desde(inicio: &str) -> Self {
        Self {
            estado: Arc::new(Mutex::new(Estado::EnProceso)),
            inicio: Arc::new(Mutex::new(inicio.to_string())),
            fecha: Arc::new(Mutex::new(None)),
            perder_carrera: None,
        }
    }

    pub fn estado(&self) -> Estado {
        *self.estado.lock().unwrap()
    }

    pub fn fecha(&self) -> Option<FechaHora> {
        *self.fecha.lock().unwrap()
    }
}

impl RepositorioEstadoRespuesta for HojaEnMemoria {
    async fn obtener_estado(
        &self,
        id: &RespuestaID,
        postulante_id: &PostulanteID,
    ) -> Result<Option<EstadoHoja>, RespuestaError> {
        let es_la_hoja = id.to_string() == HOJA && postulante_id.to_string() == DUENO;
        Ok(es_la_hoja.then(|| EstadoHoja {
            estado: *self.estado.lock().unwrap(),
            fecha_tiempo_inicio: self.inicio.lock().unwrap().clone(),
        }))
    }

    async fn transicionar(
        &self,
        id: &RespuestaID,
        postulante_id: &PostulanteID,
        desde: Estado,
        hacia: Estado,
        fecha: FechaHora,
    ) -> Result<bool, RespuestaError> {
        if let Some(otro) = self.perder_carrera {
            *self.estado.lock().unwrap() = otro;
        }
        let mut estado = self.estado.lock().unwrap();
        if id.to_string() != HOJA || postulante_id.to_string() != DUENO || *estado != desde {
            return Ok(false);
        }
        *estado = hacia;
        if hacia == Estado::EnProceso {
            *self.inicio.lock().unwrap() = formatear_rfc3339(&fecha);
        }
        *self.fecha.lock().unwrap() = Some(fecha);
        Ok(true)
    }
}
