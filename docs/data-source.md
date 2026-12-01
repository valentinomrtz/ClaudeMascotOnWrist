# TOW: fuente de datos de uso (resultado del spike, Fase 0)

Fecha: 2026-12-01. Investigación solo con fuentes públicas; sin credenciales ni peticiones autenticadas.
Leyenda: **[V]** verificado en fuente (URL) · **[C]** reportado solo por la comunidad (issues, crates) · **[I]** inferencia mía.

## 1. Resumen ejecutivo

- **Fuente recomendada: `rate_limits` del JSON de la *status line* de Claude Code (opción 1b).** Es la única vía con % de sesión (5 h), % semanal y reinicios que está **documentada oficialmente** y no obliga a TOW a tocar ningún token. Limitación: solo se actualiza mientras hay una sesión de Claude Code en uso.
- **Respaldo (solo con tu visto bueno): `GET https://api.anthropic.com/api/oauth/usage`** (opción 1a). **NO está documentado oficialmente**, es frágil, tiene rate limit agresivo y choca con la política de credenciales de Claude Code si TOW lo distribuye.
- Opciones 2 y 4 (endpoint interno de claude.ai / scraping): **descartadas** por ToS.
- Opción 3 (JSONL local): sirve para tokens consumidos, **no** para el % real ni los reinicios.
- API oficial Admin / Usage & Cost: **no aplica** a Pro/Max individuales.

## 2. Tabla comparativa

| Opción | % sesión | % semana | Resets | Documentada oficialmente | Fragilidad | Encaje con ToS (app publicada) |
|---|---|---|---|---|---|---|
| **1b. Status line `rate_limits`** | Sí | Sí | Sí (epoch s) | **Sí** [V] | Baja-media: depende de que haya sesión activa y de que el usuario instale el hook | **Bueno**: TOW no ve ni guarda credenciales; lee un fichero local que escribe Claude Code |
| 1a. `/api/oauth/usage` con token OAuth | Sí | Sí (+ por modelo, extra_usage) | Sí | **No** | Alta: beta header, esquema cambiante, 429 agresivo, `five_hour` puede ser `null` | **Riesgoso**: TOW usaría la credencial de suscripción fuera de Claude Code |
| 1c. Cabeceras `anthropic-ratelimit-unified-*` | Sí | Sí | Sí | **No** | Alta: exige hacer una petición de inferencia real (consume cuota) con el token OAuth | **Riesgoso**: igual que 1a, y peor (enruta tráfico del modelo con credencial de plan) |
| 2. claude.ai `/api/organizations/{org}/usage` + cookie | Sí [I] | Sí [I] | Sí [I] | No | Alta, protegido por Cloudflare | **Prohibido** en la práctica: cookie de sesión, acceso automatizado |
| 3. JSONL local `~/.claude/projects/**/*.jsonl` (ccusage) | Solo estimación de tokens | Solo estimación | No real (se infiere la ventana) | Formato no documentado como API | Media; el % depende de límites de plan que Anthropic no publica | **Bueno** (lectura local de ficheros propios), pero no cubre el contrato |
| 4. Scraping de la página Usage | Sí [I] | Sí [I] | Sí [I] | No | Muy alta | **Prohibido** (cláusulas de scraping/automatización) |
| API oficial Admin / Usage & Cost | No | No | No | Sí | n/a | n/a: solo organizaciones de Console |

## 3. Fuente recomendada y respaldo

### Recomendada: status line (`rate_limits`)

Justificación:
1. Documentada por Anthropic [V]: <https://code.claude.com/docs/en/statusline> (tabla "Available data" y bloque de JSON de ejemplo).
2. TOW no maneja credenciales: Claude Code ejecuta un comando del usuario y le pasa el JSON por stdin; ese comando (un script de 3 líneas que entrega TOW) vuelca el JSON a un fichero, p. ej. `%LOCALAPPDATA%\TOW\usage.json`, y TOW lo vigila con un file watcher.
3. Cero llamadas de red, cero rate limit propio, cero riesgo de romper el login de Claude Code.

