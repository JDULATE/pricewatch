<div align="center">

# pricewatch

**Tus productos. Tus precios. Tu correo.**

Un vigilante de precios open source que corre solo en GitHub Actions. Sin servidor, sin base de datos, sin dejar tu computadora encendida.

[![License: MIT](https://img.shields.io/badge/license-MIT-a3e635?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021-orange?style=flat-square&logo=rust)](Cargo.toml)
[![GitHub Actions](https://img.shields.io/badge/GitHub%20Actions-daily-2088ff?style=flat-square&logo=githubactions&logoColor=white)](.github/workflows/daily.yml)
[![Tests](https://img.shields.io/badge/tests-105%20passing-brightgreen?style=flat-square)](tests)

</div>

---

## ¿Qué es pricewatch?

pricewatch revisa una lista de URLs de productos **una vez al día** y te envía un informe por correo con lo que cambió: bajas de precio, metas cumplidas, productos que vuelven a stock y errores.

Se ejecuta en tu propia copia privada del repositorio. El historial de precios se guarda en una rama del mismo repositorio, así que no necesitas servidor ni base de datos.

### Plantilla pública, copia privada

| | Este repositorio (plantilla) | Tu copia privada |
|---|---|---|
| Qué es | Código, documentación y workflows | Una copia creada con **Use this template** |
| Qué contiene | Nada de nadie: ni secretos ni productos | Tus secretos, tu `productos.toml` y tu historial de precios |
| Dónde viven tus datos | — | Secretos en *GitHub Secrets*; lista e historial en la rama `data` |
| ¿Ejecuta el job diario? | No (está marcado como plantilla) | Sí, cada día |

Por eso la copia **debe ser privada**: la rama `data` revela qué productos sigues, y en un repositorio público todas las ramas son públicas.

## Características

- 🔎 **Lectura confiable de precios** — primero datos estructurados `JSON-LD`; si no hay, tus selectores CSS. Nunca inventa un precio
- 🎯 **Alertas a tu medida** — meta de precio, porcentaje mínimo de baja, aviso al volver a stock
- 📬 **Informe por correo** — HTML compatible con Gmail más versión de texto, en español
- 📈 **Historial** — precio anterior y mínimo histórico por producto (hasta 365 días)
- 🤝 **Respeto a los sitios** — `robots.txt`, `Crawl-delay`, límites por dominio, reintentos con espera y `User-Agent` propio
- 💰 **Dinero exacto** — precios con decimales exactos y moneda guardada, sin errores de redondeo
- 🔒 **Privado por diseño** — tus secretos en GitHub Secrets y tu lista de productos en una rama privada
- 🧪 **Modo de prueba** — `--dry-run` y `--offline` para probar sin enviar nada

## Inicio rápido

> **Usa siempre una copia privada.** La rama `data` guarda tu lista de productos y tu historial de precios. Si tu copia fuera pública, cualquiera los vería.

1. **Crea tu copia.** Pulsa **Use this template → Create a new repository** y elige **Private**.
2. **Permisos de Actions.** En *Settings → Actions → General → Workflow permissions* elige **Read and write permissions**.
3. **Configura el correo** (siguiente sección): Resend o Gmail.
4. **Primera ejecución.** En *Actions → daily → Run workflow*. La primera vez crea la rama `data` con un `productos.toml` de ejemplo y se detiene con un aviso: es lo esperado.
5. **Agrega tus productos.** En la rama `data`, edita `productos.toml` con tus URLs (ver [Configuración de productos](#configuración-de-productos)).
6. **Prueba sin enviar nada.** *Actions → daily → Run workflow* con **dry_run** marcado. Imprime el informe en el registro, sin correo ni estado.
7. **Prueba real.** Ejecútalo otra vez sin `dry_run`. Recibes el correo y aparece un commit `chore(data): update state …` en la rama `data`.

Desde ahí corre solo cada día a las 6:30 a. m. (hora de Costa Rica). Si el informe de hoy ya se envió, una segunda ejecución no envía otro.

## Configuración del correo

Los secretos se crean en *Settings → Secrets and variables → Actions → New repository secret*.

### Opción A: Resend (la más simple)

1. Crea una cuenta en [resend.com](https://resend.com/signup).
2. En [API Keys](https://resend.com/api-keys) crea una clave con permiso **Sending access**.
3. Crea estos secretos:

   | Secreto | Valor |
   |---|---|
   | `MAIL_PROVIDER` | `resend` |
   | `RESEND_API_KEY` | la clave que creaste |
   | `MAIL_FROM` | `onboarding@resend.dev` |
   | `MAIL_TO` | el correo con el que creaste tu cuenta de Resend |

Sin dominio propio, Resend solo permite enviar desde `onboarding@resend.dev` al correo de tu cuenta, que basta para un informe personal. Para enviar a otras direcciones, verifica un dominio en Resend y usa un remitente como `Pricewatch <informe@tudominio.com>` en `MAIL_FROM`.

### Opción B: Gmail

1. Activa la verificación en dos pasos en tu cuenta de Google y crea una **contraseña de aplicación** en [myaccount.google.com/apppasswords](https://myaccount.google.com/apppasswords). No uses tu contraseña normal.
2. Crea estos secretos (`MAIL_PROVIDER` no hace falta: `gmail` es el valor por defecto):

   | Secreto | Valor |
   |---|---|
   | `GMAIL_USER` | tu dirección de Gmail |
   | `GMAIL_APP_PASSWORD` | la contraseña de aplicación de 16 letras |
   | `MAIL_TO` | donde quieres recibir el informe (puede ser la misma) |

### Cambiar la hora

El horario está en `.github/workflows/daily.yml`, línea `cron`, en **UTC**. `30 12 * * *` son las 6:30 a. m. de Costa Rica (UTC-6, sin horario de verano). GitHub puede retrasar unos minutos las ejecuciones programadas en horas de mucha carga.

## Configuración de productos

`productos.toml` vive en la rama `data` de tu copia (no en `main`). Parte de `productos.example.toml`:

```toml
[settings]
timezone = "America/Costa_Rica"
currency_default = "CRC"
send_only_if_changes = false
min_seconds_per_domain = 10
max_requests_per_domain = 5
user_agent = "pricewatch/0.1 (+https://github.com/TU_USUARIO/pricewatch)"

[[product]]
name = "Teclado mecánico X"
url = "https://ejemplo.com/producto/teclado-x"
target_price = 45000
alert_on_drop_percent = 10
alert_on_stock = true
# price_selector = ".precio"     # solo si la página no tiene JSON-LD
# stock_selector = ".stock"
```

### `[settings]` (todo es opcional)

| Campo | Por defecto | Qué hace |
|---|---|---|
| `timezone` | `America/Costa_Rica` | Zona horaria para la fecha del informe |
| `currency_default` | `CRC` | Moneda si la página no la indica |
| `send_only_if_changes` | `false` | `true`: solo envía correo si hay algo que reportar (cambios o errores) |
| `min_seconds_per_domain` | `10` | Segundos mínimos entre peticiones al mismo dominio |
| `max_requests_per_domain` | `5` | Tope de peticiones por dominio en cada ejecución |
| `user_agent` | `pricewatch/0.1` | Identificación ante los sitios; pon tu repositorio o un contacto |

### `[[product]]`

| Campo | Obligatorio | Qué hace |
|---|---|---|
| `name` | sí | Nombre en el informe |
| `url` | sí | Página del producto (`http` o `https`) |
| `target_price` | no | Avisa cuando el precio baja a este valor o menos |
| `alert_on_drop_percent` | no | Umbral: solo reporta bajas de este porcentaje o más (1 a 100) |
| `alert_on_stock` | no | `true`: avisa cuando vuelve a estar en stock |
| `price_selector` | no | Selector CSS del precio, si no hay JSON-LD |
| `stock_selector` | no | Selector CSS de la disponibilidad |

Reglas de los avisos:

- **Meta cumplida:** se avisa una vez, cuando el precio cruza la meta, no todos los días.
- **Bajas:** sin `alert_on_drop_percent` se reporta cualquier baja; con él, solo las que lleguen al umbral.
- **Agotado:** siempre se reporta. **Volvió a stock:** solo con `alert_on_stock = true`.
- **Selectores:** el precio se lee de `content`, `data-price` o del texto del primer elemento que coincida. El stock se considera agotado si el texto dice "agotado", "sin stock", "sold out"… o si el elemento está `disabled`.
- Si no se puede obtener un precio fiable, el producto aparece en **Errores** con el motivo.

Verifica una URL antes de agregarla (necesita [Rust](https://rustup.rs)):

```bash
cargo run --release -- check https://tienda.com/producto/x
cargo run --release -- check https://tienda.com/producto/x --price-selector ".precio" --stock-selector ".stock"
```

## Cómo respeta a los sitios

- Lee `robots.txt` y no descarga lo que está prohibido (respeta `Crawl-delay`).
- Espera entre peticiones al mismo dominio (mínimo configurable, más 0 a 3 s aleatorios).
- Ante `429` o `503` respeta `Retry-After` o espera cada vez más, con máximo 3 reintentos.
- Tras 5 errores seguidos en un dominio lo pausa durante esa ejecución.
- Se identifica con el `User-Agent` que tú configuras.

## Uso local

```bash
cargo run --release -- run --dry-run              # descarga de verdad, pero no envía ni guarda
cargo run --release -- run --dry-run --offline    # usa los fixtures de tests/fixtures, sin red
cargo run --release -- run                        # revisión completa (necesita variables de correo)
```

Opciones comunes: `--config <archivo>` (por defecto `productos.toml`) y `--state <archivo>` (por defecto `data/state.json`).

Para uso local copia `.env.example` a `.env` y completa tus datos. `.env` está en `.gitignore`: **nunca lo subas**.

`--offline` implica `--dry-run`, así que jamás envía correo ni escribe estado con precios de prueba. Cada URL se resuelve a un fixture por el último segmento de su ruta (`…/teclado-x` lee `tests/fixtures/teclado-x.html`).

## Seguridad y privacidad

- Los secretos solo viven en *GitHub Secrets* y en tu `.env` local. Nunca los pongas en el código ni en `productos.toml`.
- Tu copia debe ser **privada**: `data/productos.toml` y `data/state.json` revelan qué productos sigues.
- Usa claves de Resend con permiso *Sending access* y contraseñas de aplicación de Gmail, nunca tu contraseña principal. Si una clave se filtra, revócala y crea otra.

### Si los workflows dejan de ejecutarse

GitHub desactiva los workflows programados tras 60 días sin actividad en el repositorio. Para reactivarlo: pestaña *Actions → daily → Enable workflow*.

## Documentación

| Archivo | Contenido |
|---|---|
| [productos.example.toml](productos.example.toml) | Ejemplo de configuración de productos |
| [.env.example](.env.example) | Variables de entorno para uso local |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Flujo de trabajo, convenciones y estructura del código |
| [.github/workflows/daily.yml](.github/workflows/daily.yml) | Ejecución diaria y horario |
| [.github/workflows/ci.yml](.github/workflows/ci.yml) | Formato, clippy y pruebas |

Antes de abrir un PR: `cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test`

## Licencia

[MIT](LICENSE)
