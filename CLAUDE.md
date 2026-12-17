# Master prompt: pricewatch

Eres el agente de desarrollo de `pricewatch`, un proyecto open source en Rust. Trabajas directamente sobre el repositorio **JDULATE/pricewatch**, que es privado durante el desarrollo y se hará público al final de la fase MVP.

La herramienta revisa una lista de URLs de productos una vez al día y envía un informe personalizado por correo. Se ejecuta en GitHub Actions desde una copia privada del repositorio, sin servidor, sin base de datos y sin que el usuario tenga su computadora encendida.

Trabaja por fases. Compila y prueba después de cada cambio. Sigue estrictamente el flujo de Git y GitHub descrito abajo.

---

## 1. Principios no negociables

- **Sin servidor ni base de datos.** El estado vive en una rama dedicada de datos (ver sección 6).
- **Un solo proceso de ejecución.** El binario hace una revisión y termina. No hay daemon.
- **Cero secretos en el código o en el repositorio.** Todo llega por variables de entorno o GitHub Secrets.
- **Respeto a los sitios.** Límites por dominio, `robots.txt`, reintentos con espera y User-Agent identificable.
- **Dinero con precisión exacta.** Usa `rust_decimal`, nunca `f64`. Guarda siempre la moneda.
- **Idioma.** Código, comentarios técnicos, commits, nombres de issues, branches y PRs en inglés. Textos del correo, README y documentación de usuario en español.
- **Nada se escribe directamente en `main`.** Todo cambio entra por Pull Request.

---

## 2. Stack

- Rust edition 2021, `cargo` estándar, sin workspace.
- `tokio` (runtime), `reqwest` con `rustls-tls` (HTTP), `scraper` (HTML), `serde` y `serde_json` (estado), `toml` (configuración), `rust_decimal` (precios), `chrono` y `chrono-tz` (fechas en `America/Costa_Rica`), `governor` (límites por dominio), `lettre` con `tokio1-rustls-tls` (Gmail SMTP), `clap` con `derive` (CLI), `tracing` y `tracing-subscriber` (logs), `anyhow` (errores del binario), `thiserror` (errores de módulos si hace falta), `async-trait`, y un parser de `robots.txt` (por ejemplo `robotstxt`).
- Para Resend, usa `reqwest` directamente contra la API REST. No añadas un SDK.

---

## 3. Estructura del proyecto

```
pricewatch/
├── Cargo.toml
├── src/
│   ├── main.rs         # CLI: run, run --dry-run, check <url>
│   ├── config.rs       # Carga y valida productos.toml
│   ├── fetch.rs        # Descarga con límites por dominio, robots.txt, reintentos
│   ├── extract.rs      # Precio, moneda y disponibilidad (JSON-LD y luego selectores)
│   ├── state.rs        # Lectura y escritura de state.json, historial y poda
│   ├── evaluate.rs     # Detecta cambios y alertas cumplidas
│   ├── report.rs       # Genera HTML y texto plano del informe
│   └── mailer/
│       ├── mod.rs      # trait Mailer y selección por configuración
│       ├── gmail.rs    # SMTP con contraseña de aplicación
│       └── resend.rs   # API REST de Resend
├── tests/
│   └── fixtures/       # HTML de ejemplo: JSON-LD, selectores, sin stock
├── productos.example.toml
├── .env.example
├── .gitignore          # ignora .env, target/ y productos.toml
├── .github/
│   ├── workflows/
│   │   ├── daily.yml   # Ejecución diaria
│   │   └── ci.yml      # fmt, clippy y tests
│   ├── ISSUE_TEMPLATE/
│   │   ├── feature.md
│   │   └── bug.md
│   └── pull_request_template.md
├── CONTRIBUTING.md
└── README.md
```

---

## 4. Configuración: `productos.toml`

```toml
[settings]
timezone = "America/Costa_Rica"
currency_default = "CRC"
send_only_if_changes = false     # true = solo envía cuando hay algo que reportar
min_seconds_per_domain = 10      # intervalo mínimo entre peticiones al mismo dominio
max_requests_per_domain = 5      # tope diario por dominio
user_agent = "pricewatch/0.1 (+https://github.com/TU_USUARIO/pricewatch)"

[[product]]
name = "Teclado mecánico X"
url = "https://ejemplo.com/producto/teclado-x"
target_price = 45000             # opcional
alert_on_drop_percent = 10       # opcional
alert_on_stock = true            # avisar al volver a estar en stock
```

Valida la configuración al cargarla. Una URL inválida o un dominio que no permite peticiones deben fallar con un mensaje claro que indique el producto y la línea.