Limitaciones [V, misma página]:
- `rate_limits` "aparece solo para suscriptores Pro, Max y Ultra de claude.ai" y "solo después de la primera respuesta de API de la sesión".
- Cada ventana puede faltar de forma independiente, y Claude Code **elimina una ventana cuando pasa su `resets_at`**.
- Solo se refresca con actividad de Claude Code (o `refreshInterval` en el comando, pero eso solo re-ejecuta el script con los últimos datos conocidos [I]). Si no hay sesión abierta, el dato envejece: `stale = true`.
- Requiere una versión reciente de Claude Code (la doc cita versiones mínimas para otros campos; confirmar la mínima para `rate_limits` [I]).

### Respaldo: `/api/oauth/usage` (solo si lo apruebas)

Se activaría únicamente como modo opcional y desactivado por defecto ("avanzado/experimental"), para cuando no hay sesión de Claude Code activa. Ver riesgos en la sección 7.

## 4. Formato real de petición y respuesta

### 4.1 Status line (documentado) [V]

Fuente: <https://code.claude.com/docs/en/statusline>. Claude Code envía por stdin al comando configurado en `statusLine` en `settings.json`:

```json
{
  "rate_limits": {
    "five_hour": { "used_percentage": 23.5, "resets_at": 1738425600 },
    "seven_day": { "used_percentage": 41.2, "resets_at": 1738857600 }
  }
}
```

- `used_percentage`: 0 a 100 (ya en porcentaje, no fracción). `resets_at`: **epoch en segundos (UTC)**.
- Puede incluir también `spend_limit` (solo tras un Claude apps gateway); TOW lo ignora.

Configuración propuesta en `~/.claude/settings.json` (a confirmar con el usuario; TOW **no** debe editar este fichero sin consentimiento):

```json
{ "statusLine": { "type": "command", "command": "powershell -NoProfile -File \"%LOCALAPPDATA%\\TOW\\capture.ps1\"" } }
```

`capture.ps1` escribe stdin en `usage.json` (escritura atómica: temp + rename) y devuelve una línea corta para la barra. Si el usuario ya tiene una status line propia, hay que encadenarla [I].

Mapeo a `UsageSnapshot`:

| UsageSnapshot | Origen | Conversión |
|---|---|---|
| `session.usedPct` | `rate_limits.five_hour.used_percentage` | clamp 0-100 |
| `session.resetsAt` | `rate_limits.five_hour.resets_at` | `new Date(s*1000).toISOString()` |
| `week.usedPct` | `rate_limits.seven_day.used_percentage` | clamp 0-100 |
| `week.resetsAt` | `rate_limits.seven_day.resets_at` | idem |
| `fetchedAt` | mtime del fichero `usage.json` | ISO 8601 |
| `stale` | `ahora - fetchedAt > umbral` **o** ventana ausente **o** `resetsAt` ya pasado | umbral sugerido 10 min [I] |

Si una ventana falta, el contrato `UsageSnapshot` (no nulo) no basta: proponer `usedPct = 0` + `stale = true`, o ampliar el contrato a `session?`/`week?` [I; decisión del usuario].

### 4.2 `GET /api/oauth/usage` (NO documentado) [C]

Fuentes comunitarias (no oficiales): crates en docs.rs (`cship`, `claude-usage`, `ai-usagebar`, `clauth`; resumen obtenido vía búsqueda web, docs.rs no era accesible desde este entorno), e issue <https://github.com/anthropics/claude-code/issues/31637>.

