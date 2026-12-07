"""Genera la colección Postman (v2.1) a partir de los .http de cmd/api/http/dev.

Uso: `make postman` (o `python3 postman/http_a_postman.py`). Vuelve a ejecutarlo cada vez que
cambie un .http: la colección es un archivo generado, no se edita a mano.

Entiende el subconjunto del cliente HTTP de JetBrains que usan esos archivos: bloques `###`,
variables `@nombre = valor`, comentarios `#`, cabeceras, cuerpo JSON y manejadores
`> {% client.global.set("token_x", response.body.token); %}`. Cualquier otra sintaxis detiene
la generación con el archivo y la línea, en vez de producir una petición incorrecta.

Los `POST /login` sin manejador guardan su token en `token_<rol>`, y las variables `@token_x`
salen siempre vacías aunque el .http tenga un token pegado.
"""

import json
import re
import sys
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
DEV = RAIZ / "cmd/api/http/dev"
SALIDA = RAIZ / "cmd/api/http/postman/quiz-generator.postman_collection.json"

# Orden del flujo: login, cuentas, exámenes, evaluación, asignación y respuestas, revisión.
# Un .http que no esté en la lista se agrega al final, en orden alfabético.
ORDEN = [
    "auth/login.http",
    "admin.http",
    "psicologo.http",
    "postulante.http",
    "examen1.http",
    "examen2.http",
    "examen3_entrevista.http",
    "examen4_test.http",
    "evaluacion.http",
    "respuesta.http",
    "revision/revisar-examen.http",
]

METODO = re.compile(r"^(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS)\s+(\S+)(\s+HTTP/\S+)?$")
VARIABLE = re.compile(r"^@(\w+)\s*=\s*(.*)$")
CABECERA = re.compile(r"^([A-Za-z0-9-]+):\s*(.*)$")
MANEJADOR = re.compile(r'^client\.global\.set\("(\w+)",\s*response\.body\.(\w+)\);$')

DESCRIPCION = """Generada con `make postman` a partir de los archivos `.http` de `cmd/api/http/dev` \
(una carpeta por archivo). No la edites a mano: cambia el `.http` y vuelve a generarla.

1. Ejecuta primero las peticiones de `auth/login`: cada una guarda su token en una variable de la \
colección (`token_postulante`, `token_psicologo`, `token_admin`) y las demás peticiones lo envían \
como `Authorization: Bearer`.
2. Cambia `baseUrl` en las variables de la colección si la API no corre en `http://localhost:8008`.

No compartas la colección con tokens: caducan y son firmas reales del secreto de quien los generó."""


# `rol` en la respuesta del login es postulante, psicologo o admin: da el nombre de la variable.
GUARDAR_TOKEN_POR_ROL = [
    "if (pm.response.code === 200) {",
    "    const { rol, token } = pm.response.json();",
    "    pm.collectionVariables.set(`token_${rol}`, token);",
    "}",
]


class ErrorDeSintaxis(Exception):
    pass


def falla(archivo, n, mensaje):
    raise ErrorDeSintaxis(f"{archivo.relative_to(RAIZ).as_posix()}:{n}: {mensaje}")


def descripcion(comentarios):
    """Une los comentarios y encierra en ```json los ejemplos de respuesta ({ ... })."""
    lineas, en_json = [], False
    for linea in comentarios:
        if linea == "{" and not en_json:
            lineas.append("```json")
            en_json = True
        lineas.append(linea)
        if linea == "}" and en_json:
            lineas.append("```")
            en_json = False
    if en_json:
        lineas.append("```")
    return "\n".join(lineas).strip()


def url(cruda, archivo, n):
    if not cruda.startswith("{{baseUrl}}"):
        falla(archivo, n, f"la URL debe empezar con {{{{baseUrl}}}}: {cruda}")
    base, _, consulta = cruda.partition("?")
    resultado = {
        "raw": cruda,
        "host": ["{{baseUrl}}"],
        "path": [p for p in base[len("{{baseUrl}}") :].split("/") if p],
    }
    if consulta:
        resultado["query"] = [
            dict(zip(("key", "value"), (par.split("=", 1) + [""])[:2])) for par in consulta.split("&")
        ]
    return resultado


