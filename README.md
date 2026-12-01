# TokenUsageWidget (TOW)

Widget minimalista para Windows 11 que muestra el porcentaje de uso de la **sesión (5 h)** y de la **semana** de tu plan de Claude, con las horas de reinicio de cada ventana.

Funciones:

- Barras horizontales o verticales, o anillo concéntrico.
- Tema claro, oscuro o según el sistema.
- Colores editables.
- Icono en la bandeja del sistema.
- Aviso al superar un umbral de uso.

## Cómo funciona

TOW usa la [status line oficial de Claude Code](https://code.claude.com/docs/en/statusline). Claude Code le entrega el JSON con `rate_limits`, y TOW guarda solo ese dato en local.

- Sin red, sin login y sin tokens. TOW no lee nunca `.credentials.json`.
- Solo se guarda `rate_limits`: no se guardan rutas, identificadores de sesión ni transcripts.
- **Limitación:** el dato se actualiza solo mientras uses Claude Code. Si no lo usas, el widget muestra "desactualizado".
- Requisitos: plan Pro o Max y una versión reciente de Claude Code.

## Instalación

1. Descarga el instalador NSIS (`TokenUsageWidget-nsis`) de los artefactos del workflow `build-windows` de GitHub Actions, o compílalo (ver [Desarrollo](#desarrollo)).
2. Abre TOW y ve a **Ajustes → "Conectar"**. Esto añade la status line a Claude Code.
   - Antes de modificar nada, TOW crea una copia de seguridad en `settings.json.tow-backup`.
   - Si ya tenías una status line, TOW la encadena: sigue funcionando.
3. Para desconectar, usa **"Desconectar"**: restaura la configuración original.

## Uso

- Arrastra el widget para moverlo.
- Doble clic o clic derecho para abrir los ajustes.
- El menú de la bandeja permite mostrar u ocultar el widget, abrir los ajustes y salir.

## Desarrollo

Requisitos:

- Node 22.
- Rust estable.
- WebView2 (viene instalado en Windows 11).

Comandos:

```bash
npm ci
npm run dev
npm test
cargo test --manifest-path src-tauri/Cargo.toml -p tow-core
npm run build
```

`npm run build` genera el instalador NSIS en `src-tauri/target/release/bundle/nsis/`.

Estructura:

```
src/ui/         interfaz (widget, ajustes, tema)
src/provider/   lectura y mapeo de la status line
src/store/      preferencias (localStorage)
src/scheduler/  intervalo, cuenta atrás y umbral de aviso
src-tauri/      app Tauri v2 (ventanas, bandeja, comandos); core/ es el crate tow-core
tests/          tests JS con node --test
```

## Privacidad y limitaciones conocidas

- Al reescribir `settings.json` se pierde el formato original del fichero. La copia `settings.json.tow-backup` lo conserva.
- Una status line previa escrita para bash puede no funcionar si Claude Code no expone Git Bash.
- No hay bloqueo frente a escrituras simultáneas de Claude Code.

## Aviso legal

TokenUsageWidget es un proyecto independiente y no está afiliado, respaldado ni patrocinado por Anthropic. Claude es una marca de Anthropic.