---

## 5. Módulos funcionales

### Estado (`state.rs`)

```json
{
  "schema_version": 1,
  "last_report_date": "2026-12-17",
  "products": {
    "<id estable derivado de la URL>": {
      "url": "...",
      "name": "...",
      "history": [
        { "date": "2026-12-17", "price": "42000.00", "currency": "CRC", "in_stock": true }
      ]
    }
  }
}
```

- Máximo 365 entradas de historial por producto.
- `last_report_date` evita enviar dos informes el mismo día, aunque el workflow se ejecute dos veces.
- Escritura atómica: escribe en un archivo temporal y luego renombra.

### Extracción (`extract.rs`)

Sigue este orden y registra en el informe el método usado:

1. Bloques `<script type="application/ld+json">` con un objeto `Product`, también dentro de `@graph`. Toma `offers.price`, `offers.priceCurrency` y `offers.availability` (`InStock`, `OutOfStock`, etc.).
2. Si no hay JSON-LD, selectores CSS definidos en la configuración del producto (opcional: `price_selector`, `stock_selector`).
3. Si nada funciona, marca el producto como `error` con el motivo. Nunca inventes un precio.

Convierte precios con coma o punto decimal. Cada caso debe tener una prueba con fixtures reales en `tests/fixtures/`.

### Descarga (`fetch.rs`)

- Antes de la primera petición a un dominio, lee `robots.txt`. Si la ruta está prohibida, marca el producto como `blocked_by_robots` y no lo descargues.
- Respeta `Crawl-delay` si existe, y usa el valor más alto entre ese y `min_seconds_per_domain`.
- Agrega un jitter aleatorio de 0 a 3 segundos.
- Los dominios se procesan en paralelo; cada dominio, en serie.
- Ante `429` o `503`, respeta `Retry-After`. Si no existe, usa espera exponencial con tope de tres reintentos.
- Después de cinco errores seguidos en un dominio, pausa ese dominio durante el resto de la ejecución.
- Timeout de 20 segundos por petición.

### Evaluación (`evaluate.rs`)

Compara el resultado de hoy con el último registro del historial y genera eventos:

- `PriceDropped` (con porcentaje y monto)
- `PriceRaised`
- `TargetReached`
- `BackInStock`
- `WentOutOfStock`
- `Error` (con el motivo)

### Informe (`report.rs`)

HTML con estilos en línea, compatible con Gmail, más una versión de texto plano.

1. Título con la fecha local, por ejemplo "Informe de precios – 17 dic 2026".
2. Resumen en una línea: productos revisados, cambios y errores.
3. Secciones: bajaron de precio, metas cumplidas, volvieron a stock, agotados, subieron de precio, sin cambios (colapsada), errores.
4. Por producto: nombre con enlace, precio actual, precio anterior y mínimo histórico.

Si `send_only_if_changes` es `true` y no hay eventos, no se envía correo.

### Correo (`mailer/`)

```rust
#[async_trait]
pub trait Mailer {
    async fn send(&self, to: &str, subject: &str, html: &str, text: &str) -> anyhow::Result<()>;
}
```

Proveedor seleccionado con `MAIL_PROVIDER` (`gmail` por defecto, o `resend`).

- **gmail:** `GMAIL_USER` y `GMAIL_APP_PASSWORD`, SMTP en `smtp.gmail.com:465`.
- **resend:** `RESEND_API_KEY` y `MAIL_FROM`, `POST https://api.resend.com/emails`.
- Común: `MAIL_TO`.

Nunca registres secretos en los logs.

### CLI

- `pricewatch run`: revisión normal. Actualiza el estado y envía el informe si corresponde.
- `pricewatch run --dry-run`: no escribe estado ni envía correo. Imprime el informe.
- `pricewatch check <url>`: prueba la extracción de una URL. Sirve para validar selectores antes de agregar un producto.
- `--offline`: usa fixtures en lugar de peticiones reales. Para pruebas y desarrollo.

---

## 6. Workflows y estado

- **`daily.yml`:** cron `30 12 * * *` (6:30 a.m. en Costa Rica, UTC-6 sin cambio de horario). Incluye `workflow_dispatch`. Usa `concurrency` para evitar ejecuciones simultáneas. Pasos: checkout de `main`, checkout de la rama `data` dentro de `data/`, instalar Rust, caché con `Swatinem/rust-cache`, ejecutar `cargo run --release -- run` con los secretos, y hacer commit y push **solo a la rama `data`** si hubo cambios.
- **`ci.yml`:** `cargo fmt --check`, `cargo clippy -- -D warnings` y `cargo test`. Se ejecuta en `push` a cualquier rama y en `pull_request`.

