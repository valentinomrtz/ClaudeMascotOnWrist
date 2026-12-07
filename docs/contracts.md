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

## 8. Compartir con el reloj (Amazfit Active Max, Zepp OS 5 / API 4.2)

Flujo: `TOW (PC) ──HTTP LAN──▶ Side Service (app Zepp en el móvil) ──BLE/ZML──▶ página del reloj ──localStorage──▶ tarjeta (app-widget)`.

**Servidor en TOW** (`src-tauri/core/src/share.rs`, std puro sobre `TcpListener`):
- Desactivado por defecto. Configuración en `%LOCALAPPDATA%\TOW\share.json`: `{ "v":1, "enabled":bool, "port":47615, "token":"XXXXXXXX" }`.
- El token tiene 8 caracteres del alfabeto `ABCDEFGHJKLMNPQRSTUVWXYZ23456789` y se genera con el RNG del SO.
- Escucha en `0.0.0.0:<port>`. La única ruta es `GET /v1/usage`, con la cabecera `Authorization: Bearer <token>` (comparación en tiempo constante).
  - `200` con `application/json`, `Cache-Control: no-store` y el contenido de `usage.json` tal cual.
  - `404` si aún no hay `usage.json`.
  - `401` si el token es incorrecto, con un retraso de 300 ms.
  - `405` si el método no es GET y `404` para cualquier otra ruta.
- Petición máxima de 8 KiB y timeout de lectura de 3 s. Cada conexión tiene su hilo, con un máximo de 4 a la vez; el resto se cierran.
- Comandos Tauri:
  - `share_status`, que devuelve `{ enabled, port, token, addresses: string[] }` con las IPv4 de la LAN;
  - `share_enable`, `share_disable` y `share_regenerate_token`, que devuelven el mismo objeto.
- Si `enabled` está activo, el servidor se arranca al iniciar la app.

**App del reloj** (`zepp/`, proyecto Zeus; configVersion v3, apiVersion 4.0, platforms `{ "st":"r", "dw":480 }`):
- `setting/`: dos TextInput con `settingsKey` `host` (p. ej. `192.168.1.20:47615`) y `token`.
- `app-side/`: atiende `onRequest({method:'GET_USAGE'})` con `fetch` a `http://<host>/v1/usage` y la cabecera Bearer. Responde `{ ok, status, data }`.
- `page/`: pide los datos al abrirse y cada 60 s mientras está abierta. Usa el mismo mapeo que `src/provider/statusline.js`, copiado en `zepp/shared/usage.js` porque no puede importar fuera de `zepp/`. Guarda el snapshot en localStorage (`tow.snapshot`).
  - Pinta dos ARC: semana fuera (`#6B8AFD`) y sesión dentro (`#D97757`). En el centro, el % de sesión; debajo, el % semanal y las horas de reinicio. Fondo negro (AMOLED).
- `app-widget/` (Shortcut Card): lee `tow.snapshot` de localStorage y lo pinta en compacto. Al hacer clic abre la página.

## 9. Responder a Claude Code desde el reloj (modo «Fuera»)

