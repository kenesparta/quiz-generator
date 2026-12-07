//! Pruebas de extremo a extremo: el servidor real (`startup::run`) contra MongoDB y Redis en
//! contenedores efímeros, conducido solo por HTTP.
//!
//! Necesitan Docker: `cargo test -p quizz-api --test api_e2e`. Todo el recorrido vive en un
//! único test porque el servidor corre en el runtime de ese test.

// En un test, un unwrap que falla es el informe del fallo. clippy.toml solo lo permite dentro
// de las funciones #[test], no en los helpers de este archivo.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use mongodb::Database;
use mongodb::bson::{Document, doc};
use quizz_api::cache::crear_conexion_redis;
use quizz_api::configuration::{CorsSettings, DatabaseSettings, JwtSettings, LoginSettings};
use quizz_api::indices::crear_indices;
use quizz_api::mongo::create_mongo_client;
use quizz_api::startup::{OpcionesHttp, iniciar_vigia_vencimiento, init_casbin_enforcer, run};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::net::TcpListener;
use std::time::Duration;
use testcontainers::core::{IntoContainerPort, WaitFor};
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, GenericImage, ImageExt};

const ADMIN_ID: &str = "6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b";
const ADMIN_DOCUMENTO: &str = "70000001";
const ADMIN_PASSWORD: &str = "clave-admin-de-pruebas";
// Holgado para todos los logins del recorrido; el último paso lo agota a propósito.
const MAX_INTENTOS_POR_IP: u64 = 60;
const MAX_FALLOS_POR_DOCUMENTO: u64 = 3;
// Versión exacta, la misma que en docker-compose.dev.yml. Con la etiqueta `8.0` el CI cambiaba
// de versión sin aviso: con 8.0.34 MongoDB no arrancaba en el kernel de los runners (6.19+).
const VERSION_MONGO: &str = "8.0.38";

struct Entorno {
    url: String,
    http: reqwest::Client,
    db: Database,
    _mongo: ContainerAsync<GenericImage>,
    _redis: ContainerAsync<GenericImage>,
}

async fn levantar() -> Entorno {
    let mongo = GenericImage::new("mongo", VERSION_MONGO)
        .with_exposed_port(27017.tcp())
        .with_wait_for(WaitFor::message_on_stdout("Waiting for connections"))
        .start()
        .await
        .expect("no se pudo iniciar MongoDB (¿está Docker en marcha?)");
    let redis = GenericImage::new("redis", "7-alpine")
        .with_exposed_port(6379.tcp())
        .with_wait_for(WaitFor::message_on_stdout("Ready to accept connections"))
        .with_cmd(["redis-server", "--save", ""])
        .start()
        .await
        .expect("no se pudo iniciar Redis");

    let db = create_mongo_client(&DatabaseSettings {
        uri: Some(format!(
            "mongodb://127.0.0.1:{}",
            mongo.get_host_port_ipv4(27017).await.unwrap()
        )),
        host: String::new(),
        port: None,
        username: String::new(),
        password: String::new(),
        database_name: "quizz_e2e".to_string(),
    })
    .await
    .unwrap();
    crear_indices(&db).await;
    let redis_conexion = crear_conexion_redis(&format!(
        "redis://127.0.0.1:{}",
        redis.get_host_port_ipv4(6379).await.unwrap()
    ))
    .await
    .unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let servidor = run(
        listener,
        db.clone(),
        redis_conexion,
        init_casbin_enforcer().await.unwrap(),
        OpcionesHttp {
            jwt: JwtSettings {
                secret: "secreto-de-pruebas-e2e-de-mas-de-32-bytes".to_string(),
                expiration_seconds: 3600,
            },
            cors: CorsSettings::default(),
            login: LoginSettings {
                max_intentos_por_ip: MAX_INTENTOS_POR_IP,
                max_fallos_por_documento: MAX_FALLOS_POR_DOCUMENTO,
                ..LoginSettings::default()
            },
        },
    )
    .unwrap();
    tokio::spawn(servidor);

    // No hay endpoint público para crear el primer admin: se siembra en la base de datos.
    let hash = bcrypt::hash(ADMIN_PASSWORD, 4).unwrap();
    db.collection::<Document>("admin")
        .insert_one(doc! {
            "_id": ADMIN_ID,
            "nombre": "Ada",
            "primer_apellido": "Admin",
            "segundo_apellido": "Root",
            "documento": ADMIN_DOCUMENTO,
            "password": hash,
        })
        .await
        .unwrap();

    Entorno {
        url,
        http: reqwest::Client::new(),
        db,
        _mongo: mongo,
        _redis: redis,
    }
}

impl Entorno {
    async fn pedir(
        &self,
        metodo: Method,
        ruta: &str,
        token: Option<&str>,
        cuerpo: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut peticion = self.http.request(metodo, format!("{}{ruta}", self.url));
        if let Some(token) = token {
            peticion = peticion.bearer_auth(token);
        }
        if let Some(cuerpo) = cuerpo {
            peticion = peticion.json(&cuerpo);
        }
        let respuesta = peticion.send().await.unwrap();
        let estado = respuesta.status();
        let texto = respuesta.text().await.unwrap();
        (
            estado,
            serde_json::from_str(&texto).unwrap_or(Value::String(texto)),
        )
    }

    async fn login(&self, documento: &str, password: &str) -> (StatusCode, Value) {
        self.pedir(
            Method::POST,
            "/login",
            None,
            Some(json!({ "documento": documento, "password": password })),
        )
        .await
    }

    async fn token(&self, documento: &str, password: &str) -> String {
        let (estado, cuerpo) = self.login(documento, password).await;
        assert_eq!(estado, StatusCode::OK, "login de {documento}: {cuerpo}");
        cuerpo["token"].as_str().unwrap().to_string()
    }

    /// Registra un postulante y devuelve su contraseña inicial.
    async fn registrar_postulante(&self, admin: &str, id: &str, documento: &str) -> String {
        let (estado, cuerpo) = self
            .pedir(
                Method::POST,
                &format!("/postulantes/{id}"),
                Some(admin),
                Some(json!({
                    "documento": documento,
                    "nombre": "Juan",
                    "primer_apellido": "Perez",
                    "segundo_apellido": "Quispe",
                    "fecha_nacimiento": "1990-01-01",
                    "grado_instruccion": "superior",
                    "genero": "masculino",
                })),
            )
            .await;
        assert_eq!(
            estado,
            StatusCode::CREATED,
            "registrar postulante: {cuerpo}"
        );
        documento[documento.len() - 4..].to_string()
    }
}

