# pricewatch

Revisa una lista de URLs de productos **una vez al día** y te envía un informe de precios por correo. Se ejecuta en GitHub Actions: sin servidor, sin base de datos y sin dejar tu computadora encendida.

> Estado: fase MVP completa. El repositorio sigue privado mientras se prepara la primera versión pública.

## Cómo funciona

1. Cada día a las 6:30 a. m. (hora de Costa Rica) GitHub Actions ejecuta el programa.
2. Para cada producto lee el precio, la moneda y la disponibilidad de la página: primero desde los datos estructurados `JSON-LD` y, si no los hay, con los selectores CSS que definas.
3. Compara con el último precio guardado y detecta bajas, subidas, metas cumplidas y cambios de stock.
4. Envía un informe por correo (Gmail o Resend) y guarda el historial en la rama `data`.

El historial vive en `state.json`, dentro de la rama `data`. Nada se escribe en `main`.

### Respeto a los sitios

- Lee `robots.txt` y no descarga lo que está prohibido (respeta `Crawl-delay`).
- Espera entre peticiones al mismo dominio (mínimo configurable, más 0 a 3 s aleatorios).
- Ante `429` o `503` respeta `Retry-After` o espera cada vez más, con máximo 3 reintentos.
- Tras 5 errores seguidos en un dominio lo pausa durante esa ejecución.
- Se identifica con un `User-Agent` propio que tú configuras.

## Configuración de productos

Copia `productos.example.toml` y adáptalo:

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
| `user_agent` | `pricewatch/0.1` | Identificación ante los sitios |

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

Verifica una URL antes de agregarla:

```bash
cargo run --release -- check https://tienda.com/producto/x
cargo run --release -- check https://tienda.com/producto/x --price-selector ".precio" --stock-selector ".stock"
```

## Instalación en GitHub (una sola vez)

1. **Copia privada.** Usa tu propio repositorio privado con este código.
2. **Permisos de Actions.** En *Settings → Actions → General → Workflow permissions* elige **Read and write permissions**.
3. **Lista de productos.** `productos.toml` no se versiona en `main`. Va en la rama privada `data`: en GitHub cambia a la rama `data`, usa *Add file → Create new file*, nómbralo `productos.toml` y pega tu configuración. Si la rama `data` no existe, créala vacía (`git switch --orphan data`) y súbela.
4. **Secretos.** En *Settings → Secrets and variables → Actions → New repository secret* crea los de tu proveedor:

   | Secreto | Gmail | Resend |
   |---|---|---|
   | `MAIL_TO` | sí | sí |
   | `MAIL_PROVIDER` | opcional (`gmail` por defecto) | `resend` |
   | `GMAIL_USER` | sí | |
   | `GMAIL_APP_PASSWORD` | sí | |
   | `RESEND_API_KEY` | | sí |
   | `MAIL_FROM` | | sí |

   Para Gmail necesitas una **contraseña de aplicación**: activa la verificación en dos pasos en tu cuenta de Google y créala en *Seguridad → Contraseñas de aplicaciones*. No uses tu contraseña normal.
5. **Primera prueba.** En la pestaña *Actions → daily → Run workflow*, marca `dry_run`. Imprime el informe en el registro, sin enviar correo ni guardar estado.
6. **Prueba real.** Ejecútalo de nuevo sin `dry_run`. Debes recibir el correo y ver un commit `chore(data): update state …` en la rama `data`.

Desde ahí se ejecuta solo cada día. Si el informe de hoy ya se envió, una segunda ejecución no envía otro.

### Si los workflows dejan de ejecutarse

En repositorios públicos GitHub desactiva los workflows programados tras 60 días sin actividad. Para reactivarlo: pestaña *Actions → daily → Enable workflow*. Un commit nuevo también cuenta como actividad.

## Uso local

Requiere [Rust](https://rustup.rs) (edición 2021).

```bash
cargo run --release -- run --dry-run              # descarga de verdad, pero no envía ni guarda
cargo run --release -- run --dry-run --offline    # usa los fixtures de tests/fixtures, sin red
cargo run --release -- run                        # revisión completa (necesita variables de correo)
```

Opciones comunes: `--config <archivo>` (por defecto `productos.toml`) y `--state <archivo>` (por defecto `data/state.json`).

Para uso local copia `.env.example` a `.env` y completa tus datos. El archivo `.env` está en `.gitignore`: **nunca lo subas**.

`--offline` implica `--dry-run`, así que jamás envía correo ni escribe estado con precios de prueba. Cada URL se resuelve a un fixture por el último segmento de su ruta (`…/teclado-x` lee `tests/fixtures/teclado-x.html`).

## Desarrollo

Consulta [CONTRIBUTING.md](CONTRIBUTING.md). Antes de abrir un PR:

```bash
cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test
```

## Licencia

[MIT](LICENSE)
