# pricewatch

Revisa una lista de URLs de productos **una vez al día** y te envía un informe de precios por correo. Se ejecuta en GitHub Actions: sin servidor, sin base de datos y sin dejar tu computadora encendida.

## Cómo funciona

1. Cada día a las 6:30 a. m. (hora de Costa Rica) GitHub Actions ejecuta el programa.
2. Para cada producto lee el precio, la moneda y la disponibilidad de la página: primero desde los datos estructurados `JSON-LD` y, si no los hay, con los selectores CSS que definas.
3. Compara con el último precio guardado y detecta bajas, subidas, metas cumplidas y cambios de stock.
4. Envía un informe por correo (Resend o Gmail) y guarda el historial en la rama `data` de **tu copia privada**.

### Respeto a los sitios

- Lee `robots.txt` y no descarga lo que está prohibido (respeta `Crawl-delay`).
- Espera entre peticiones al mismo dominio (mínimo configurable, más 0 a 3 s aleatorios).
- Ante `429` o `503` respeta `Retry-After` o espera cada vez más, con máximo 3 reintentos.
- Tras 5 errores seguidos en un dominio lo pausa durante esa ejecución.
- Se identifica con un `User-Agent` propio que tú configuras.

## Instalación (10 minutos)

> **Usa siempre una copia privada.** La rama `data` guarda tu lista de productos y tu historial de precios. Si tu copia fuera pública, cualquiera los vería.

1. **Crea tu copia.** Pulsa **Use this template → Create a new repository** y elige **Private**.
2. **Permisos de Actions.** En *Settings → Actions → General → Workflow permissions* elige **Read and write permissions**.
3. **Configura el correo** con una de las dos opciones de abajo.
4. **Primera ejecución.** En *Actions → daily → Run workflow*. La primera vez crea la rama `data` con un `productos.toml` de ejemplo y se detiene con un aviso: es lo esperado.
5. **Agrega tus productos.** En la rama `data`, edita `productos.toml` (*Add file* o el lápiz de edición) con tus URLs. Ver [Configuración de productos](#configuración-de-productos).
6. **Prueba sin enviar nada.** *Actions → daily → Run workflow* con **dry_run** marcado. Imprime el informe en el registro, sin enviar correo ni guardar estado.
7. **Prueba real.** Ejecútalo otra vez sin `dry_run`. Recibes el correo y aparece un commit `chore(data): update state …` en la rama `data`.

Desde ahí corre solo cada día. Si el informe de hoy ya se envió, una segunda ejecución no envía otro.

### Opción A: Resend (la más simple)

1. Crea una cuenta en [resend.com](https://resend.com/signup).
2. En [API Keys](https://resend.com/api-keys) crea una clave con permiso **Sending access**.
3. En tu copia, *Settings → Secrets and variables → Actions → New repository secret*:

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
- Si no se puede obtener un precio fiable, el producto aparece en **Errores** con el motivo. Nunca se inventa un precio.

Verifica una URL antes de agregarla (necesita [Rust](https://rustup.rs)):

```bash
cargo run --release -- check https://tienda.com/producto/x
cargo run --release -- check https://tienda.com/producto/x --price-selector ".precio" --stock-selector ".stock"
```

## Uso local

```bash
cargo run --release -- run --dry-run              # descarga de verdad, pero no envía ni guarda
cargo run --release -- run --dry-run --offline    # usa los fixtures de tests/fixtures, sin red
cargo run --release -- run                        # revisión completa (necesita variables de correo)
```

Opciones comunes: `--config <archivo>` (por defecto `productos.toml`) y `--state <archivo>` (por defecto `data/state.json`).

Para uso local copia `.env.example` a `.env` y completa tus datos. `.env` está en `.gitignore`: **nunca lo subes**.

`--offline` implica `--dry-run`, así que jamás envía correo ni escribe estado con precios de prueba. Cada URL se resuelve a un fixture por el último segmento de su ruta (`…/teclado-x` lee `tests/fixtures/teclado-x.html`).

## Seguridad y privacidad

- Los secretos solo viven en *GitHub Secrets* y en tu `.env` local. Nunca los pongas en el código ni en `productos.toml`.
- Tu copia debe ser **privada**: `data/productos.toml` y `data/state.json` revelan qué productos sigues.
- Usa claves de Resend con permiso *Sending access* y contraseñas de aplicación de Gmail, nunca tu contraseña principal. Si una clave se filtra, revócala y crea otra.

## Si los workflows dejan de ejecutarse

GitHub desactiva los workflows programados tras 60 días sin actividad en el repositorio. Para reactivarlo: pestaña *Actions → daily → Enable workflow*.

## Desarrollo

Consulta [CONTRIBUTING.md](CONTRIBUTING.md). Antes de abrir un PR:

```bash
cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test
```

## Licencia

[MIT](LICENSE)