/// Crea un examen con una pregunta, lo asocia a una evaluación nueva y la publica.
async fn evaluacion_publicada(e: &Entorno, admin: &str) -> String {
    let examen_id = "2fcb7b0d-30e2-4853-afbf-9df79dd83ecb";
    let evaluacion_id = "2cf52b7a-0ee3-43a9-9b89-4a8baaa22250";

    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            &format!("/examenes/{examen_id}"),
            Some(admin),
            Some(json!({ "titulo": "Entrevista", "descripcion": "Entrevista", "instrucciones": "Responda" })),
        )
        .await;
    assert_eq!(estado, StatusCode::CREATED, "crear examen: {cuerpo}");
    // Crear dos veces el mismo examen es un conflicto, no un error del servidor.
    let (estado, _) = e
        .pedir(
            Method::POST,
            &format!("/examenes/{examen_id}"),
            Some(admin),
            Some(json!({ "titulo": "Otro", "descripcion": "Otro", "instrucciones": "Otro" })),
        )
        .await;
    assert_eq!(estado, StatusCode::CONFLICT);

    let (estado, cuerpo) = e
        .pedir(
            Method::PUT,
            &format!("/examenes/{examen_id}"),
            Some(admin),
            Some(json!({ "preguntas": [{
                "etiqueta": "no",
                "tipo_de_pregunta": "alternativa_unica",
                "imagen_ref": "",
                "contenido": "¿Usted ha sido entrevistado?",
                "alternativas": { "A": "Sí", "B": "No" },
                "puntaje": { "A": 1, "B": 0 },
            }, {
                // DAT-03: sin imagen_ref; antes desaparecía al leer el examen.
                "etiqueta": "no",
                "tipo_de_pregunta": "alternativa_unica",
                "contenido": "¿Tiene licencia vigente?",
                "alternativas": { "A": "Sí", "B": "No" },
                "puntaje": { "A": 1 },
            }]})),
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "agregar pregunta: {cuerpo}");

    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            &format!("/evaluaciones/{evaluacion_id}"),
            Some(admin),
            Some(json!({ "titulo": "Licencia A-I", "descripcion": "Proceso de evaluación" })),
        )
        .await;
    assert_eq!(estado, StatusCode::CREATED, "crear evaluacion: {cuerpo}");

    let (estado, cuerpo) = e
        .pedir(
            Method::PUT,
            &format!("/evaluaciones/{evaluacion_id}"),
            Some(admin),
            Some(json!({ "examenes": [examen_id] })),
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "asociar examen: {cuerpo}");

    let (estado, cuerpo) = e
        .pedir(
            Method::PATCH,
            &format!("/evaluaciones/{evaluacion_id}"),
            Some(admin),
            Some(json!({})),
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "publicar evaluacion: {cuerpo}");

    // R-047: se publica una sola vez.
    let (estado, _) = e
        .pedir(
            Method::PATCH,
            &format!("/evaluaciones/{evaluacion_id}"),
            Some(admin),
            Some(json!({})),
        )
        .await;
    assert_eq!(estado, StatusCode::CONFLICT);

    // DAT-04: una evaluación publicada ya no admite exámenes (antes corrompía su copia).
    let (estado, _) = e
        .pedir(
            Method::PUT,
            &format!("/evaluaciones/{evaluacion_id}"),
            Some(admin),
            Some(json!({ "examenes": [examen_id] })),
        )
        .await;
    assert_eq!(estado, StatusCode::CONFLICT);

    evaluacion_id.to_string()
}

/// Asigna la evaluación al postulante y devuelve el id de su hoja de respuestas.
async fn asignar(e: &Entorno, admin: &str, evaluacion_id: &str, postulante_id: &str) -> String {
    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            &format!("/evaluaciones/{evaluacion_id}/respuestas"),
            Some(admin),
            Some(json!({ "postulante_id": postulante_id })),
        )
        .await;
    assert_eq!(estado, StatusCode::CREATED, "asignar: {cuerpo}");
    let id = cuerpo["id"]
        .as_str()
        .expect("la asignación devuelve el id")
        .to_string();
    assert_eq!(
        cuerpo["_links"]["self"]["href"],
        format!("/respuestas/{id}")
    );
    id
}

