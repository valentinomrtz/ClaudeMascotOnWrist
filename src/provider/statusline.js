// Parseo de usage.json y mapeo a UsageSnapshot (§2 y §3 del contrato). Funciones puras.

export const STALE_MS = 10 * 60 * 1000;

const isNum = (v) => typeof v === 'number' && Number.isFinite(v);

function parseWindow(w) {
  if (w === undefined || w === null) return undefined;
  if (typeof w !== 'object' || Array.isArray(w)) return false;
  if (!isNum(w.used_percentage)) return false;
  if (w.resets_at !== undefined && w.resets_at !== null && !isNum(w.resets_at)) return false;
  return { used_percentage: w.used_percentage, resets_at: w.resets_at ?? null };
}

/** @param {string|null} raw @returns {object|null} */
export function parseUsageFile(raw) {
  if (typeof raw !== 'string') return null;
  let o;
  try { o = JSON.parse(raw); } catch { return null; }
  if (!o || typeof o !== 'object' || Array.isArray(o)) return null;
  if (o.v !== 1 || !isNum(o.captured_at)) return null;
  const rl = o.rate_limits;
  const out = { v: 1, captured_at: o.captured_at, rate_limits: {} };
  if (rl !== undefined && rl !== null) {
    if (typeof rl !== 'object' || Array.isArray(rl)) return null;
    for (const k of ['five_hour', 'seven_day']) {
      const w = parseWindow(rl[k]);
      if (w === false) return null;
      if (w) out.rate_limits[k] = w;
    }
  }
  return out;
}

const clamp = (n) => Math.min(100, Math.max(0, n));

function mapWindow(w, now) {
  if (!w) return null;
  if (w.resets_at !== null && w.resets_at * 1000 <= now) return { usedPct: 0, resetsAt: null };
  return {
    usedPct: clamp(w.used_percentage),
    resetsAt: w.resets_at === null ? null : new Date(w.resets_at * 1000).toISOString(),
  };
}

/**
 * @param {object|null} parsed resultado de parseUsageFile
 * @param {{installed: boolean, now?: number}} opts
 */
export function toSnapshot(parsed, { installed, now = Date.now() } = {}) {
  if (!parsed) {
    return {
      session: null, week: null, fetchedAt: null, stale: false,
      state: installed ? 'no-data' : 'not-installed',
    };
  }
  const stale = now - parsed.captured_at * 1000 > STALE_MS;
  return {
    session: mapWindow(parsed.rate_limits.five_hour, now),
    week: mapWindow(parsed.rate_limits.seven_day, now),
    fetchedAt: new Date(parsed.captured_at * 1000).toISOString(),
    stale,
    state: stale ? 'stale' : 'ok',
  };
}

/** Conserva el último valor marcándolo como stale (solo si había datos). */
export function markStale(snapshot) {
  if (!snapshot || (snapshot.state !== 'ok' && snapshot.state !== 'stale')) return snapshot;
  if (snapshot.state === 'stale') return snapshot;
  return { ...snapshot, stale: true, state: 'stale' };
}

function recomputeWindow(w, now) {
  if (w && w.resetsAt && Date.parse(w.resetsAt) <= now) return { usedPct: 0, resetsAt: null };
  return w;
}

/**
 * Recalcula sin I/O: ventanas reiniciadas y paso ok -> stale. Nunca vuelve de stale a ok
 * (eso solo lo hace un fetch). Devuelve el mismo objeto si nada cambió.
 */
export function recompute(snapshot, now = Date.now()) {
  if (!snapshot || (snapshot.state !== 'ok' && snapshot.state !== 'stale')) return snapshot;
  const session = recomputeWindow(snapshot.session, now);
  const week = recomputeWindow(snapshot.week, now);
  let stale = snapshot.stale;
  if (!stale && snapshot.fetchedAt && now - Date.parse(snapshot.fetchedAt) > STALE_MS) stale = true;
  if (session === snapshot.session && week === snapshot.week && stale === snapshot.stale) return snapshot;
  return { ...snapshot, session, week, stale, state: stale ? 'stale' : snapshot.state };
}