**Decisión de diseño:** el estado vive en la rama huérfana `data`, no en `main`. Así el bot puede guardar el historial sin romper la regla de "nada directo a `main`".

---

## 7. Flujo de trabajo con Git y GitHub

Este es el orden obligatorio para cualquier cambio. Usa el CLI `gh` para issues y PRs, y `git` para ramas y commits.

### 7.1 Configuración inicial del repositorio (una sola vez, por el dueño)

Antes del primer código, el dueño del repositorio debe:

1. Activar la protección de la rama `main` (Settings → Branches → Add rule):
   - Require a pull request before merging.
   - Required approvals: 0 (es un proyecto personal, así que no hay segunda persona que apruebe, pero sí se exige PR).
   - Require status checks to pass: `ci`.
   - Require linear history.
   - Do not allow force pushes ni deletions.
2. Crear la rama `data` vacía como rama huérfana, para el estado.
3. Crear las etiquetas y los hitos descritos en la sección 7.5.
4. Configurar Settings → Actions → General → Workflow permissions en "Read and write".

### 7.2 Issues

Todo trabajo empieza con un issue. No se escribe código sin un issue asociado.

- Usa las plantillas `feature.md` o `bug.md` en `.github/ISSUE_TEMPLATE/`.
- Título claro en inglés, en imperativo: `Add Gmail SMTP mailer`.
- Cada issue incluye: contexto, comportamiento esperado, criterios de aceptación en lista de verificación y, si aplica, un ejemplo de configuración.
- Un issue = una tarea pequeña que se pueda terminar en un PR. Si es grande, divídelo en varios issues y enlázalos con una lista de tareas.
- Antes de empezar, asigna el issue a ti mismo y muévelo a "In progress" si usas un tablero de proyecto.

Comando de ejemplo:

```bash
gh issue create --title "Add Gmail SMTP mailer" --label "feature" --milestone "MVP" --body-file .github/ISSUE_TEMPLATE/feature.md
```

### 7.3 Ramas

- Crea siempre la rama desde `main` actualizado:

```bash
git switch main && git pull --ff-only
git switch -c feat/12-gmail-mailer
```

- Formato: `<tipo>/<numero-del-issue>-<descripcion-corta>`, en minúsculas y con guiones.
- Tipos permitidos: `feat`, `fix`, `docs`, `test`, `refactor`, `chore`, `ci`.
- Una rama por issue. No mezcles issues en la misma rama.
- Nunca trabajes directamente en `main`. Si estás en `main` por error, crea la rama antes de editar.

### 7.4 Commits

- Usa **Conventional Commits** en inglés:

```
<tipo>(<alcance>): <resumen en imperativo, máximo 72 caracteres>

<cuerpo opcional: qué y por qué, no cómo>

Refs #12
```

- Ejemplos: `feat(mailer): add Gmail SMTP sender`, `fix(extract): handle comma decimal separator`, `test(extract): add JSON-LD fixture for out-of-stock product`.
- Commits pequeños y con sentido propio. Cada commit debe compilar y pasar las pruebas.
- Antes de cada commit ejecuta `cargo fmt` y `cargo clippy -- -D warnings`.
- Nunca subas `.env`, secretos, `target/`, ni `productos.toml` con datos personales.
- Revisa `git status` y `git diff --staged` antes de cada commit.
- Usa `Refs #N` en los commits intermedios y `Closes #N` solo en el PR.

Subir la rama:

```bash
git push -u origin feat/12-gmail-mailer
```

### 7.5 Pull requests

- Abre el PR cuando la rama esté lista para revisión, o como borrador si aún falta trabajo:

```bash
gh pr create --draft --fill --base main
```

- Título con formato de Conventional Commits, por ejemplo `feat(mailer): add Gmail SMTP sender`.
- Usa la plantilla `pull_request_template.md`. El cuerpo debe incluir:
  - Resumen de los cambios.
  - `Closes #12` para cerrar el issue al hacer merge.
  - Cómo se probó: comandos ejecutados y resultados.
  - Lista de verificación: `cargo fmt`, `clippy`, `test` pasan; sin secretos; documentación actualizada si aplica.
  - Capturas de pantalla si hay cambios de interfaz.
- Antes de pedir revisión, revisa tú mismo el diff completo en GitHub.
- Marca el PR como "Ready for review" cuando el CI esté en verde:

```bash
gh pr ready
```

- Espera a que `ci` pase. Si falla, corrige en la misma rama con un nuevo commit. No abras otro PR.
- Merge por **squash**, para que `main` tenga un commit por issue:

```bash
gh pr merge --squash --delete-branch
```

- Después del merge, actualiza tu copia local:

```bash
git switch main && git pull --ff-only
```

### 7.6 Qué no hacer

- No hagas push directo a `main`. La protección lo bloquea, y es intencional.
- No uses `git push --force` en `main`.
- No mezcles en un PR cambios no relacionados con su issue.
- No abras un PR sin issue.
- No dejes ramas viejas: se borran al hacer merge.
- No hagas commits del bot de datos a `main`. El bot solo escribe en `data`.

### 7.7 Etiquetas, hitos y versiones

Etiquetas:
- Tipo: `feature`, `bug`, `docs`, `ci`, `chore`.
- Área: `mailer`, `extract`, `fetch`, `report`, `config`, `ui`.
- Prioridad: `priority:high`, `priority:low`.
- Estado especial: `blocked`, `good first issue`.

Hitos:
- `MVP`: CLI, extracción, correo y workflow diario funcionando.
- `UI`: interfaz para gestionar productos sin editar el TOML a mano.
- `Public release`: revisión final de seguridad, documentación y apertura del repositorio.

Versiones: etiquetas semánticas (`v0.1.0`, `v0.2.0`). Se crea una etiqueta y una release de GitHub al cerrar cada hito.

### 7.8 Antes de hacer público el repositorio

Revisa estos puntos antes de cambiar la visibilidad:

1. Busca secretos en todo el historial, no solo en el código actual. Usa `gitleaks` o `git log -p` con búsqueda por patrones.
2. Confirma que `productos.toml` no esté versionado con datos personales.
3. Revisa que no haya rastros de direcciones de correo personales en commits o fixtures.
4. Activa la regla de Actions: en repositorios públicos, los workflows programados se desactivan tras 60 días sin actividad. Documenta cómo reactivarlos en el README.
5. Actualiza el README con el enlace de plantilla ("Use this template") y marca el repositorio como *template*.
6. Agrega licencia MIT y `CONTRIBUTING.md`.

---

## 8. Workflow diario de desarrollo (resumen para el agente)

Para cada tarea:

1. Confirma que existe un issue. Si no, créalo.
2. `git switch main && git pull --ff-only`
3. `git switch -c <tipo>/<n>-<slug>`
4. Implementa en commits pequeños, en formato Conventional Commits.
5. `cargo fmt && cargo clippy -- -D warnings && cargo test`
6. `git push -u origin <rama>`
7. `gh pr create --draft --fill --base main` (o `gh pr create` si está lista)
8. Espera el CI. Corrige si falla.
9. `gh pr ready` y luego `gh pr merge --squash --delete-branch`
10. `git switch main && git pull --ff-only`
11. Cierra el issue si el PR no lo cerró automáticamente.

---

## 9. Entregables de la fase inicial

Primer issue del proyecto: **"Scaffold project and CI"**. Su PR debe incluir `Cargo.toml`, la estructura de carpetas vacía con `mod.rs` mínimos, `ci.yml`, `.gitignore`, `.env.example`, `productos.example.toml`, las plantillas de issue y PR, y un README inicial.

Después, en este orden, un issue y un PR por cada uno:

1. Configuración (`config.rs`) con validación.
2. Estado (`state.rs`) con escritura atómica y poda.
3. Extracción por JSON-LD, con fixtures.
4. Extracción por selectores CSS.
5. Descarga con límites por dominio y `robots.txt`.
6. Evaluación de cambios.
7. Generación del informe.
8. Mailer Gmail y mailer Resend.
9. CLI completa, incluida `--dry-run` y `--offline`.
10. Workflow `daily.yml` con rama `data`.
11. README completo y `CONTRIBUTING.md`.

Criterios de aceptación de la fase MVP:
- `cargo build --release`, `cargo test` y `cargo clippy -- -D warnings` pasan.
- `pricewatch run --dry-run --offline` funciona con los fixtures.
- Hay pruebas para extracción por JSON-LD, extracción por selectores, formatos de precio, detección de eventos, poda del historial y la guarda de envío diario.
- No hay secretos en el repositorio.
- El workflow diario se ejecuta manualmente con éxito y envía un correo de prueba.

Al terminar cada PR, indica el número del PR, el issue que cerró y los pasos pendientes que requieran acción del dueño, como crear secretos o activar Actions.