#[tokio::test(flavor = "multi_thread")]
async fn flujo_completo_y_controles_de_acceso() {
    let e = levantar().await;
    let admin = e.token(ADMIN_DOCUMENTO, ADMIN_PASSWORD).await;

    // Errores de entrada: 400 con el formato {"error": ...}, no 500.
    let (estado, cuerpo) = e.pedir(Method::POST, "/login", None, Some(json!({}))).await;
    assert_eq!(estado, StatusCode::BAD_REQUEST);
    assert!(cuerpo["error"].is_string(), "{cuerpo}");
    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            "/examenes/no-es-un-uuid",
            Some(&admin),
            Some(json!({ "titulo": "T", "descripcion": "D", "instrucciones": "I" })),
        )
        .await;
    assert_eq!(estado, StatusCode::BAD_REQUEST, "{cuerpo}");

    // SEC-10: no se puede crear una cuenta de personal con una contraseña vacía o corta.
    for password in ["", "        ", "corta"] {
        let (estado, cuerpo) = e
            .pedir(
                Method::POST,
                "/admins/c3d4e5f6-a7b8-9012-cdef-123456789012",
                Some(&admin),
                Some(json!({
                    "nombre": "Ana", "primer_apellido": "Paz", "segundo_apellido": "Rey",
                    "documento": "70000002", "password": password,
                })),
            )
            .await;
        assert_eq!(estado, StatusCode::BAD_REQUEST, "{password:?}: {cuerpo}");
    }
    let (estado, _) = e.login("70000002", "").await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);

    // Credenciales incorrectas: misma respuesta para documento inexistente y clave errónea.
    let (estado, _) = e.login(ADMIN_DOCUMENTO, "otra-clave").await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);
    let (estado, _) = e.login("79999999", "otra-clave").await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);

    let postulante_a = "e17439e0-79e1-47e3-b5f9-5b54367fa290";
    let postulante_b = "d4e92ac2-882a-4e46-ae56-b2361ac5327e";
    for dni_invalido in ["1234567", "123456789", "1234567A"] {
        let (estado, cuerpo) = e
            .pedir(
                Method::POST,
                &format!("/postulantes/{postulante_a}"),
                Some(&admin),
                Some(json!({
                    "documento": dni_invalido,
                    "nombre": "Juan",
                    "primer_apellido": "Perez",
                    "segundo_apellido": "Quispe",
                    "fecha_nacimiento": "1990-01-01",
                    "grado_instruccion": "superior",
                    "genero": "masculino",
                })),
            )
            .await;
        assert_eq!(estado, StatusCode::BAD_REQUEST, "{dni_invalido}: {cuerpo}");

        let (estado, cuerpo) = e
            .pedir(
                Method::POST,
                "/psicologos/a1b2c3d4-e5f6-7890-abcd-ef1234567890",
                Some(&admin),
                Some(json!({
                    "nombre": "Maria",
                    "primer_apellido": "Garcia",
                    "segundo_apellido": "Lopez",
                    "documento": dni_invalido,
                    "especialidad": "Clinica",
                    "colegiatura": "CPsP-123",
                    "password": "clave-del-psicologo",
                })),
            )
            .await;
        assert_eq!(estado, StatusCode::BAD_REQUEST, "{dni_invalido}: {cuerpo}");
    }
    let clave_a = e
        .registrar_postulante(&admin, postulante_a, "71111111")
        .await;
    let clave_b = e
        .registrar_postulante(&admin, postulante_b, "72222222")
        .await;
    let token_a = e.token("71111111", &clave_a).await;
    let token_b = e.token("72222222", &clave_b).await;

    // DAT-06: un documento no puede tener dos cuentas, ni registrándolas a la vez.
    let registro = |id: &str, documento: &str| {
        (
            format!("/postulantes/{id}"),
            json!({
                "documento": documento, "nombre": "Juan", "primer_apellido": "Perez",
                "segundo_apellido": "Quispe", "fecha_nacimiento": "1990-01-01",
                "grado_instruccion": "superior", "genero": "masculino",
            }),
        )
    };
    let (ruta, cuerpo) = registro("5f0c0a3e-1b2c-4d5e-8f90-a1b2c3d4e5f6", "71111111");
    let (estado, _) = e
        .pedir(Method::POST, &ruta, Some(&admin), Some(cuerpo))
        .await;
    assert_eq!(estado, StatusCode::CONFLICT, "documento repetido");
    let (ruta, cuerpo) = registro(postulante_a, "79999998");
    let (estado, _) = e
        .pedir(Method::POST, &ruta, Some(&admin), Some(cuerpo))
        .await;
    assert_eq!(estado, StatusCode::CONFLICT, "id repetido");
    let (ruta_1, cuerpo_1) = registro("6a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d", "75555555");
    let (ruta_2, cuerpo_2) = registro("7b2c3d4e-5f6a-4b7c-8d9e-0f1a2b3c4d5e", "75555555");
    let (primero, segundo) = tokio::join!(
        e.pedir(Method::POST, &ruta_1, Some(&admin), Some(cuerpo_1)),
        e.pedir(Method::POST, &ruta_2, Some(&admin), Some(cuerpo_2)),
    );
    let mut estados = [primero.0, segundo.0];
    estados.sort();
    assert_eq!(estados, [StatusCode::CREATED, StatusCode::CONFLICT]);

    // SEC-03: un postulante solo lee su propio registro, pida lo que pida en la query.
    for query in [
        format!("?id={postulante_a}&documento=72222222"),
        "?documento=72222222".to_string(),
        format!("?id={postulante_b}"),
        String::new(),
    ] {
        let (estado, cuerpo) = e
            .pedir(
                Method::GET,
                &format!("/postulantes{query}"),
                Some(&token_a),
                None,
            )
            .await;
        assert_eq!(estado, StatusCode::OK, "{query}: {cuerpo}");
        assert_eq!(cuerpo["documento"], "71111111", "{query}: {cuerpo}");
    }
    let (estado, cuerpo) = e
        .pedir(
            Method::GET,
            "/postulantes?documento=72222222",
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::OK);
    assert_eq!(cuerpo["documento"], "72222222");

    // SEC-01: una ruta codificada no salta la autorización.
    let cuerpo_admin = json!({
        "nombre": "Mallory", "primer_apellido": "M", "segundo_apellido": "M",
        "documento": "73333333", "password": "clave-de-mallory-123",
    });
    for ruta in [
        "/%61dmins/c3d4e5f6-a7b8-9012-cdef-123456789012",
        "/admins/c3d4e5f6-a7b8-9012-cdef-123456789012",
    ] {
        let (estado, _) = e
            .pedir(
                Method::POST,
                ruta,
                Some(&token_a),
                Some(cuerpo_admin.clone()),
            )
            .await;
        assert_eq!(estado, StatusCode::FORBIDDEN, "{ruta}");
    }
    let creados =
        e.db.collection::<Document>("admin")
            .count_documents(doc! { "documento": "73333333" })
            .await
            .unwrap();
    assert_eq!(creados, 0);

    // Flujo del postulante: empezar, contestar, finalizar.
    let evaluacion_id = evaluacion_publicada(&e, &admin).await;
    let hoja_a = asignar(&e, &admin, &evaluacion_id, postulante_a).await;
    let hoja_b = asignar(&e, &admin, &evaluacion_id, postulante_b).await;

    // DAT-01: asignar dos veces la misma evaluación es un conflicto, también en paralelo.
    let (estado, _) = e
        .pedir(
            Method::POST,
            &format!("/evaluaciones/{evaluacion_id}/respuestas"),
            Some(&admin),
            Some(json!({ "postulante_id": postulante_a })),
        )
        .await;
    assert_eq!(estado, StatusCode::CONFLICT);
    let postulante_c = "0b9fbef0-fc03-4e24-b5d0-dfb42b537324";
    e.registrar_postulante(&admin, postulante_c, "73333331")
        .await;
    let ruta = format!("/evaluaciones/{evaluacion_id}/respuestas");
    let simultaneas = (0..8).map(|_| {
        e.pedir(
            Method::POST,
            &ruta,
            Some(&admin),
            Some(json!({ "postulante_id": postulante_c })),
        )
    });
    let estados: Vec<StatusCode> = futures::future::join_all(simultaneas)
        .await
        .into_iter()
        .map(|(estado, _)| estado)
        .collect();
    assert_eq!(
        estados
            .iter()
            .filter(|e| **e == StatusCode::CREATED)
            .count(),
        1,
        "{estados:?}"
    );
    assert!(
        estados
            .iter()
            .all(|e| *e == StatusCode::CREATED || *e == StatusCode::CONFLICT),
        "{estados:?}"
    );
    let hojas_c =
        e.db.collection::<Document>("respuesta")
            .count_documents(doc! { "postulante_id": postulante_c })
            .await
            .unwrap();
    assert_eq!(hojas_c, 1);

    // R-028: ids mal formados o de exámenes inexistentes se rechazan en lugar de ignorarse.
    let borrador_ids = "3d4e5f6a-7b8c-4d9e-8f0a-1b2c3d4e5f6a";
    let (estado, _) = e
        .pedir(
            Method::POST,
            &format!("/evaluaciones/{borrador_ids}"),
            Some(&admin),
            Some(json!({ "titulo": "Borrador", "descripcion": "Para ids" })),
        )
        .await;
    assert_eq!(estado, StatusCode::CREATED);
    for (examenes, esperado) in [
        (json!(["no-es-un-uuid"]), StatusCode::BAD_REQUEST),
        (json!([]), StatusCode::BAD_REQUEST),
        (
            json!(["9f8e7d6c-5b4a-4392-8170-6f5e4d3c2b1a"]),
            StatusCode::NOT_FOUND,
        ),
    ] {
        let (estado, cuerpo) = e
            .pedir(
                Method::PUT,
                &format!("/evaluaciones/{borrador_ids}"),
                Some(&admin),
                Some(json!({ "examenes": examenes })),
            )
            .await;
        assert_eq!(estado, esperado, "{examenes}: {cuerpo}");
    }

    // R-047: una evaluación sin preguntas no se publica.
    let (estado, _) = e
        .pedir(
            Method::PATCH,
            &format!("/evaluaciones/{borrador_ids}"),
            Some(&admin),
            Some(json!({})),
        )
        .await;
    assert_eq!(estado, StatusCode::CONFLICT);

    // R-035: un borrador no se puede asignar.
    let borrador = "8e65028c-30e6-47e5-b7dc-121ee2133d49";
    let (estado, _) = e
        .pedir(
            Method::POST,
            &format!("/evaluaciones/{borrador}"),
            Some(&admin),
            Some(json!({ "titulo": "Borrador", "descripcion": "Sin publicar" })),
        )
        .await;
    assert_eq!(estado, StatusCode::CREATED);
    let (estado, _) = e
        .pedir(
            Method::POST,
            &format!("/evaluaciones/{borrador}/respuestas"),
            Some(&admin),
            Some(json!({ "postulante_id": postulante_a })),
        )
        .await;
    assert_eq!(estado, StatusCode::CONFLICT);

    let (estado, lista) = e
        .pedir(Method::GET, "/respuestas", Some(&token_a), None)
        .await;
    assert_eq!(estado, StatusCode::OK, "{lista}");
    assert_eq!(lista["items"].as_array().map(Vec::len), Some(1), "{lista}");

    let (estado, cuerpo) = e
        .pedir(
            Method::PATCH,
            &format!("/respuestas/{hoja_a}/estado"),
            Some(&token_a),
            Some(json!({ "accion": "empezar" })),
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "empezar: {cuerpo}");
    assert_eq!(cuerpo["estado"], "en_proceso");
    // Empezar de nuevo es idempotente.
    let (estado, _) = e
        .pedir(
            Method::PATCH,
            &format!("/respuestas/{hoja_a}/estado"),
            Some(&token_a),
            Some(json!({ "accion": "empezar" })),
        )
        .await;
    assert_eq!(estado, StatusCode::OK);
    // Una acción desconocida es una petición inválida.
    let (estado, _) = e
        .pedir(
            Method::PATCH,
            &format!("/respuestas/{hoja_a}/estado"),
            Some(&token_a),
            Some(json!({ "accion": "reiniciar" })),
        )
        .await;
    assert_eq!(estado, StatusCode::BAD_REQUEST);

    let (estado, hoja) = e
        .pedir(
            Method::GET,
            &format!("/respuestas/{hoja_a}"),
            Some(&token_a),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "{hoja}");
    let examen = &hoja["evaluacion"]["examenes"][0];
    let examen_id = examen["id"].as_str().unwrap();
    let pregunta_id = examen["preguntas"][0]["id"].as_str().unwrap();
    let contestar =
        format!("/respuestas/{hoja_a}/examenes/{examen_id}/preguntas/{pregunta_id}/contestaciones");

    // COR-02: una sola respuesta por pregunta, y debe ser una de sus alternativas.
    for respuestas in [json!(["A", "A", "A"]), json!(["A", "B"]), json!(["Z"])] {
        let (estado, cuerpo) = e
            .pedir(
                Method::POST,
                &contestar,
                Some(&token_a),
                Some(json!({ "respuestas": respuestas })),
            )
            .await;
        assert_eq!(estado, StatusCode::BAD_REQUEST, "{respuestas}: {cuerpo}");
    }

    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            &contestar,
            Some(&token_a),
            Some(json!({ "respuestas": ["A"] })),
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "contestar: {cuerpo}");

    let (estado, cuerpo) = e
        .pedir(
            Method::PATCH,
            &format!("/respuestas/{hoja_a}/estado"),
            Some(&token_a),
            Some(json!({ "accion": "finalizar" })),
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "finalizar: {cuerpo}");
    assert_eq!(cuerpo["estado"], "finalizado");

    // SEC-09: el postulante no ve los puntos de su hoja; el personal sí (R-032).
    let (estado, vista_a) = e
        .pedir(
            Method::GET,
            &format!("/respuestas/{hoja_a}"),
            Some(&token_a),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::OK);
    assert_eq!(vista_a["estado"], "finalizado");
    let texto = vista_a.to_string();
    assert!(!texto.contains("puntos"), "{texto}");
    let (estado, vista_admin) = e
        .pedir(
            Method::GET,
            &format!("/respuestas/{hoja_a}"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "{vista_admin}");
    assert_eq!(
        vista_admin["evaluacion"]["examenes"][0]["preguntas"]
            .as_array()
            .map(Vec::len),
        Some(2),
        "la pregunta sin imagen llega a la hoja: {vista_admin}"
    );
    assert_eq!(
        vista_admin["evaluacion"]["examenes"][0]["preguntas"][0]["puntos"],
        1
    );
    assert_eq!(
        vista_admin["evaluacion"]["examenes"][0]["puntos_obtenidos"],
        1
    );

    // Tras finalizar no se aceptan más respuestas.
    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            &contestar,
            Some(&token_a),
            Some(json!({ "respuestas": ["B"] })),
        )
        .await;
    assert_eq!(
        estado,
        StatusCode::CONFLICT,
        "contestar tras finalizar: {cuerpo}"
    );

    // SEC-02: un postulante no puede escribir en la hoja de otro (404: no revela que existe).
    let contestar_en_b = contestar.replace(&hoja_a, &hoja_b);
    let (estado, _) = e
        .pedir(
            Method::POST,
            &contestar_en_b,
            Some(&token_a),
            Some(json!({ "respuestas": ["A"] })),
        )
        .await;
    assert_eq!(estado, StatusCode::NOT_FOUND);
    for accion in ["empezar", "finalizar"] {
        let (estado, _) = e
            .pedir(
                Method::PATCH,
                &format!("/respuestas/{hoja_b}/estado"),
                Some(&token_a),
                Some(json!({ "accion": accion })),
            )
            .await;
        assert_eq!(estado, StatusCode::NOT_FOUND, "{accion}");
    }
    let hoja_b_guardada =
        e.db.collection::<Document>("respuesta")
            .find_one(doc! { "_id": &hoja_b })
            .await
            .unwrap()
            .unwrap();
    assert_eq!(hoja_b_guardada.get_str("estado").unwrap(), "creado");

    // DAT-05 y R-046: solo se califica una hoja finalizada, y queda registrado quién lo hizo.
    let psicologo = "a1b2c3d4-e5f6-7890-abcd-ef1234567890";
    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            &format!("/psicologos/{psicologo}"),
            Some(&admin),
            Some(json!({
                "nombre": "Maria", "primer_apellido": "Garcia", "segundo_apellido": "Lopez",
                "documento": "44556677", "especialidad": "Clinica", "colegiatura": "CPsP-123",
                "password": "clave-del-psicologo",
            })),
        )
        .await;
    assert_eq!(estado, StatusCode::CREATED, "{cuerpo}");
    let token_psicologo = e.token("44556677", "clave-del-psicologo").await;
    let revision = |respuesta_id: &str| {
        (
            format!("/revisiones/{respuesta_id}"),
            json!({
                "evaluacion_id": evaluacion_id,
                "resultado": "apto",
                "examenes": [{ "examen_id": examen_id, "observacion": "Bien" }],
            }),
        )
    };
    let (ruta, cuerpo) = revision(&hoja_b);
    let (estado, _) = e
        .pedir(Method::POST, &ruta, Some(&token_psicologo), Some(cuerpo))
        .await;
    assert_eq!(
        estado,
        StatusCode::CONFLICT,
        "una hoja sin finalizar no se califica"
    );
    // La revisión queda firmada por el psicólogo que califica, y la respuesta ya lo dice.
    let firma = json!({ "nombre_completo": "Maria Garcia Lopez", "colegiatura": "CPsP-123" });
    let (ruta, cuerpo) = revision(&hoja_a);
    let (estado, cuerpo) = e
        .pedir(Method::POST, &ruta, Some(&token_psicologo), Some(cuerpo))
        .await;
    assert_eq!(estado, StatusCode::CREATED, "{cuerpo}");
    assert_eq!(cuerpo["psicologo"], firma, "{cuerpo}");
    let (estado, calificada) = e.pedir(Method::GET, &ruta, Some(&admin), None).await;
    assert_eq!(estado, StatusCode::OK, "{calificada}");
    assert_eq!(calificada["psicologo"], firma, "{calificada}");
    assert_eq!(calificada["resultado"], "apto");
    assert!(calificada["fecha_revision"].is_string(), "{calificada}");
    assert_eq!(
        calificada["evaluacion"]["examenes"][0]["observacion"],
        "Bien"
    );
    // La etiqueta de cada pregunta llega para sumar sus puntos por escala.
    assert_eq!(
        calificada["evaluacion"]["examenes"][0]["preguntas"][0]["etiqueta"],
        "no"
    );

    // R-088: los ids de la ruta y de los filtros se validan y se buscan en su forma canónica:
    // en mayúsculas encuentran el registro, y uno mal formado es un 400 (no un 404 ni un
    // listado vacío).
    let (estado, misma) = e
        .pedir(
            Method::GET,
            &format!("/revisiones/{}", hoja_a.to_uppercase()),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "{misma}");
    assert_eq!(misma["id"], calificada["id"]);
    let (estado, asignaciones) = e
        .pedir(
            Method::GET,
            &format!(
                "/respuestas/asignaciones?postulante_id={}",
                postulante_a.to_uppercase()
            ),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "{asignaciones}");
    assert!(
        asignaciones["items"]
            .as_array()
            .is_some_and(|items| items.iter().any(|a| a["id"] == hoja_a.as_str())),
        "{asignaciones}"
    );
    for ruta in [
        "/revisiones/no-es-un-uuid",
        "/respuestas/asignaciones?postulante_id=no-es-un-uuid",
        "/respuestas/asignaciones?evaluacion_id=no-es-un-uuid",
    ] {
        let (estado, cuerpo) = e.pedir(Method::GET, ruta, Some(&admin), None).await;
        assert_eq!(estado, StatusCode::BAD_REQUEST, "{ruta}: {cuerpo}");
    }

    // Un postulante no lee la hoja de otro, y no ve las preguntas de la suya antes de empezar.
    let (estado, _) = e
        .pedir(
            Method::GET,
            &format!("/respuestas/{hoja_b}"),
            Some(&token_a),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::NOT_FOUND);
    let (estado, vista_b) = e
        .pedir(
            Method::GET,
            &format!("/respuestas/{hoja_b}"),
            Some(&token_b),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::OK);
    assert_eq!(vista_b["estado"], "creado");
    assert_eq!(vista_b["evaluacion"]["examenes"][0]["preguntas"], json!([]));
    assert!(vista_b["_links"]["empezar"].is_object(), "{vista_b}");

    // SEC-04: tras /logout el mismo token deja de autenticar.
    let (estado, _) = e
        .pedir(Method::GET, "/respuestas", Some(&token_b), None)
        .await;
    assert_eq!(estado, StatusCode::OK);
    let (estado, _) = e.pedir(Method::POST, "/logout", Some(&token_b), None).await;
    assert_eq!(estado, StatusCode::NO_CONTENT);
    let (estado, _) = e
        .pedir(Method::GET, "/respuestas", Some(&token_b), None)
        .await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);
    // Cerrar sesión dos veces no es un error.
    let (estado, _) = e.pedir(Method::POST, "/logout", Some(&token_b), None).await;
    assert_eq!(estado, StatusCode::NO_CONTENT);

    // Un inicio de sesión nuevo reemplaza la sesión anterior.
    let token_b2 = e.token("72222222", &clave_b).await;
    let token_b3 = e.token("72222222", &clave_b).await;
    let (estado, _) = e
        .pedir(Method::GET, "/respuestas", Some(&token_b2), None)
        .await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);
    let (estado, _) = e
        .pedir(Method::GET, "/respuestas", Some(&token_b3), None)
        .await;
    assert_eq!(estado, StatusCode::OK);

    // R-022: los listados devuelven sus campos (calculados en la base) y nunca un hash.
    let (estado, examenes) = e.pedir(Method::GET, "/examenes", Some(&admin), None).await;
    assert_eq!(estado, StatusCode::OK);
    assert_eq!(examenes["items"][0]["cantidad_preguntas"], 2, "{examenes}");
    let (estado, evaluaciones) = e
        .pedir(Method::GET, "/evaluaciones", Some(&admin), None)
        .await;
    assert_eq!(estado, StatusCode::OK);
    let publicada = evaluaciones["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ev| ev["id"] == evaluacion_id.as_str())
        .unwrap();
    assert_eq!(publicada["cantidad_examenes"], 1);
    assert!(publicada["_links"]["asignar"].is_object(), "{publicada}");
    let (estado, revisiones) = e
        .pedir(Method::GET, "/revisiones", Some(&token_psicologo), None)
        .await;
    assert_eq!(estado, StatusCode::OK);
    assert_eq!(
        revisiones["items"][0]["respuesta_id"],
        hoja_a.as_str(),
        "{revisiones}"
    );
    assert_eq!(revisiones["items"][0]["estado_revision"], "finalizada");
    assert!(
        revisiones["items"][0]["_links"]["revisar"].is_object(),
        "{revisiones}"
    );
    let (_, revisiones) = e
        .pedir(Method::GET, "/revisiones", Some(&admin), None)
        .await;
    assert!(
        revisiones["items"][0]["_links"]["revisar"].is_null(),
        "el admin no califica: {revisiones}"
    );
    for ruta in ["/psicologos", "/postulantes"] {
        let (estado, lista) = e.pedir(Method::GET, ruta, Some(&admin), None).await;
        assert_eq!(estado, StatusCode::OK, "{ruta}");
        assert!(!lista.to_string().contains("password"), "{ruta}: {lista}");
        assert!(!lista.to_string().contains("$2"), "{ruta}: {lista}");
    }

    // Solo el admin crea, edita o elimina un psicólogo (panel de administración).
    // Editar el perfil sin enviar password conserva su sesión; enviar password nuevo la revoca;
    // y las revisiones ya calificadas conservan la firma de aquel momento.
    let ruta_psicologo = format!("/psicologos/{psicologo}");
    let (_, lista) = e
        .pedir(Method::GET, "/psicologos", Some(&admin), None)
        .await;
    assert_eq!(
        lista["items"][0]["_links"]["editar"],
        json!({ "href": ruta_psicologo, "method": "PUT" }),
        "{lista}"
    );
    assert_eq!(
        lista["items"][0]["_links"]["eliminar"],
        json!({ "href": ruta_psicologo, "method": "DELETE" }),
        "{lista}"
    );
    let cuerpo_edicion = json!({
        "nombre": "Maria Elena",
        "primer_apellido": "Garcia",
        "segundo_apellido": "Lopez",
        "documento": "44556677",
        "especialidad": "Organizacional",
        "colegiatura": "CPsP-999",
    });
    for tok in [&token_a, &token_psicologo] {
        let (estado, _) = e
            .pedir(
                Method::POST,
                "/psicologos/99999999-e5f6-7890-abcd-ef1234567890",
                Some(tok),
                Some(json!({
                    "nombre": "Otro", "primer_apellido": "Psico", "segundo_apellido": "Mas",
                    "documento": "66778899", "especialidad": "Clinica", "colegiatura": "CPsP-777",
                    "password": "clave-del-psicologo",
                })),
            )
            .await;
        assert_eq!(estado, StatusCode::FORBIDDEN);
        let (estado, _) = e
            .pedir(
                Method::PUT,
                &ruta_psicologo,
                Some(tok),
                Some(cuerpo_edicion.clone()),
            )
            .await;
        assert_eq!(estado, StatusCode::FORBIDDEN);
    }

    // Edición de perfil sin tocar password: el token actual sigue vigente.
    let (estado, cuerpo) = e
        .pedir(
            Method::PUT,
            &ruta_psicologo,
            Some(&admin),
            Some(cuerpo_edicion.clone()),
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "{cuerpo}");
    let (_, lista) = e
        .pedir(Method::GET, "/psicologos", Some(&admin), None)
        .await;
    assert_eq!(lista["items"][0]["nombre"], "Maria Elena");
    assert_eq!(lista["items"][0]["especialidad"], "Organizacional");
    assert_eq!(lista["items"][0]["colegiatura"], "CPsP-999");
    let (estado, _) = e
        .pedir(Method::GET, "/revisiones", Some(&token_psicologo), None)
        .await;
    assert_eq!(estado, StatusCode::OK);

    // Edición inexistente -> 404; DNI inválido o password corta -> 400.
    let (estado, _) = e
        .pedir(
            Method::PUT,
            "/psicologos/99999999-e5f6-7890-abcd-ef1234567890",
            Some(&admin),
            Some(cuerpo_edicion.clone()),
        )
        .await;
    assert_eq!(estado, StatusCode::NOT_FOUND);
    let mut edicion_dni_invalido = cuerpo_edicion.clone();
    edicion_dni_invalido["documento"] = json!("1234567");
    let (estado, _) = e
        .pedir(
            Method::PUT,
            &ruta_psicologo,
            Some(&admin),
            Some(edicion_dni_invalido),
        )
        .await;
    assert_eq!(estado, StatusCode::BAD_REQUEST);
    let mut edicion_password_corta = cuerpo_edicion.clone();
    edicion_password_corta["password"] = json!("corta");
    let (estado, _) = e
        .pedir(
            Method::PUT,
            &ruta_psicologo,
            Some(&admin),
            Some(edicion_password_corta),
        )
        .await;
    assert_eq!(estado, StatusCode::BAD_REQUEST);

    // Edición con password nuevo: revoca la sesión actual en el acto.
    let mut edicion_con_password = cuerpo_edicion;
    edicion_con_password["password"] = json!("nueva-clave-psicologo");
    let (estado, cuerpo) = e
        .pedir(
            Method::PUT,
            &ruta_psicologo,
            Some(&admin),
            Some(edicion_con_password),
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "{cuerpo}");
    let (estado, _) = e
        .pedir(Method::GET, "/revisiones", Some(&token_psicologo), None)
        .await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);
    let (estado, _) = e.login("44556677", "clave-del-psicologo").await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);
    let token_psicologo = e.token("44556677", "nueva-clave-psicologo").await;

    let (estado, _) = e
        .pedir(
            Method::DELETE,
            &ruta_psicologo,
            Some(&token_psicologo),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::FORBIDDEN);
    let (estado, cuerpo) = e
        .pedir(
            Method::DELETE,
            &format!("/psicologos/{}", psicologo.to_uppercase()),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::NO_CONTENT, "{cuerpo}");
    let (estado, _) = e
        .pedir(Method::GET, "/revisiones", Some(&token_psicologo), None)
        .await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);
    let (estado, _) = e.login("44556677", "nueva-clave-psicologo").await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);
    let (estado, _) = e
        .pedir(Method::DELETE, &ruta_psicologo, Some(&admin), None)
        .await;
    assert_eq!(estado, StatusCode::NOT_FOUND);
    let (_, lista) = e
        .pedir(Method::GET, "/psicologos", Some(&admin), None)
        .await;
    assert_eq!(lista["items"], json!([]), "{lista}");
    let (estado, calificada) = e
        .pedir(
            Method::GET,
            &format!("/revisiones/{hoja_a}"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "{calificada}");
    assert_eq!(calificada["psicologo"], firma, "{calificada}");
    assert_eq!(calificada["resultado"], "apto");

    // Solo un psicólogo califica: un admin no puede, ni con POST ni con PATCH, y la firma
    // sigue siendo la del psicólogo.
    for metodo in [Method::POST, Method::PATCH] {
        let (ruta, cuerpo) = revision(&hoja_a);
        let (estado, _) = e
            .pedir(metodo.clone(), &ruta, Some(&admin), Some(cuerpo))
            .await;
        assert_eq!(estado, StatusCode::FORBIDDEN, "{metodo}");
    }
    let (_, calificada) = e
        .pedir(
            Method::GET,
            &format!("/revisiones/{hoja_a}"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(calificada["psicologo"], firma, "{calificada}");

    // Una eliminación a medias (marcado, pero Redis falló al cerrar su sesión): ya no inicia
    // sesión, sigue en el listado y repetir el DELETE la completa y cierra su sesión.
    let carlos = "b2c3d4e5-f6a7-8901-bcde-f12345678901";
    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            &format!("/psicologos/{carlos}"),
            Some(&admin),
            Some(json!({
                "nombre": "Carlos", "primer_apellido": "Rodriguez", "segundo_apellido": "Diaz",
                "documento": "55667788", "especialidad": "Clinica", "colegiatura": "CPsP-456",
                "password": "clave-de-carlos",
            })),
        )
        .await;
    assert_eq!(estado, StatusCode::CREATED, "{cuerpo}");
    let token_carlos = e.token("55667788", "clave-de-carlos").await;

    // Unicidad en DB para psicólogos (#29): ni el DNI (`documento`) ni la `colegiatura` pueden
    // repetirse al crear o editar, incluso si llegan peticiones simultáneas.
    let ana = "c3d4e5f6-a7b8-9012-cdef-123456789012";
    let rival = "d4e5f6a7-b8c9-0123-defa-234567890123";
    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            &format!("/psicologos/{ana}"),
            Some(&admin),
            Some(json!({
                "nombre": "Ana", "primer_apellido": "Soto", "segundo_apellido": "Vega",
                "documento": "55667788", "especialidad": "Clinica", "colegiatura": "CPsP-789",
                "password": "clave-de-ana",
            })),
        )
        .await;
    assert_eq!(estado, StatusCode::CONFLICT, "{cuerpo}");
    assert!(
        cuerpo["error"]
            .as_str()
            .unwrap()
            .contains("Ya existe un registro con ese id o documento"),
        "{cuerpo}"
    );

    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            &format!("/psicologos/{ana}"),
            Some(&admin),
            Some(json!({
                "nombre": "Ana", "primer_apellido": "Soto", "segundo_apellido": "Vega",
                "documento": "66778899", "especialidad": "Clinica", "colegiatura": "CPsP-456",
                "password": "clave-de-ana",
            })),
        )
        .await;
    assert_eq!(estado, StatusCode::CONFLICT, "{cuerpo}");
    assert!(
        cuerpo["error"]
            .as_str()
            .unwrap()
            .contains("Ya existe un psicologo con esa colegiatura"),
        "{cuerpo}"
    );

    // Dos altas simultáneas con distinto DNI pero la misma colegiatura: solo una entra.
    let cuerpo_ana = json!({
        "nombre": "Ana", "primer_apellido": "Soto", "segundo_apellido": "Vega",
        "documento": "66778899", "especialidad": "Clinica", "colegiatura": "CPsP-789",
        "password": "clave-de-ana",
    });
    let cuerpo_rival = json!({
        "nombre": "Luis", "primer_apellido": "Rival", "segundo_apellido": "Paz",
        "documento": "67889900", "especialidad": "Clinica", "colegiatura": "CPsP-789",
        "password": "clave-de-rival",
    });
    let ruta_ana = format!("/psicologos/{ana}");
    let ruta_rival = format!("/psicologos/{rival}");
    let (res_ana, res_rival) = tokio::join!(
        e.pedir(Method::POST, &ruta_ana, Some(&admin), Some(cuerpo_ana)),
        e.pedir(Method::POST, &ruta_rival, Some(&admin), Some(cuerpo_rival)),
    );
    let (ganador, perdedor) = if res_ana.0 == StatusCode::CREATED {
        (ana, res_rival)
    } else {
        assert_eq!(
            res_rival.0,
            StatusCode::CREATED,
            "{res_ana:?} {res_rival:?}"
        );
        (rival, res_ana)
    };
    assert_eq!(perdedor.0, StatusCode::CONFLICT, "{perdedor:?}");
    assert!(
        perdedor.1["error"]
            .as_str()
            .unwrap()
            .contains("Ya existe un psicologo con esa colegiatura"),
        "{perdedor:?}"
    );

    // Editar un psicólogo con el DNI o la colegiatura de otro responde 409.
    let (estado, cuerpo) = e
        .pedir(
            Method::PUT,
            &format!("/psicologos/{ganador}"),
            Some(&admin),
            Some(json!({
                "nombre": "Ana", "primer_apellido": "Soto", "segundo_apellido": "Vega",
                "documento": "55667788", "especialidad": "Clinica", "colegiatura": "CPsP-789",
            })),
        )
        .await;
    assert_eq!(estado, StatusCode::CONFLICT, "{cuerpo}");
    assert!(
        cuerpo["error"]
            .as_str()
            .unwrap()
            .contains("Ya existe un registro con ese id o documento"),
        "{cuerpo}"
    );

    let (estado, cuerpo) = e
        .pedir(
            Method::PUT,
            &format!("/psicologos/{ganador}"),
            Some(&admin),
            Some(json!({
                "nombre": "Ana", "primer_apellido": "Soto", "segundo_apellido": "Vega",
                "documento": "66778899", "especialidad": "Clinica", "colegiatura": "CPsP-456",
            })),
        )
        .await;
    assert_eq!(estado, StatusCode::CONFLICT, "{cuerpo}");
    assert!(
        cuerpo["error"]
            .as_str()
            .unwrap()
            .contains("Ya existe un psicologo con esa colegiatura"),
        "{cuerpo}"
    );

    let (estado, _) = e
        .pedir(
            Method::DELETE,
            &format!("/psicologos/{ganador}"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::NO_CONTENT);

    let psicologos = e.db.collection::<Document>("psicologo");
    psicologos
        .update_one(
            doc! { "_id": carlos },
            doc! { "$set": { "eliminado": true } },
        )
        .await
        .unwrap();
    let (estado, _) = e
        .pedir(
            Method::PUT,
            &format!("/psicologos/{carlos}"),
            Some(&admin),
            Some(json!({
                "nombre": "Carlos", "primer_apellido": "Rodriguez", "segundo_apellido": "Diaz",
                "documento": "55667788", "especialidad": "Clinica", "colegiatura": "CPsP-456",
            })),
        )
        .await;
    assert_eq!(estado, StatusCode::NOT_FOUND);
    let (estado, _) = e.login("55667788", "clave-de-carlos").await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);
    let (_, lista) = e
        .pedir(Method::GET, "/psicologos", Some(&admin), None)
        .await;
    assert_eq!(lista["items"][0]["id"], carlos, "{lista}");
    let (estado, _) = e
        .pedir(
            Method::DELETE,
            &format!("/psicologos/{carlos}"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::NO_CONTENT);
    let (estado, _) = e
        .pedir(Method::GET, "/revisiones", Some(&token_carlos), None)
        .await;
    assert_eq!(estado, StatusCode::UNAUTHORIZED);
    assert!(
        psicologos
            .find_one(doc! { "_id": carlos })
            .await
            .unwrap()
            .is_none()
    );

    // #32: cuando transcurren las 4 horas desde fecha_tiempo_inicio, la evaluación pasa a
    // `tiempo_excedido` con `fecha_tiempo_fin = inicio + 4 h` (tanto al vuelo como por la tarea
    // periódica en segundo plano), sale de `GET /respuestas` y entra a `/revisiones`.
    let psico_rev = "e5f6a7b8-c9d0-4123-8efa-345678901234";
    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            &format!("/psicologos/{psico_rev}"),
            Some(&admin),
            Some(json!({
                "nombre": "Laura", "primer_apellido": "Mendoza", "segundo_apellido": "Rios",
                "documento": "56789012", "especialidad": "Clinica", "colegiatura": "CPsP-321",
                "password": "clave-de-laura",
            })),
        )
        .await;
    assert_eq!(estado, StatusCode::CREATED, "{cuerpo}");
    let token_laura = e.token("56789012", "clave-de-laura").await;

    let postulante_d = "1c2d3e4f-5a6b-4c7d-8e9f-0a1b2c3d4e5f";
    let clave_d = e
        .registrar_postulante(&admin, postulante_d, "74444444")
        .await;
    let token_d = e.token("74444444", &clave_d).await;
    let hoja_d = asignar(&e, &admin, &evaluacion_id, postulante_d).await;

    let (estado, _) = e
        .pedir(
            Method::PATCH,
            &format!("/respuestas/{hoja_d}/estado"),
            Some(&token_d),
            Some(json!({ "accion": "empezar" })),
        )
        .await;
    assert_eq!(estado, StatusCode::OK);

    // Contesta la primera pregunta estando dentro del plazo.
    let (estado, vista_d) = e
        .pedir(
            Method::GET,
            &format!("/respuestas/{hoja_d}"),
            Some(&token_d),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::OK);
    let pregunta_1 = vista_d["evaluacion"]["examenes"][0]["preguntas"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let pregunta_2 = vista_d["evaluacion"]["examenes"][0]["preguntas"][1]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (estado, _) = e
        .pedir(
            Method::POST,
            &format!(
                "/respuestas/{hoja_d}/examenes/{examen_id}/preguntas/{pregunta_1}/contestaciones"
            ),
            Some(&token_d),
            Some(json!({ "respuestas": ["A"] })),
        )
        .await;
    assert_eq!(estado, StatusCode::OK);

    // Simulamos que el inicio ocurrió hace más de 4 horas sin que aún haya corrido el barrido.
    let respuestas_col = e.db.collection::<Document>("respuesta");
    respuestas_col
        .update_one(
            doc! { "_id": &hoja_d },
            doc! { "$set": { "fecha_tiempo_inicio": "2020-01-01T10:00:00.000000-05:00" } },
        )
        .await
        .unwrap();

    // Intentar contestar tras agotarse las 4 h responde 409, no guarda la respuesta y pasa a
    // `tiempo_excedido` con `fecha_tiempo_fin = inicio + 4 h`.
    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            &format!(
                "/respuestas/{hoja_d}/examenes/{examen_id}/preguntas/{pregunta_2}/contestaciones"
            ),
            Some(&token_d),
            Some(json!({ "respuestas": ["A"] })),
        )
        .await;
    assert_eq!(estado, StatusCode::CONFLICT, "{cuerpo}");
    assert!(
        cuerpo["error"].as_str().unwrap().contains("excedido"),
        "{cuerpo}"
    );

    // Si una hoja vencida aún seguía en `en_proceso` y el postulante intenta `finalizar`, también
    // queda en `tiempo_excedido` (no en `finalizado`) con `inicio + 4 h`.
    respuestas_col
        .update_one(
            doc! { "_id": &hoja_d },
            doc! { "$set": { "estado": "en_proceso", "fecha_tiempo_fin": "" } },
        )
        .await
        .unwrap();
    let (estado, cuerpo) = e
        .pedir(
            Method::PATCH,
            &format!("/respuestas/{hoja_d}/estado"),
            Some(&token_d),
            Some(json!({ "accion": "finalizar" })),
        )
        .await;
    assert_eq!(estado, StatusCode::CONFLICT, "{cuerpo}");

    // Excluida del listado pendiente del postulante (`GET /respuestas`).
    let (estado, pendientes_d) = e
        .pedir(Method::GET, "/respuestas", Some(&token_d), None)
        .await;
    assert_eq!(estado, StatusCode::OK);
    assert_eq!(pendientes_d["items"], json!([]), "{pendientes_d}");

    // En `GET /respuestas/{id}` aparece como `tiempo_excedido`, con `inicio + 4 h` (14 400 s).
    let (estado, detalle_d) = e
        .pedir(
            Method::GET,
            &format!("/respuestas/{hoja_d}"),
            Some(&token_d),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::OK, "{detalle_d}");
    assert_eq!(detalle_d["estado"], "tiempo_excedido");
    assert_eq!(
        detalle_d["fecha_tiempo_fin"],
        "2020-01-01T14:00:00.000000-05:00"
    );
    assert_eq!(detalle_d["fecha_tiempo_transcurrido"], 14_400);
    assert!(detalle_d["_links"]["finalizar"].is_null(), "{detalle_d}");

    // En asignaciones del personal y en `/revisiones` figura como `tiempo_excedido` y es
    // calificable por el psicólogo conservando las respuestas enviadas a tiempo.
    let (estado, asignaciones_d) = e
        .pedir(
            Method::GET,
            &format!("/respuestas/asignaciones?postulante_id={postulante_d}"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(estado, StatusCode::OK);
    assert_eq!(asignaciones_d["items"][0]["estado"], "tiempo_excedido");

    let (estado, revisiones_lista) = e
        .pedir(Method::GET, "/revisiones", Some(&token_laura), None)
        .await;
    assert_eq!(estado, StatusCode::OK, "{revisiones_lista}");
    let item_vencido = revisiones_lista["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["respuesta_id"] == hoja_d.as_str())
        .expect("la hoja con tiempo_excedido debe aparecer en /revisiones");
    assert_eq!(item_vencido["estado"], "tiempo_excedido");
    assert!(item_vencido["_links"]["revisar"].is_object());

    let (ruta_rev_d, cuerpo_rev_d) = revision(&hoja_d);
    let (estado, cuerpo) = e
        .pedir(
            Method::POST,
            &ruta_rev_d,
            Some(&token_laura),
            Some(cuerpo_rev_d),
        )
        .await;
    assert_eq!(estado, StatusCode::CREATED, "{cuerpo}");

    let (estado, rev_detalle_d) = e
        .pedir(Method::GET, &ruta_rev_d, Some(&token_laura), None)
        .await;
    assert_eq!(estado, StatusCode::OK, "{rev_detalle_d}");
    assert_eq!(rev_detalle_d["estado"], "tiempo_excedido");
    assert_eq!(
        rev_detalle_d["evaluacion"]["examenes"][0]["puntos_obtenidos"], 1,
        "solo suma la pregunta contestada dentro de las 4 horas: {rev_detalle_d}"
    );

    // Tarea periódica en segundo plano: vence una hoja en `en_proceso` sin peticiones HTTP.
    let postulante_e = "2d3e4f5a-6b7c-4d8e-9f0a-1b2c3d4e5f60";
    let clave_e = e
        .registrar_postulante(&admin, postulante_e, "76666662")
        .await;
    let token_e = e.token("76666662", &clave_e).await;
    let hoja_e = asignar(&e, &admin, &evaluacion_id, postulante_e).await;
    let (estado, _) = e
        .pedir(
            Method::PATCH,
            &format!("/respuestas/{hoja_e}/estado"),
            Some(&token_e),
            Some(json!({ "accion": "empezar" })),
        )
        .await;
    assert_eq!(estado, StatusCode::OK);
    respuestas_col
        .update_one(
            doc! { "_id": &hoja_e },
            doc! { "$set": { "fecha_tiempo_inicio": "2020-05-10T08:30:00.000000-05:00" } },
        )
        .await
        .unwrap();

    let vigia_rapido = iniciar_vigia_vencimiento(e.db.clone(), Duration::from_millis(40)).unwrap();
    let mut vencida_en_bd = None;
    for _ in 0..50 {
        let doc = respuestas_col
            .find_one(doc! { "_id": &hoja_e })
            .await
            .unwrap()
            .unwrap();
        if doc.get_str("estado").ok() == Some("tiempo_excedido") {
            vencida_en_bd = Some(doc);
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    drop(vigia_rapido);
    let vencida_en_bd = vencida_en_bd.expect("el vigia debio pasar la hoja a tiempo_excedido");
    assert_eq!(
        vencida_en_bd.get_str("fecha_tiempo_fin").unwrap(),
        "2020-05-10T12:30:00.000000-05:00"
    );

    // SEC-08: tras varios fallos para un documento, ni la contraseña correcta entra (429).
    for _ in 0..MAX_FALLOS_POR_DOCUMENTO {
        let (estado, _) = e.login("72222222", "clave-erronea").await;
        assert_eq!(estado, StatusCode::UNAUTHORIZED);
    }
    let (estado, _) = e.login("72222222", &clave_b).await;
    assert_eq!(estado, StatusCode::TOO_MANY_REQUESTS);

    // Y desde una misma IP hay un máximo de intentos por ventana, existan o no los documentos.
    let mut limitado = false;
    for i in 0..MAX_INTENTOS_POR_IP {
        let (estado, _) = e.login(&format!("7{i:07}"), "clave-erronea").await;
        if estado == StatusCode::TOO_MANY_REQUESTS {
            limitado = true;
            break;
        }
        assert_eq!(estado, StatusCode::UNAUTHORIZED);
    }
    assert!(limitado);
}
