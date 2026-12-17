# CLAUDE.md — ui-lint

`ui-lint` es un binario CLI en Rust que audita visual y geométricamente una web
(vía Chrome headless + CDP) y devuelve issues en JSON compacto, pensado para que
agentes de IA lo consuman sin capturas de pantalla ni tokens de visión.

## Arquitectura

- Rust edición 2021, **un solo binario** `ui-lint`. Sin workspace, sin crates internos.
- Stack: `clap` (derive) · `chromiumoxide` + `tokio` · `serde` / `serde_json` · `thiserror`.
- Usa el Chrome/Chromium **ya instalado** (autodetección de `chromiumoxide`, o
  variable `CHROME=/ruta/al/binario`). Nunca descargar navegadores.

Módulos (uno por responsabilidad, no crear más sin motivo):

| Archivo           | Responsabilidad |
|-------------------|-----------------|
| `src/main.rs`     | CLI (`clap`), orquestación (`audit()`), impresión del informe, códigos de salida. |
| `src/mcp.rs`      | Subcomando `ui-lint mcp`: servidor MCP por stdio (JSON-RPC 2.0 a mano, sin SDK), herramienta `audit_url`. stdout solo lleva protocolo. |
| `src/browser.rs`  | Arranque de Chrome/CDP, resize de viewport, navegación, ejecución del JS de inspección. |
| `src/inspect.js`  | Script inyectado (`include_str!`). **Solo extrae datos**, no decide nada. |
| `src/rules.rs`    | Todas las reglas. Funciones puras: `Snapshot -> Vec<Issue>`. |
| `src/types.rs`    | Structs de entrada (snapshot del DOM) y salida (informe), y `Error` accionable. |

### Reglas de diseño

1. **El JS extrae, Rust decide.** Umbrales, severidades y lógica de reglas viven en
   `rules.rs`. El JS solo devuelve geometría, estilos computados y relaciones de árbol.
2. **`rules.rs` es puro**: sin I/O, sin async, sin navegador. Toda regla nueva debe
   llevar tests unitarios construyendo un `Snapshot` a mano.
3. **Salida optimizada para tokens**: JSON compacto por defecto, claves cortas,
   sin campos vacíos/nulos, un `detail` de una línea con números concretos
   (`right=418 exceeds viewport=390 (+28px)`). Nada de prosa.
4. **Errores accionables**: cada `Error` lleva un `hint` que dice qué hacer
   (p. ej. "set CHROME=/path/to/chrome"). Los errores de la herramienta se emiten
   como JSON en stderr.
5. **Códigos de salida estables**: `0` sin errores · `1` hay issues `error` · `2`
   fallo de la propia herramienta (args inválidos, navegador, navegación).
6. **Pocos falsos positivos > muchos hallazgos.** Ante la duda, una regla no reporta.
   Documenta en el código cada heurística que descarte casos.

## Reglas del MVP

| Regla                 | Severidad | Notas |
|-----------------------|-----------|-------|
| `horizontal-overflow` | error     | Scroll horizontal del documento + elemento más externo con `right > vw` no recortado por un ancestro con `overflow-x` ≠ `visible`. |
| `element-overlap`     | error     | Interactivos/texto sin relación ancestro-descendiente, intersección > 4px² (usando `getClientRects`). |
| `text-truncation`     | warning   | `overflow: hidden` y `scroll{W,H} > client{W,H} + 1`. |
| `touch-target-small`  | warning   | Solo `vw <= 480`; `a, button, input, select, [role=button]` < 44×44. |
| `low-contrast`        | error     | WCAG: 4.5:1 normal, 3:1 si `>= 24px` o bold `>= 19px`. Fondo efectivo subiendo por los padres; se omite si hay `background-image` o color no `rgb()/rgba()`. |
| `alignment-drift`     | warning   | Hijos de un contenedor flex-row/grid en la misma fila visual cuyo top difiere 2–6px de un hermano y ningún borde (top/centro/bottom) se alinea con otro. Se omite `align-items: baseline` y los hijos `absolute`/`fixed`. |
| `image-distortion`    | error     | `<img>` cargada con `object-fit: fill` cuya proporción del content-box difiere > 15% de `naturalWidth/naturalHeight`. |

## Mantenibilidad

- Cambios quirúrgicos: no refactorizar ni reformatear código no relacionado.
- Sin abstracciones especulativas (nada de traits de "plugin de reglas" hasta que haga falta).
- Sin `unwrap()`/`expect()` en rutas que dependan de la página o del usuario.
- Antes de commitear: `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`.
- Prueba end-to-end manual: `cargo run -- file://$PWD/tests/fixtures/broken.html --pretty`
  (debe salir con código 1 y reportar cada regla al menos una vez).