def evento_de_prueba(script):
    return [{"listen": "test", "script": {"type": "text/javascript", "exec": script}}]


def script_de_prueba(manejadores, archivo, n):
    """Traduce cada `client.global.set("x", response.body.y)` a una variable de la colección."""
    script = []
    for codigo in manejadores:
        m = MANEJADOR.match(codigo)
        if not m:
            falla(archivo, n, f"manejador de respuesta no soportado: {codigo}")
        variable, campo = m.groups()
        script += [
            "if (pm.response.code === 200) {",
            f'    pm.collectionVariables.set("{variable}", pm.response.json().{campo});',
            "}",
        ]
    return evento_de_prueba(script)


def peticion(bloque, archivo):
    n = bloque["n"]
    metodo, cruda = bloque["metodo"]
    req = {"method": metodo, "header": [], "url": url(cruda, archivo, n)}
    auth = {"type": "noauth"}
    for nombre, valor in bloque["cabeceras"]:
        if nombre.lower() == "authorization":
            tipo, _, token = valor.partition(" ")
            if tipo != "Bearer" or not token:
                falla(archivo, n, f"solo se admite Authorization: Bearer, no: {valor}")
            auth = {"type": "bearer", "bearer": [{"key": "token", "value": token, "type": "string"}]}
        else:
            req["header"].append({"key": nombre, "value": valor, "type": "text"})
    req["auth"] = auth
    cuerpo = "\n".join(bloque["cuerpo"]).strip("\n")
    if cuerpo:
        req["body"] = {"mode": "raw", "raw": cuerpo, "options": {"raw": {"language": "json"}}}
    desc = descripcion(bloque["comentarios"])
    if desc:
        req["description"] = desc
    item = {"name": bloque["titulo"], "request": req, "response": []}
    if bloque["manejadores"]:
        item["event"] = script_de_prueba(bloque["manejadores"], archivo, n)
    elif (metodo, cruda) == ("POST", "{{baseUrl}}/login"):
        item["event"] = evento_de_prueba(GUARDAR_TOKEN_POR_ROL)
    return item


def bloques(archivo):
    """Separa el archivo en bloques que empiezan con ###."""
    actual = None
    for n, linea in enumerate(archivo.read_text(encoding="utf-8").splitlines(), 1):
        if linea.startswith("###"):
            if actual:
                yield actual
            actual = {"titulo": linea[3:].strip(), "n": n, "lineas": []}
        elif actual is None:
            if linea.strip():
                falla(archivo, n, "contenido antes del primer ###")
        else:
            actual["lineas"].append((n, linea))
    if actual:
        yield actual


def contenido_del_manejador(lineas):
    """`> {% codigo %}` (en una o varias líneas) -> `codigo`."""
    texto = " ".join(l.strip() for l in lineas)
    return texto[1:].strip()[2:-2].strip()


