# TokenUsageWidget (TOW)

Widget minimalista que muestra el uso del plan de Claude (sesión actual y semana) y la hora de cada reinicio.

---

## 1. Objetivo

Conectarse a la cuenta de Claude del usuario y mostrar, de un vistazo y sin ruido:

- Uso de la **sesión actual** (ventana de 5 h) en %.
- Uso **semanal** en %.
- **Hora exacta de reinicio** de ambos contadores.

Prioridades: estética minimalista, bajo consumo de recursos, bajo consumo de tokens durante el desarrollo.

## 2. Requisitos funcionales

| ID | Requisito |
|----|-----------|
| F1 | Conexión con la cuenta de Claude **a través de Claude Code** (status line oficial): TOW no pide ni guarda credenciales. |
| F2 | Lectura periódica del uso de sesión y semanal (polling configurable, por defecto 60 s). |
| F3 | Dos modos de visualización: **dos barras** (horizontal/vertical) o **anillo concéntrico** (semanal exterior, sesión interior, superpuestos). |
| F4 | Modo **claro** y **oscuro** (con opción "seguir sistema"). |
| F5 | Colores configurables por separado para barra/anillo **Sesión** y **Semanal**. |
| F6 | Mostrar hora de reinicio de sesión y de semana (hora local, formato 24 h/12 h configurable) y cuenta atrás opcional. |
| F7 | Widget siempre visible opcional (always-on-top), arrastrable, con posición recordada. |
| F8 | Persistencia local de preferencias (modo, colores, intervalo, posición). |
| F9 | Estados claros: cargando, sin conexión, sesión caducada (reautenticar), límite alcanzado. |

## 3. Requisitos no funcionales

- **Minimalismo**: sin bordes ni sombras innecesarias, una sola tipografía, máximo 2 colores de acento.
- **Ligero**: < 100 MB RAM en reposo, CPU ~0 % entre sondeos.
- **Privacidad**: TOW no usa red, login ni tokens. Lee solo los % de uso que Claude Code le pasa por su status line oficial (ver `docs/data-source.md` §10); nada sale del equipo.
- **Accesibilidad**: contraste AA en ambos temas; no depender solo del color (mostrar % numérico).
- **Robustez**: si falla la fuente de datos, mostrar el último valor con indicador "desactualizado".

## 4. ⚠️ Riesgo principal: la fuente de datos

No tengo constancia de una **API pública y documentada** que devuelva el uso de los límites del plan (sesión de 5 h y semanal). Antes de construir nada hay que hacer un **spike** (Fase 0) para decidir la fuente. Opciones a validar, de más a menos recomendable:

1. **Endpoint de uso usado por Claude Code** (OAuth de la cuenta). Estable en la práctica, pero no documentado oficialmente → verificar existencia, cabeceras y formato de respuesta.
2. **Endpoint interno de claude.ai** (el mismo que alimenta la página *Settings → Usage*), usando sesión del navegador. Frágil: puede cambiar sin aviso y su uso puede ir contra los términos.
3. **Estimación local** leyendo los logs de Claude Code (`~/.claude/projects/**/*.jsonl`, estilo `ccusage`). No requiere red, pero solo cubre el uso de Claude Code, no el de claude.ai ni la app, y no conoce el límite real del plan.
4. **Scraping de la página de Usage** con navegador headless. Último recurso.

**Decisión de diseño**: la capa de datos va detrás de una interfaz `UsageProvider` para poder cambiar de fuente sin tocar la UI.

```ts
interface UsageSnapshot {
  session: { usedPct: number; resetsAt: string }  // ISO 8601
  week:    { usedPct: number; resetsAt: string }
  fetchedAt: string
  stale: boolean
}
interface UsageProvider { fetch(): Promise<UsageSnapshot> }
```

## 5. Arquitectura propuesta

- **Shell**: Tauri (binario pequeño, bajo consumo). Alternativa: Electron si se prioriza velocidad de desarrollo sobre peso.
- **UI**: HTML/CSS/JS con SVG para barras y anillo (sin librerías de gráficos; son 2 formas geométricas).
- **Núcleo**: módulo `provider/` (fuentes de datos), `store/` (preferencias y credenciales), `scheduler/` (polling con backoff).
- **Temas**: variables CSS (`--bg`, `--fg`, `--session`, `--week`) conmutadas por `data-theme`.

```
tow/
├─ src/
│  ├─ ui/            # widget, ajustes, temas
│  ├─ provider/      # UsageProvider + implementaciones
│  ├─ store/         # preferencias + almacén seguro
│  └─ scheduler/     # polling, backoff, estado "stale"
├─ src-tauri/        # shell nativo, ventana always-on-top
├─ docs/
└─ TOW.md
```

## 6. Diseño visual

- Tarjeta compacta (~220×90 px en modo barras, ~120×120 px en anillo).
- **Barras**: fila "Sesión" y fila "Semana", cada una con barra fina (4–6 px), % a la derecha y hora de reinicio en gris tenue debajo.
- **Anillo**: dos arcos concéntricos; semanal exterior, sesión interior; % de sesión en el centro; reinicios en tooltip/hover o línea inferior.
- **Claro / Oscuro**: fondo `#FFFFFF` / `#111111`, texto `#111111` / `#EDEDED`, secundarios al 50 % de opacidad.
- **Colores por defecto** (editables): Sesión `#D97757`, Semanal `#6B8AFD`. Selector de color nativo + hex.
- Aviso visual suave al superar 80 % y 95 % (la barra pulsa una vez, sin parpadeo continuo).

