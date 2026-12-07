// Funciones puras (sin APIs de Zepp). Mismo mapeo que src/provider/statusline.js.
// Se importa tanto desde el reloj como desde los tests de Node.

export const STALE_MS = 10 * 60 * 1000;

const isNum = (v) => typeof v === 'number' && Number.isFinite(v);
const clamp = (n) => Math.min(100, Math.max(0, n));

function parseWindow(w) {
  if (w === undefined || w === null) return undefined;
  if (typeof w !== 'object' || Array.isArray(w)) return false;
  if (!isNum(w.used_percentage)) return false;
  if (w.resets_at !== undefined && w.resets_at !== null && !isNum(w.resets_at)) return false;
  return { used_percentage: w.used_percentage, resets_at: w.resets_at == null ? null : w.resets_at };
}

function mapWindow(w, now) {
  if (!w) return null;
  if (w.resets_at !== null && w.resets_at * 1000 <= now) return { usedPct: 0, resetsAt: null };
  return {
    usedPct: clamp(w.used_percentage),
    resetsAt: w.resets_at === null ? null : new Date(w.resets_at * 1000).toISOString(),
  };
}

/**
 * usage.json (objeto o string) -> UsageSnapshot, o null si no es válido.
 * @param {object|string|null} raw
 * @param {number} [now] epoch ms
 */
export function toSnapshot(raw, now = Date.now()) {
  let o = raw;
  if (typeof o === 'string') {
    try { o = JSON.parse(o); } catch (e) { return null; }
  }
  if (!o || typeof o !== 'object' || Array.isArray(o)) return null;
  if (o.v !== 1 || !isNum(o.captured_at)) return null;
  const rl = o.rate_limits;
  const wins = {};
  if (rl !== undefined && rl !== null) {
    if (typeof rl !== 'object' || Array.isArray(rl)) return null;
    for (const k of ['five_hour', 'seven_day']) {
      const w = parseWindow(rl[k]);
      if (w === false) return null;
      if (w) wins[k] = w;
    }
  }
  const stale = now - o.captured_at * 1000 > STALE_MS;
  return {
    session: mapWindow(wins.five_hour, now),
    week: mapWindow(wins.seven_day, now),
    fetchedAt: new Date(o.captured_at * 1000).toISOString(),
    stale,
    state: stale ? 'stale' : 'ok',
  };
}

function recomputeWindow(w, now) {
  if (w && w.resetsAt && Date.parse(w.resetsAt) <= now) return { usedPct: 0, resetsAt: null };
  return w;
}

/** Recalcula un snapshot guardado sin red: ventanas reiniciadas y paso a stale. */
export function recompute(snapshot, now = Date.now()) {
  if (!snapshot || (snapshot.state !== 'ok' && snapshot.state !== 'stale')) return snapshot;
  const session = recomputeWindow(snapshot.session, now);
  const week = recomputeWindow(snapshot.week, now);
  let stale = snapshot.stale;
  if (!stale && snapshot.fetchedAt && now - Date.parse(snapshot.fetchedAt) > STALE_MS) stale = true;
  return { ...snapshot, session, week, stale, state: stale ? 'stale' : snapshot.state };
}

const DAYS = ['dom', 'lun', 'mar', 'mié', 'jue', 'vie', 'sáb'];
const pad2 = (n) => (n < 10 ? '0' + n : String(n));

/**
 * Hora de reinicio en 24 h; antepone el día abreviado si no es hoy ("lun 12:36").
 * @param {string|number|null} when ISO, epoch en segundos (<1e12) o en ms
 * @param {number} [now] epoch ms
 */
export function formatReset(when, now = Date.now()) {
  if (when === null || when === undefined || when === '') return '';
  let t;
  if (typeof when === 'number') t = when < 1e12 ? when * 1000 : when;
  else t = Date.parse(when);
  if (!Number.isFinite(t)) return '';
  const d = new Date(t);
  const n = new Date(now);
  const time = pad2(d.getHours()) + ':' + pad2(d.getMinutes());
  const same = d.getFullYear() === n.getFullYear() && d.getMonth() === n.getMonth() && d.getDate() === n.getDate();
  return same ? time : DAYS[d.getDay()] + ' ' + time;
}

/** Ángulo final de un arco que empieza en `start` y recorre `span` grados al 100 %. */
export function arcEnd(pct, start, span) {
  const p = Number.isFinite(pct) ? Math.min(100, Math.max(0, pct)) : 0;
  return start + (span * p) / 100;
}

/**
 * Interpreta la respuesta del side service ({ok,status,data,error}).
 * @returns {{kind:'ok'|'config'|'network'|'auth'|'nodata'|'error', snapshot?:object}}
 */
export function interpretResponse(res, now = Date.now()) {
  if (!res || typeof res !== 'object') return { kind: 'network' };
  if (res.ok) {
    const snapshot = toSnapshot(res.data, now);
    return snapshot ? { kind: 'ok', snapshot } : { kind: 'error' };
  }
  if (res.error === 'config') return { kind: 'config' };
  if (res.status === 401) return { kind: 'auth' };
  if (res.status === 404) return { kind: 'nodata' };
  if (res.status === -1 || res.status === 0) return { kind: 'network' };
  return { kind: 'error' };
}

/** «Actualizado hace 12 min» a partir de `fetchedAt` (vacío si no hay dato). */
export function updatedText(snapshot, now = Date.now()) {
  const t = snapshot && snapshot.fetchedAt ? Date.parse(snapshot.fetchedAt) : NaN;
  if (!Number.isFinite(t)) return '';
  const m = Math.floor((now - t) / 60000);
  if (m < 1) return 'Actualizado ahora';
  if (m < 60) return 'Actualizado hace ' + m + ' min';
  const h = Math.floor(m / 60);
  if (h < 24) return 'Actualizado hace ' + h + ' h';
  return 'Actualizado hace ' + Math.floor(h / 24) + ' d';
}
