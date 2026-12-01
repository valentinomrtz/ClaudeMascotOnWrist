# TOW: contratos

Fuente de verdad para todos los agentes. Si algo no está aquí, se pregunta al orquestador. Objetivo: **Windows 11**.

## 1. Flujo de datos

```
Claude Code ──stdin JSON──▶ tow.exe --statusline ──▶ %LOCALAPPDATA%\TOW\usage.json
                                  │ (encadena la status line previa del usuario y reenvía su stdout)
TOW (ventana) ──invoke("read_usage") cada pollSec──▶ StatusLineProvider ──▶ UsageSnapshot ──▶ UI
```

No hay red, ni login, ni tokens. TOW no lee nunca `.credentials.json`.

## 2. Formato en disco

`%LOCALAPPDATA%\TOW\usage.json`, escrito de forma atómica (temp + rename) por `tow.exe --statusline`.
Solo se guarda `rate_limits`, nunca cwd, session_id ni rutas de transcript:

```json
{ "v": 1, "captured_at": 1764590000,
  "rate_limits": {
    "five_hour": { "used_percentage": 23.5, "resets_at": 1764600000 },
    "seven_day": { "used_percentage": 41.2, "resets_at": 1765000000 } } }
```

- `captured_at` y `resets_at` son epoch en segundos (UTC). `used_percentage` va de 0 a 100.
- Cualquiera de las dos ventanas, o `rate_limits` entero, puede faltar. Si el stdin no trae `rate_limits`, **no se sobrescribe** el fichero, así se conserva el último dato bueno.

`%LOCALAPPDATA%\TOW\chain.json`: `{ "v": 1, "previous": <valor original de statusLine o null> }`.

## 3. Tipos (JS, documentados con JSDoc)

```ts
type UsageWindow = { usedPct: number; resetsAt: string | null }   // usedPct acotado a 0..100; resetsAt ISO 8601 UTC, null = ya reiniciado

type UsageState =
  | 'loading'        // aún no se ha leído nada
  | 'ok'             // dato fresco
  | 'stale'          // dato más antiguo que STALE_MS (10 min) o error de lectura con último valor válido
  | 'no-data'        // status line instalada pero aún sin usage.json válido
  | 'not-installed'  // la status line de TOW no está configurada en Claude Code

interface UsageSnapshot {
  session: UsageWindow | null   // five_hour
  week:    UsageWindow | null   // seven_day
  fetchedAt: string | null      // captured_at en ISO
  stale: boolean                // state === 'stale'
  state: UsageState
}
interface UsageProvider { fetch(): Promise<UsageSnapshot> }
```

Reglas de mapeo (en `src/provider/statusline.js`, funciones puras y testeables):
- Si `resetsAt <= ahora`, la ventana ya se ha reiniciado: `usedPct = 0` y `resetsAt = null`, de modo que la UI muestra "reiniciado".
- Límite alcanzado: `usedPct >= 100`. La UI lo deriva; no es un estado aparte.

## 4. Comandos Tauri (Rust → JS, `window.__TAURI__.core.invoke`)

| Comando | Args | Devuelve |
|---|---|---|
| `read_usage` | – | `string \| null` (contenido de usage.json, o null si no existe) |
| `statusline_status` | – | `{ installed: bool, settingsPath: string, previous: any \| null }` |
| `statusline_install` | – | `{ installed: true, ... }` mismo objeto. Hace copia `settings.json.tow-backup` |
| `statusline_uninstall` | – | idem con `installed: false`; restaura `previous` |
| `notify` | `{ title: string, body: string }` | `null` (notificación nativa de Windows) |
| `open_settings` | – | `null` (abre o enfoca la ventana `settings`) |

Eventos Rust → JS: ninguno obligatorio. La bandeja llama directamente a Rust (mostrar u ocultar `main`, abrir `settings`, salir).

`settings.json` de Claude Code: `$CLAUDE_CONFIG_DIR\settings.json` si la variable está definida; si no, `%USERPROFILE%\.claude\settings.json`.
Se edita conservando el resto de claves y su orden. El comando instalado es:
`{"type":"command","command":"\"C:/ruta/a/tow.exe\" --statusline"}` (barras `/` para que funcione en Git Bash y en cmd).

## 5. Preferencias (`src/store/prefs.js`, localStorage `tow.prefs.v1`)

```js
{ view: 'bars-h' | 'bars-v' | 'ring',   // por defecto 'bars-h'
  theme: 'system' | 'light' | 'dark',    // 'system'
  sessionColor: '#D97757', weekColor: '#6B8AFD',
  pollSec: 60,                           // 10..600
  clock: '24h' | '12h',                  // '24h'
  countdown: true,
  alwaysOnTop: true,
  notifyThreshold: 90,                   // 0 = desactivado; 50..100
  pos: { x, y } | null }
```

API: `loadPrefs()`, `savePrefs(partial)` (fusiona, valida y guarda; devuelve las prefs completas), `onPrefsChange(cb)`, `DEFAULT_PREFS`.
Las dos ventanas (`main` y `settings`) comparten origen. Los cambios se propagan con el evento `storage` y con `onPrefsChange(cb)`.

## 6. Tema (CSS)

`<html data-theme="light|dark">`. Si el tema es `system`, se resuelve con `matchMedia('(prefers-color-scheme: dark)')` y se actualiza al cambiar.

| Variable | Claro | Oscuro |
|---|---|---|
| `--bg` | `#FFFFFF` | `#111111` |
| `--fg` | `#111111` | `#EDEDED` |
| `--fg-muted` | `rgba(17,17,17,.6)` (AA 4.9:1) | `rgba(237,237,237,.5)` |
| `--track` | `rgba(17,17,17,.08)` | `rgba(237,237,237,.10)` |
| `--session` | pref `sessionColor` | idem |
| `--week` | pref `weekColor` | idem |

API de `src/ui/theme.js`: `applyTheme(prefs)` fija `data-theme`, `--session` y `--week`, y se resuscribe a `matchMedia` cuando el tema es `system`.

Una sola tipografía: `"Segoe UI Variable", "Segoe UI", system-ui, sans-serif`. Sin sombras ni bordes decorativos.

## 7. Estructura

```
src/ui/          index.html (widget), settings.html, widget.js, settings.js, theme.css, render-*.js
src/provider/    statusline.js (parse + mapeo), index.js (StatusLineProvider vía invoke)
src/store/       prefs.js
src/scheduler/   scheduler.js (intervalo, tick de cuenta atrás, umbral de notificación)
src-tauri/       app Tauri v2 (ventanas, bandeja, comandos)
src-tauri/core/  crate `tow-core` sin dependencia de Tauri: captura de status line, encadenado, install/uninstall (testeable con cargo test)
tests/           *.test.js con `node --test` (sin dependencias)
```

Frontend sin bundler ni framework: módulos ES nativos y `withGlobalTauri: true`. La única dependencia de npm es `@tauri-apps/cli` (dev).