def analizar(bloque, archivo, variables):
    """Lee un bloque: comentarios y variables, línea de petición, cabeceras y cuerpo."""
    bloque.update(comentarios=[], metodo=None, cabeceras=[], cuerpo=[], manejadores=[])
    fase = "previo"  # previo -> cabeceras -> cuerpo
    script = None
    for n, linea in bloque["lineas"]:
        if script is not None:
            script.append(linea)
            if linea.rstrip().endswith("%}"):
                bloque["manejadores"].append(contenido_del_manejador(script))
                script = None
            continue
        if fase != "previo" and linea.startswith(">"):
            if not linea.startswith("> {%"):
                falla(archivo, n, f"sintaxis no soportada: {linea}")
            fase = "cuerpo"
            script = [linea]
            if linea.rstrip().endswith("%}"):
                bloque["manejadores"].append(contenido_del_manejador(script))
                script = None
        elif fase == "previo":
            if not linea.strip():
                continue
            if m := VARIABLE.match(linea):
                nombre, valor = m.group(1), m.group(2).strip()
                if nombre.startswith("token_"):
                    valor = ""  # un token pegado a mano no debe llegar a la colección
                if variables.get(nombre, valor) != valor:
                    falla(archivo, n, f"@{nombre} tiene otro valor en otro archivo")
                variables[nombre] = valor
            elif linea.startswith("#") or linea.startswith("//"):
                bloque["comentarios"].append(re.sub(r"^(#|//) ?", "", linea))
            elif m := METODO.match(linea):
                bloque["metodo"] = (m.group(1), m.group(2))
                fase = "cabeceras"
            else:
                falla(archivo, n, f"línea inesperada antes de la petición: {linea}")
        elif fase == "cabeceras":
            if not linea.strip():
                fase = "cuerpo"
            elif m := CABECERA.match(linea):
                bloque["cabeceras"].append(m.groups())
            else:
                falla(archivo, n, f"cabecera inválida: {linea}")
        elif linea.startswith("<"):
            falla(archivo, n, f"sintaxis no soportada: {linea}")
        else:
            bloque["cuerpo"].append(linea)
    if script is not None:
        falla(archivo, bloque["n"], "manejador > {% sin cerrar")
    if bloque["metodo"] is None and (bloque["cuerpo"] or bloque["manejadores"]):
        falla(archivo, bloque["n"], "bloque sin línea de petición")


def carpeta(ruta, variables):
    archivo = DEV / ruta
    items = []
    for bloque in bloques(archivo):
        analizar(bloque, archivo, variables)
        if bloque["metodo"] is not None:  # el resto son bloques de variables
            items.append(peticion(bloque, archivo))
    return {"name": ruta.removesuffix(".http"), "item": items}


def coleccion():
    encontrados = {p.relative_to(DEV).as_posix() for p in DEV.rglob("*.http")}
    faltan = [r for r in ORDEN if r not in encontrados]
    if faltan:
        raise ErrorDeSintaxis(f"ya no existen (quítalos de ORDEN en {Path(__file__).name}): {faltan}")
    rutas = ORDEN + sorted(encontrados - set(ORDEN))

    variables = {}
    carpetas = [carpeta(ruta, variables) for ruta in rutas]

    usadas = set(re.findall(r"\{\{([^}]+)\}\}", json.dumps(carpetas, ensure_ascii=False)))
    dinamicas = sorted(v for v in usadas if v.startswith("$"))
    if dinamicas:
        raise ErrorDeSintaxis(f"variables dinámicas no soportadas: {dinamicas}")
    for nombre in sorted(usadas - variables.keys()):
        if not nombre.startswith("token_"):
            raise ErrorDeSintaxis(f"variable sin definir con @{nombre} = ...: {{{{{nombre}}}}}")
        variables[nombre] = ""  # la llenan los logins

    tokens = sorted(k for k in variables if k.startswith("token_"))
    resto = sorted(k for k in variables if k != "baseUrl" and k not in tokens)
    return {
        "info": {
            "name": "Quiz Generator API",
            "description": DESCRIPCION,
            "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json",
        },
        "item": carpetas,
        "variable": [
            {"key": k, "value": variables[k], "type": "string"} for k in ["baseUrl", *resto, *tokens]
        ],
    }


def main():
    try:
        datos = coleccion()
    except ErrorDeSintaxis as error:
        sys.exit(f"error: {error}")
    # newline="\n": el mismo archivo en macOS, Linux y Windows.
    with open(SALIDA, "w", encoding="utf-8", newline="\n") as salida:
        json.dump(datos, salida, ensure_ascii=False, indent=2)
        salida.write("\n")
    total = sum(len(c["item"]) for c in datos["item"])
    print(f"{SALIDA.relative_to(RAIZ).as_posix()}: {total} peticiones en {len(datos['item'])} carpetas")


if __name__ == "__main__":
    main()