Petición [C, confirmada en el issue #31637]:

```
GET https://api.anthropic.com/api/oauth/usage
Authorization: Bearer <accessToken OAuth de la suscripción>
anthropic-beta: oauth-2025-04-20
```

Respuesta (forma reportada por los crates, **no hay ejemplo oficial ni capturado por mí**):

```json
{
  "five_hour":  { "utilization": 23.5, "resets_at": "2026-12-01T15:00:00Z" },
  "seven_day":  { "utilization": 41.2, "resets_at": "2026-12-05T09:00:00Z" },
  "seven_day_sonnet": { "utilization": 10.0, "resets_at": "..." },
  "extra_usage": { "...": "..." }
}
```

Discrepancias comunitarias que **hay que validar con una cuenta real antes de implementar** [C]:
- `utilization` se reporta como 0-100 (un crate lo advierte expresamente), pero otras fuentes de cabeceras usan 0-1.
- `resets_at`: la mayoría ISO 8601, un reporte dice Unix timestamp; puede ser `null`.
- `five_hour` o `seven_day` pueden venir `null` (reportado en TauCetiProject/TauCetiWorker#429).
- Un reporte afirma que el token de `claude setup-token` recibe 403 [C].
- Error 429 reportado: `{"error":{"message":"Rate limited. Please try again later.","type":"rate_limit_error"}}`, sin `Retry-After` fiable [C, #31637].

Mapeo (provisional [I]): `session.usedPct = five_hour.utilization`, `session.resetsAt = five_hour.resets_at` (normalizar a ISO si es epoch), `week.* = seven_day.*`, `fetchedAt = now()`, `stale = false` si 200, `true` si se sirve caché tras error.

Prueba sin autenticar (esta sesión): `curl` a esa URL con solo la cabecera beta devolvió **HTTP 429**, `content-type: application/json`, `retry-after: 3600`, `server: cloudflare`. Es inconclusivo: puede ser el límite de la IP del proxy de salida del sandbox y no el comportamiento normal ante una petición sin token. Solo confirma que el host responde detrás de Cloudflare.

### 4.3 Cabeceras `anthropic-ratelimit-unified-*` [C]

Reportadas en issues de Claude Code (<https://github.com/anthropics/claude-code/issues/12829>, <https://github.com/anthropics/claude-code/issues/55333>): `anthropic-ratelimit-unified-5h-utilization`, `...-7d-utilization` (fracción 0.0-1.0+), `...-5h-reset` / `...-7d-reset` (epoch s), `...-representative-claim`. Llegan en respuestas de inferencia con credencial de suscripción. Claude Code las usa internamente y **no** las expone a hooks (issue #55333, abierto como petición de mejora), que es justo lo que cubre `rate_limits` de la status line. Obtenerlas por cuenta propia exige enviar mensajes al modelo con el token del plan: descartado.

## 5. Autenticación en Windows 11

### Con la fuente recomendada
TOW **no necesita token**. Solo lee `%LOCALAPPDATA%\TOW\usage.json`. Nada que guardar en Credential Manager.

### Con el respaldo (solo si se aprueba)
- Dónde está el token [V]: Claude Code en Windows guarda las credenciales en `%USERPROFILE%\.claude\.credentials.json` (hereda ACL del perfil), o bajo `CLAUDE_CONFIG_DIR` si está definido. Fuente: <https://code.claude.com/docs/en/authentication#credential-management>. Estructura interna (`claudeAiOauth.accessToken`, `refreshToken`, `expiresAt`) [C], sin confirmar oficialmente.
- Renovación: Claude Code renueva él mismo el token. El host/endpoint de refresh que usan proyectos terceros varía (`console.anthropic.com`, `platform.claude.com`) [C]; hay reportes de que los refresh tokens rotan y son de un solo uso [C, <https://github.com/anthropics/claude-code/issues/54443>]. **TOW no debe refrescar el token**: podría invalidar el login de Claude Code del usuario. Política: releer el fichero en cada sondeo; si el token está caducado, mostrar "abre Claude Code para renovar sesión" (estado F9).
- Credential Manager: la política de Claude Code dice que los desarrolladores "no pueden recopilar, almacenar ni intermediar credenciales o tokens de sesión de Claude.ai" [V, <https://code.claude.com/docs/en/legal-and-compliance>]. Por tanto, **lo más defendible es no copiar el token**: leerlo del fichero de Claude Code en memoria, usarlo y descartarlo. Si el usuario insiste en cachearlo, guardar solo en Windows Credential Manager (API `CredWrite`/`CredRead` vía crate `keyring` de Rust, con `CRED_PERSIST_LOCAL_MACHINE`, cifrado con DPAPI ligado al usuario), nunca en JSON/ajustes/logs, y con `zeroize` en memoria. Esto es una decisión de diseño [I]; no resuelve el problema de ToS, solo el de higiene.

## 6. Cobertura de la API oficial (Admin / Usage & Cost)

Confirmado [V] en <https://platform.claude.com/docs/en/api/usage-cost-api>: "an individual Claude Console account can't create an Admin API key" y "The Admin API isn't available to organizations on the claude.ai Team plan". Los endpoints `/v1/organizations/usage_report/messages` y `/v1/organizations/cost_report` requieren clave Admin (`sk-ant-admin...`) de una organización de Console, y miden uso de API facturado por tokens, **no** los límites de sesión/semana de una suscripción Pro/Max. Existe además la Usage and Cost Analytics API (<https://platform.claude.com/docs/en/manage-claude/usage-cost-analytics-api>) y la Claude Code Analytics API, también para organizaciones. **Conclusión: no aplica a Pro/Max individuales.** Sondeo máximo documentado: 1 por minuto.

## 7. Riesgos, frecuencia de sondeo y términos de uso

### Riesgos técnicos
| Riesgo | Fuente recomendada | Respaldo oauth/usage |
|---|---|---|
| Dato obsoleto sin sesión de Claude Code | Alto (inherente) | Bajo |
| Cambio de esquema sin aviso | Bajo (documentado) | **Alto** (no documentado, header beta) |
| Rate limit 429 | No aplica | **Alto**: reportes de 429 persistentes incluso a 10 min; sin Retry-After fiable [C, #31637] |
| Rotura del login de Claude Code | No | Medio si TOW refrescara el token |
| Ventana `five_hour` ausente/nula | Posible | Posible [C] |

### Frecuencia de sondeo recomendada
- Fuente recomendada: no hay sondeo de red; el file watcher reacciona a cambios de `usage.json`. Temporizador local de 30-60 s solo para repintar la cuenta atrás y marcar `stale`. El default de 60 s del F2 es válido para esto.
- Respaldo: **no más de 1 petición cada 5 min** (mínimo), con backoff exponencial hasta 30 min ante 429, caché del último valor bueno (`stale = true`) y sin reintentos en paralelo. Aun así puede dar 429 [C].

### Términos de uso (app publicada)

**Estado documental: la opción 1a/1c/2/4 NO está documentada oficialmente. La status line SÍ.**

Cláusulas relevantes (Consumer Terms of Service, vigentes desde 8-oct-2025, <https://www.anthropic.com/legal/consumer-terms>, citas literales obtenidas de la página):
- Sección 3, punto 7 (uso prohibido): "to access the Services through automated or non-human means, whether through a bot, script, or otherwise" (con la excepción, en el texto completo, de acceso mediante API key de Anthropic o cuando Anthropic lo permita explícitamente [C: citado así por búsqueda, verificar la redacción exacta de la excepción]). Afecta a opciones 2 y 4 y, por interpretación, a 1a.
- Sección 3, punto 4: "To crawl, scrape, or otherwise harvest data or information from our Services other than as permitted under these Terms." Afecta a la opción 4.
- Sección 2: "You may not share your Account login information, Anthropic API key, or Account credentials with anyone else." Afecta a pedir al usuario cookies/tokens para una app de terceros.
- Sección 3, punto 3 y párrafo final: prohibido hacer ingeniería inversa y "bypassing any of our systems or protective measures". Riesgo para opciones 2 y 4.
- Los Consumer Terms no mencionan OAuth ni Claude Code [V], así que lo específico está en la doc de Claude Code.

Claude Code, "Legal and compliance" → "Authentication and credential use" (<https://code.claude.com/docs/en/legal-and-compliance>) [V]:
- "OAuth authentication is intended exclusively for purchasers of Claude Free, Pro, Max, Ultra, Team, and Enterprise subscription plans and is designed to support ordinary use of Claude Code and other native Anthropic applications."
- "Anthropic does not permit third-party developers to offer Claude.ai login into their own applications, or to route requests through Free, Pro, Max, or Ultra plan credentials on behalf of their users. Moreover, developers may not collect, store, or intermediate Claude.ai credentials or session tokens."
- "Anthropic reserves the right to take measures to enforce these restrictions and may do so without prior notice."
- Prensa especializada (The Register, 20-feb-2026) informa de que Anthropic reforzó la prohibición de "harnesses" de terceros con credenciales de suscripción y que OpenCode retiró soporte tras requerimientos legales [C: no pude abrir el artículo, <https://www.theregister.com/2026/02/20/anthropic_clarifies_ban_third_party_claude_access>].

Valoración [I, no es asesoría legal]:
- **Status line: riesgo bajo.** TOW no accede a los Servicios de Anthropic, no recibe credenciales y solo lee un fichero producido por el propio binario oficial de Claude Code, usando una función documentada. Nota: la documentación de la status line es sobre su uso personal; que una app de terceros la consuma no está contemplado ni prohibido expresamente.
- **oauth/usage: riesgo alto para una app publicada.** Una app que lee el token de Claude Code y llama a un endpoint no documentado encaja en "route requests through plan credentials" / "collect, store, or intermediate credentials". Aunque sea solo lectura y local, **publicarla** invita a la aplicación de esas cláusulas (suspensión de cuentas de usuarios, requerimientos al repo). Si se mantiene, debe ir como opt-in con aviso explícito, sin el token en el instalador ni en telemetría.
- **Opciones 2 y 4: no usar.** Cookies de sesión y scraping chocan directamente con las secciones 2 y 3.
- Marca: no usar "Claude" ni logos de Anthropic en el nombre ni el icono ("TokenUsageWidget" es correcto); añadir aviso de "no afiliado con Anthropic" (<https://code.claude.com/docs/en/legal-and-compliance>, apartado de nombre y logo).

## 8. Plan de verificación pendiente (requiere cuenta real, no hecho aquí)

1. Capturar un `usage.json` real de la status line en Windows 11 y confirmar la versión mínima de Claude Code y el comportamiento tras reinicio de ventana.
2. (Solo si se aprueba el respaldo) una petición a `/api/oauth/usage` con tu propia cuenta para fijar unidades (`utilization` 0-100 vs 0-1), tipo de `resets_at` y campos nulos.
3. Releer los Consumer Terms y la página legal de Claude Code justo antes de publicar (cambian; el texto se actualizó en 2025 y 2026).

## 9. Preguntas para el usuario

1. ¿Aceptas la **status line** como fuente principal, sabiendo que el widget solo se refresca mientras uses Claude Code (y mostrará "dato antiguo" si no)?
2. ¿Te parece bien que TOW instale/encadene el comando `statusLine` en `~/.claude/settings.json`, o prefieres que solo documente cómo hacerlo manualmente?
3. ¿Quieres **incluir el respaldo `/api/oauth/usage`** (no documentado, riesgo de ToS al publicar), o prefieres excluirlo del producto publicado y dejarlo solo en una rama/uso personal?
4. Si se incluye, ¿lo dejamos desactivado por defecto con aviso explícito, y sin copiar nunca el token fuera de `.credentials.json`?
5. ¿Ampliamos `UsageSnapshot` para permitir ventanas ausentes (`session?`/`week?`) en vez de forzar un 0 + `stale`?
6. ¿Quieres añadir un modo de estimación local (JSONL, opción 3) como indicador secundario (tokens de la ventana), claramente etiquetado como estimación?
7. ¿Tienes un plan Pro o Max, y ¿puedes ejecutar el paso de verificación 1 (y 2 si procede) con tu cuenta?

## 10. Decisiones del usuario (2026-12-01)

- **Fuente única: status line de Claude Code (`rate_limits`).** Aceptado que solo se refresca con actividad de Claude Code; el widget lo indica con estado `stale`.
- **Respaldo `/api/oauth/usage`: excluido** del producto. TOW no lee, copia ni usa tokens de Claude.
- **Instalación de la status line: TOW la configura con permiso explícito** (botón en ajustes, con confirmación), encadenando la status line previa del usuario si existe, con copia de seguridad y opción de deshacer.
- Consecuencia para F1: no hay login ni credenciales que guardar. Credential Manager no se usa. El estado "sesión caducada" de F9 pasa a ser "status line no instalada".
- Las ventanas ausentes se modelan como `null` en `UsageSnapshot` (ver `docs/contracts.md`). No se usa la estimación por JSONL en v1.
- Se captura **solo** `rate_limits` del JSON de stdin: cwd, ids de sesión y rutas de transcript no se guardan en disco.
