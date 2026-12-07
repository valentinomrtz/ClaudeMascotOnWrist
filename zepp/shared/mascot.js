// Lógica pura de la mascota (contracts.md §10.2). Sin APIs de Zepp: la usan la página, la tarjeta y los tests.
// Cangrejo y mapeo de estados adaptados de crab-buddy (MIT, (c) 2026 pvjbuilds).

export const MIN_HOLD_MS = 5000;
export const IDLE_DOZE_S = 600; // idle (o cualquier estado sin renovar) de más de 10 min -> doze
export const DONE_S = 60;
export const NIGHT_FROM = 0;
export const NIGHT_TO = 5; // [00:00, 05:00)

/** Fotogramas y fps de cada estado: deben coincidir con MOODS de zepp/tools/render-crab.mjs (lo comprueban los tests). */
export const MOOD_FRAMES = {
  doze: { n: 12, fps: 3 },
  night: { n: 12, fps: 2 },
  think: { n: 12, fps: 6 },
  read: { n: 8, fps: 7 },
  type: { n: 8, fps: 10 },
  test: { n: 8, fps: 8 },
  git: { n: 6, fps: 12 },
  web: { n: 8, fps: 8 },
  sub: { n: 8, fps: 8 },
  mcp: { n: 8, fps: 8 },
  run: { n: 8, fps: 12 },
  ask: { n: 8, fps: 8 },
  done: { n: 8, fps: 10 },
};

export const STATUS_TEXT = {
  doze: 'CHILLING',
  night: 'DURMIENDO',
  think: 'PENSANDO',
  read: 'LEYENDO',
  type: 'EDITANDO',
  test: 'TESTS',
  git: 'GIT',
  web: 'BUSCANDO',
  sub: 'AGENTES',
  mcp: 'MCP',
  run: 'EJECUTANDO',
  ask: '¿PERMISO?',
  done: '¡LISTO!',
};

const isStr = (v) => typeof v === 'string';
const MOODS = new Set(['idle', 'think', 'read', 'type', 'test', 'git', 'web', 'sub', 'mcp', 'run', 'ask', 'done']);

/** activity.json del servidor -> objeto normalizado o null. ts en segundos (o ms). */
export function normalizeActivity(raw) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw) || !MOODS.has(raw.mood)) return null;
  const ts = typeof raw.ts === 'number' && Number.isFinite(raw.ts) ? raw.ts : 0;
  return { mood: raw.mood, label: isStr(raw.label) ? raw.label : '', project: isStr(raw.project) ? raw.project : '', ts };
}

const tsMs = (ts) => (ts < 1e12 ? ts * 1000 : ts);

/** Estado que correspondería sin el mínimo de 5 s. */
export function rawMood(activity, pending, now) {
  if ((pending || []).some((e) => e && (e.kind === 'perm' || e.kind === 'ask'))) return 'ask';
  let mood = 'doze';
  if (activity && MOODS.has(activity.mood)) {
    const age = (now - tsMs(activity.ts || 0)) / 1000;
    if (activity.mood === 'idle') mood = 'doze';
    else if (activity.mood === 'done') mood = age > DONE_S ? 'doze' : 'done';
    else mood = age > IDLE_DOZE_S ? 'doze' : activity.mood; // un estado sin renovar en 10 min está abandonado
    // activity.mood 'ask' sin evento pendiente (ya respondido en el PC) no debe quedarse fijo
    if (mood === 'ask') mood = age > 30 ? 'doze' : 'think';
  }
  if (mood === 'doze') {
    const h = new Date(now).getHours();
    if (h >= NIGHT_FROM && h < NIGHT_TO) mood = 'night';
  }
  return mood;
}

/**
 * Estado mostrado, con un mínimo de 5 s en pantalla. `prev` es el resultado anterior ({mood, since}) o null;
 * el estado se inyecta para poder probarlo. Excepción: entrar en `ask` es inmediato (hay una decisión esperando).
 * @returns {{mood:string, since:number}}
 */
export function displayMood(activity, pending, now, prev) {
  const want = rawMood(activity, pending, now);
  if (!prev || !MOOD_FRAMES[prev.mood]) return { mood: want, since: now };
  if (want === prev.mood) return prev;
  if (want !== 'ask' && now - prev.since < MIN_HOLD_MS) return prev;
  return { mood: want, since: now };
}

const trunc = (t, max) => (t.length <= max ? t : t.slice(0, Math.max(0, max - 1)).trimEnd() + '…');

/** Línea bajo el estado: `label · project` (o lo que toque en reposo / pendiente). */
export function subText(mood, activity, pending, max = 30) {
  const ev = (pending || []).filter((e) => e && (e.kind === 'perm' || e.kind === 'ask'))[0];
  if (mood === 'ask' && ev) {
    return trunc([ev.project, ev.kind === 'perm' ? ev.tool : 'Pregunta'].filter(Boolean).join(' · '), max);
  }
  if (mood === 'doze' || mood === 'night') return trunc(activity && activity.project ? activity.project : 'Sin tareas', max);
  if (!activity) return '';
  return trunc([activity.label, activity.project].filter(Boolean).join(' · '), max);
}

/** Datos para pintar: estado en mayúsculas, subtítulo y parámetros del IMG_ANIM. */
export function mascotView(mood, activity, pending) {
  const f = MOOD_FRAMES[mood] || MOOD_FRAMES.doze;
  return { mood, status: STATUS_TEXT[mood] || STATUS_TEXT.doze, sub: subText(mood, activity, pending), frames: f.n, fps: f.fps };
}
