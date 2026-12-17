# Cómo contribuir

Gracias por querer ayudar. Este proyecto sigue un flujo corto y estricto: todo cambio entra por Pull Request y parte de un issue.

## Flujo de trabajo

1. **Issue primero.** No se escribe código sin un issue. Usa las plantillas `feature` o `bug`. El título va en inglés, en imperativo (`Add Gmail SMTP mailer`), con contexto, comportamiento esperado y criterios de aceptación en lista.
2. **Una rama por issue**, creada desde `main` actualizado:

   ```bash
   git switch main && git pull --ff-only
   git switch -c feat/12-gmail-mailer
   ```

   Formato: `<tipo>/<número>-<descripción-corta>`. Tipos: `feat`, `fix`, `docs`, `test`, `refactor`, `chore`, `ci`.
3. **Commits pequeños** en formato [Conventional Commits](https://www.conventionalcommits.org/), en inglés:

   ```
   feat(mailer): add Gmail SMTP sender

   Refs #12
   ```

   Cada commit debe compilar y pasar las pruebas. Usa `Refs #N` en los commits y `Closes #N` solo en el PR.
4. **Pull Request** hacia `main` con título en formato Conventional Commits y la plantilla del repositorio (resumen, `Closes #N`, cómo se probó, lista de verificación). Si falta trabajo, ábrelo como borrador.
5. **Merge por squash** cuando el check `ci` esté en verde. La rama se borra sola.

Nunca hagas push directo a `main`, ni mezcles en un PR cambios que no pertenezcan a su issue.

## Antes de subir cambios

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

Revisa también `git status` y `git diff --staged`: no deben aparecer `.env`, secretos, `target/` ni `productos.toml`.

## Convenciones del proyecto

- **Idioma:** código, comentarios técnicos, commits, issues, ramas y PRs en inglés. Textos del correo, README y documentación de usuario en español.
- **Dinero:** usa `rust_decimal`, nunca `f64`, y guarda siempre la moneda.
- **Sin secretos en el repositorio.** Todo llega por variables de entorno o GitHub Secrets, y nunca se escribe en los logs.
- **Respeto a los sitios:** no desactives `robots.txt`, los límites por dominio ni los reintentos con espera.
- **Pruebas:** cada comportamiento nuevo lleva su prueba. La extracción usa HTML de ejemplo en `tests/fixtures/`; las descargas y el correo se prueban contra un servidor local, nunca contra internet.
- **Datos personales:** ejemplos y fixtures usan datos ficticios (`ejemplo.com`, `you@example.com`).

## Estructura

| Archivo | Responsabilidad |
|---|---|
| `src/main.rs` | CLI: `run`, `run --dry-run`, `check <url>` |
| `src/app.rs` | Pipeline: fixtures offline y construcción del informe |
| `src/config.rs` | Carga y validación de `productos.toml` |
| `src/fetch.rs` | Descarga con límites por dominio, `robots.txt` y reintentos |
| `src/extract.rs` | Precio, moneda y disponibilidad (JSON-LD y selectores) |
| `src/state.rs` | `state.json`, historial y poda |
| `src/evaluate.rs` | Detección de cambios y alertas |
| `src/report.rs` | Informe HTML y texto plano |
| `src/mailer/` | Gmail (SMTP) y Resend (API REST) |