## 7. Plan multiagente y asignación de modelos

Objetivo: **consumir pocos tokens** usando el modelo más barato que resuelva bien cada tarea. Un agente orquestador mínimo reparte trabajo; cada subagente recibe solo el contexto que necesita (este `.md` + los ficheros de su módulo, no el repositorio entero).

| # | Agente | Tarea | Modelo | Justificación |
|---|--------|-------|--------|---------------|
| 0 | **Orquestador** | Lee este `.md`, crea el plan de tareas, integra resultados | Sonnet 5.5 | Coordinación barata, sin código pesado |
| 1 | **Spike-Datos** | Investigar y validar la fuente de datos (sección 4), documentar el formato real de respuesta | Sonnet 5.5 | Investigación + pruebas con red; si hay ambigüedad seria, escalar a Opus 5.5 |
| 2 | **Scaffold** | Crear proyecto Tauri, estructura de carpetas, config, scripts | Haiku 5.5 | Boilerplate repetitivo |
| 3 | **UI-Barras/Anillo** | Componentes SVG, animaciones, estados | Sonnet 5.5 | Código con criterio visual |
| 4 | **Temas y colores** | Variables CSS, claro/oscuro, selector de colores, persistencia | Haiku 5.5 | Tarea acotada y mecánica |
| 5 | **Provider + Scheduler** | Implementar `UsageProvider`, polling, backoff, estado `stale` | Sonnet 5.5 | Lógica de red y errores |
| 6 | **Auth y almacén seguro** | Login, guardado de credenciales en keychain, renovación | **Opus 5.5** | Es la parte sensible; vale la pena el modelo mayor |
| 7 | **Tests** | Tests unitarios del provider, parsing de resets, zonas horarias | Haiku 5.5 | Generación de tests a partir de interfaces |
| 8 | **Revisión final** | Revisar seguridad, privacidad y consistencia (un solo pase) | Opus 5.5 | Una sola pasada de alto valor |
| 9 | **Docs/README** | README, capturas, guía de instalación | Haiku 5.5 | Texto simple |

### Reglas para ahorrar tokens

1. **Un contexto por agente**: pasar rutas de ficheros concretas, nunca "mira todo el repo".
2. **Contratos primero**: el orquestador fija las interfaces (`UsageSnapshot`, `UsageProvider`, variables CSS) antes de lanzar agentes en paralelo, para evitar retrabajo.
3. **Paralelizar solo lo independiente**: 2+3+4 en paralelo tras el scaffold; 5 y 6 después del spike.
4. **Salidas cortas**: pedir a cada agente un resumen de ≤ 10 líneas + lista de ficheros tocados.
5. **Escalar bajo demanda**: empezar siempre con el modelo más pequeño de la tabla; subir de nivel solo si falla un criterio de aceptación.
6. **Sin relecturas**: el orquestador no vuelve a leer ficheros que un agente ya resumió, salvo fallo.

## 8. Fases y criterios de aceptación

**Fase 0 – Spike (agente 1)**
- ✅ Se identifica una fuente que devuelve % de sesión, % semanal y ambas horas de reinicio.
- ✅ Se documenta el formato real en `docs/data-source.md`, con riesgos y límites de uso.
- ⛔ Si ninguna fuente es viable, parar y replantear (p. ej. modo estimación local).

**Fase 1 – Esqueleto (2, 4)**
- ✅ Ventana vacía con tema claro/oscuro conmutable.

**Fase 2 – Datos (5, 6)**
- ✅ `UsageProvider` devuelve `UsageSnapshot` real; credenciales en almacén seguro.
- ✅ Manejo de errores y estado `stale`.

**Fase 3 – UI (3, 4)**
- ✅ Modo barras y modo anillo con los mismos datos.
- ✅ Colores de Sesión y Semana editables y persistentes.
- ✅ Horas de reinicio visibles y correctas en hora local.

**Fase 4 – Calidad (7, 8, 9)**
- ✅ Tests en verde, revisión de seguridad sin hallazgos críticos, README listo.

## 9. Preguntas abiertas (resueltas)

| Pregunta | Respuesta |
|----------|-----------|
| Sistema operativo objetivo | **Windows 11** (único objetivo en v1). Almacén seguro: Windows Credential Manager. |
| ¿Widget o bandeja? | **Widget flotante + icono en la bandeja** (mostrar/ocultar, ajustes, salir). |
| Notificación por umbral | **Sí**, notificación nativa de Windows con umbral configurable (90 % por defecto), una vez por ventana de reinicio. |
| ¿Uso personal o publicado? | **Se publicará** → revisar términos de uso antes de depender de endpoints no documentados (ver `docs/data-source.md`). |

## 10. Fuera de alcance (v1)

Histórico de uso, gráficas por día, múltiples cuentas, versión móvil.