Maqueta: `docs/mockups/watch-remote.html`. Se basa en hooks oficiales de Claude Code (https://code.claude.com/docs/en/hooks): `PermissionRequest` y `Stop`.

### 9.1 `tow.exe --hook` (tow-core `remote.rs`)
- Lee stdin (máximo 1 MiB). Solo actúa si en `share.json` están `enabled && away`; si no, sale al instante con código 0 y SIN salida.
- `PermissionRequest`:
  - `tool_name == "AskUserQuestion"`: solo si todas las preguntas son de opción única (`multiSelect` falso o ausente) y tienen opciones. Crea un evento `ask` con `questions: [{question, header, options:[label]}]`. En otro caso, sin salida.
  - `ExitPlanMode`: sin salida (no se admite en v1).
  - Resto de herramientas: evento `perm` con `tool` y `summary`. `summary` es: `command` si es Bash; `file_path` si es Edit, Write, MultiEdit o Read; `url` si es WebFetch; en otro caso, el JSON compacto de `tool_input`. Siempre se recorta a 300 caracteres. `canAlways` vale `permission_suggestions.length > 0`.
  - Escribe `%LOCALAPPDATA%\TOW\pending\<id>.json` de forma atómica: `{v:1,id,kind,ts,project,tool?,summary?,questions?,canAlways?}`.
    - `id` tiene 12 caracteres hexadecimales aleatorios.
    - `project` es el nombre de la carpeta de `cwd`, nunca la ruta completa.
  - Comprueba cada 300 ms si existe `<id>.answer.json`, durante un máximo de `awayTimeoutSec` (120 por defecto). Al acabar borra los dos ficheros.
  - Salida según la respuesta:
    - `{"decision":"allow"}`: `{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}`.
    - `"deny"`: `behavior:"deny"` con `message:"Denegado desde el reloj."`.
    - `"allow_always"`: `allow` más `updatedPermissions` = `permission_suggestions` con `destination` cambiado a `"session"`.
    - `ask` con `{"answers":{"<pregunta>":"<label>"}}`: `allow` más `updatedInput` = `tool_input` con `answers` añadido. Cada label debe ser una opción válida; si no, sin salida.
  - Si se agota el tiempo o la respuesta no es válida, no hay salida y se muestra el diálogo normal.
- `Stop`: evento `done` con `summary` igual a `last_assistant_message`, en una sola línea y recortado a 240 caracteres. No espera nada y sale sin salida. Los `done` caducan a la hora; como máximo se guardan 20.
- Ningún error produce un panic ni bloquea Claude Code: sale con 0 y sin salida.

### 9.2 Servidor (ampliación de §8, misma autenticación Bearer)
- `GET /v1/state`: `{v:1, away, awayTimeoutSec, usage: <objeto de usage.json o null>, events: [eventos pendientes sin respuesta, el más reciente primero]}`.
- `POST /v1/answer`: cuerpo JSON de máximo 4 KiB con `Content-Length` obligatorio y uno de estos formatos: `{id, decision}`, `{id, answers}` o `{id, dismiss:true}` (este último, solo para `done`).
  - Respuestas: `204`, `404` si el id no existe y `400` si el cuerpo es inválido.
  - `id` debe cumplir `^[0-9a-f]{12}$`.
- `POST /v1/away` con `{away: bool}`: devuelve `204`.
- Bloqueo anti-fuerza bruta: 10 tokens incorrectos en 60 s bloquean el servidor 60 s (responde `429`).

### 9.3 Instalación y control en TOW
- `share.json` añade `away: false` y `awayTimeoutSec: 120`.
- Comandos Tauri: `remote_status` (devuelve `{hooksInstalled, away, awayTimeoutSec}`), `remote_install`, `remote_uninstall` y `set_away {away}`.
- `remote_install` añade a `settings.json` → `hooks.PermissionRequest` y `hooks.Stop` una entrada `{"hooks":[{"type":"command","command":"\"<exe>\" --hook","timeout":630}]}`, sin `matcher` (supera el máximo de 300 s de espera). Comando extra `set_away_timeout {sec}`. Códigos extra en `/v1/answer`: 409 (ya respondido), 411, 413.
  - Conserva las entradas existentes y es idempotente.
  - Mismas garantías que la status line: copia de seguridad, rechazo de JSON inválido y escritura atómica.
  - `remote_uninstall` quita solo las entradas propias y elimina los arrays o el objeto `hooks` si quedan vacíos.
- Bandeja: casilla «Modo fuera (reloj)».
- Ajustes: sección «Responder desde el reloj» con botones Conectar/Desconectar hooks, el interruptor Modo fuera y el tiempo de espera.

### 9.4 App del reloj
- Side Service: métodos `GET_STATE`, `ANSWER` y `SET_AWAY`, mapeados a §9.2.
- Página:
  - Inicio como en la maqueta: anillos en el bisel, textos dentro y pastilla de pendientes.
  - Pantallas `perm`, `ask` (una pregunta tras otra) y `done`.
  - Consulta `GET_STATE` cada 5 s mientras está abierta y vibra cuando llega un evento nuevo.

## 10. Mascota: estado de actividad (crab-buddy, MIT)

La mascota y la lógica de herramienta → estado se adaptan de https://github.com/pvjbuilds/crab-buddy (MIT, © 2026 pvjbuilds). Hay que mantener el aviso de licencia en `THIRD_PARTY_NOTICES.md`. La referencia visual es `docs/mockups/watch-remote.html`.

### 10.1 PC
- `tow.exe --hook` procesa también `SessionStart`, `UserPromptSubmit`, `PreToolUse` y `Stop`. Escribe de forma atómica `%LOCALAPPDATA%\TOW\activity.json`:
  `{ "v":1, "mood":"idle|think|read|type|test|git|web|sub|mcp|run|ask|done", "label":"...", "project":"<nombre de carpeta>", "ts":<epoch s> }`
  - Solo se escribe si `share.enabled`; no depende de away. Nunca se guarda el prompt ni el contenido de los ficheros.
  - `SessionStart` → `idle`. `UserPromptSubmit` → `think` («Pensando»). `Stop` → `done` (`label` = resumen de 120 caracteres). `PermissionRequest` → `ask`, además de su lógica de §9.
  - `PreToolUse` se clasifica así, con un `label` corto en español:
    - Read/Grep/Glob/LS → `read`, «Leyendo <archivo>».
    - Edit/Write/MultiEdit/NotebookEdit → `type`, «Editando <archivo>».
    - Bash con `(npm|pnpm|yarn) (run )?test|pytest|jest|vitest|cargo test|go test|node --test` → `test`, «Tests: <cmd>».
    - Bash con `git (commit|push|merge|rebase)` → `git`, «git <sub>».
    - Resto de Bash → `run`, «Ejecutando <cmd>».
    - WebFetch/WebSearch → `web`, «Buscando en la web».
    - Task/Agent → `sub`, «Delegando en un agente».
    - `mcp__<srv>__*` → `mcp`, «Usando <srv>».
    - Otra herramienta → `run`, «<Tool>».
    - `<archivo>` es solo el nombre del fichero, sin ruta. `<cmd>` se recorta a 40 caracteres.
- Los hooks de actividad (`SessionStart`, `UserPromptSubmit`, `PreToolUse`) se instalan con `"async": true, "timeout": 5` y no producen salida. `PermissionRequest` y `Stop` siguen siendo síncronos y rápidos.
- `GET /v1/state` añade `activity` (el objeto anterior o null).

### 10.2 Reloj
- Fotogramas PNG pre-renderizados del cangrejo (rejilla de 38×30 escalada ×8 = 304×240) en `zepp/assets/common.r/crab/<mood>_<n>.png`. Los genera `zepp/tools/render-crab.mjs`, en Node sin dependencias (codificador PNG propio con zlib). Se animan con `IMG_ANIM`.
- El estado mostrado se deriva así:
  - `idle` con más de 10 min, o sin `activity` → `doze` («Chilling»).
  - `done` con más de 60 s → `doze`.
  - Entre las 00:00 y las 05:00 locales, `doze` → `night`.
  - Cada estado se mantiene al menos 5 s en pantalla.
- Cara principal: cangrejo, estado en mayúsculas y `label · project`. Con un evento `perm` o `ask` pendiente, el cangrejo pasa a `ask` y el comando y los botones aparecen debajo, en la misma cara.
- Deslizar a la derecha muestra el uso (anillos en el bisel); deslizar a la izquierda vuelve.

## 11. Mando a distancia: responder a «terminado», «Parar» y frescura del uso

### 11.1 Responder a «terminado» (solo en modo Fuera)
- `Stop` crea el `done` con `canReply: true` y espera hasta `awayTimeoutSec` (comprueba cada 300 ms) una respuesta en `<id>.answer.json`.
  - `{id, reply:"<texto>"}`: el hook sale con `{"decision":"block","reason":"Mensaje del usuario desde el reloj: <texto>"}` y Claude sigue trabajando con esa orden. El evento se borra.
  - `{id, dismiss:true}` (borra el evento): sale sin salida.
  - Sin respuesta, modo Fuera desactivado o petición de «Parar»: sale sin salida y el evento se queda como `done` normal (sin `canReply`) durante la hora habitual.
  - Si TOW está cerrado o hay una petición de «Parar», no espera.
- `reply`: texto de 1 a 300 caracteres tras recortar espacios, sin caracteres de control. Solo vale para un `done` con `canReply`; en otro caso, 400.
- Mientras espera, la terminal de Claude Code muestra el hook en curso: es el precio de poder contestar desde el reloj.
- Reloj: un `done` con `canReply` se trata como bloqueante (aparece solo en la cara principal y vibra). Muestra el resumen y una rejilla 2x2 con las tres respuestas rápidas y «Cerrar».
- Respuestas rápidas: ajustes de la app en Zepp (`reply1`..`reply3`, máx. 40 caracteres en el reloj). Por defecto: «Continúa», «Ejecuta los tests», «Haz commit». El side service las adjunta como `replies` a cada respuesta.

### 11.2 Parar
- `POST /v1/stop` con exactamente `{stop:true}` → escribe `%LOCALAPPDATA%\TOW\stop.json` `{ts}` y responde 204. `GET /v1/state` añade `stopPending: bool`.
- La petición caduca a los 10 min. La consume (la borra) el primer hook que llegue:
  - `PreToolUse`: salida `{"continue":false,"stopReason":"Parado desde el reloj."}`.
  - `PermissionRequest`: `deny` con `message:"Parado desde el reloj."` e `interrupt:true`.
  - `Stop`: no espera respuesta.
  - `UserPromptSubmit` la borra sin actuar (el usuario ya ha dado una orden nueva).
- Actividad tras parar: `idle` con label «Parado desde el reloj.».
- Funciona con compartir activado, esté o no el modo Fuera.
- `PreToolUse` pasa a hook síncrono con `timeout: 10` (los otros dos de actividad siguen asíncronos). Al arrancar, TOW actualiza solo los hooks ya conectados con una forma antigua (`hooks_config::needs_upgrade` + `install`).
- Reloj: botón «Parar» junto a «Fuera» mientras el estado es de trabajo (`think`, `read`, `type`, `test`, `git`, `web`, `sub`, `mcp`, `run`, `ask`). Primer toque: «¿Parar?» durante 3 s; segundo toque: envía. Con la petición en curso muestra «Parando…».

### 11.3 Frescura del uso
- Pantalla de uso: debajo de las cifras, «Actualizado hace N min/h/d» (o «ahora») a partir de `captured_at`. En ámbar si el dato está `stale` o hay un error.
