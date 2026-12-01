import { markStale, recompute } from '../provider/statusline.js';
import { formatReset } from './time.js';

const TICK_MS = 30 * 1000;
const MAX_BACKOFF_MS = 10 * 60 * 1000;
const NOTIFIED_KEY = 'tow.notified.v1';
const MAX_NOTIFIED = 20;

function defaultStorage() {
  try { return globalThis.localStorage ?? null; } catch { return null; }
}

export function createScheduler({
  provider, getPrefs, onSnapshot, notify,
  now = Date.now, setTimer = setTimeout, clearTimer = clearTimeout, storage,
} = {}) {
  const store = storage === undefined ? defaultStorage() : storage;
  let last = null;
  let running = false;
  let pollTimer = null;
  let tickTimer = null;
  let inFlight = null;
  let failures = 0;
  let notified = null;

  function loadNotified() {
    if (notified) return notified;
    notified = [];
    try {
      const v = JSON.parse(store?.getItem(NOTIFIED_KEY) ?? '[]');
      if (Array.isArray(v)) notified = v.filter((x) => typeof x === 'string').slice(-MAX_NOTIFIED);
    } catch { /* ignorar */ }
    return notified;
  }
  function saveNotified() {
    try { store?.setItem(NOTIFIED_KEY, JSON.stringify(notified)); } catch { /* ignorar */ }
  }

  function checkThreshold(snap) {
    if (!snap || !notify) return;
    const prefs = getPrefs();
    const th = prefs.notifyThreshold;
    if (!(th > 0)) return;
    for (const [kind, label] of [['session', 'Sesión'], ['week', 'Semana']]) {
      const w = snap[kind];
      if (!w || !w.resetsAt || !(w.usedPct >= th)) continue;
      const key = `${kind}|${w.resetsAt}`;
      const list = loadNotified();
      if (list.includes(key)) continue;
      list.push(key);
      if (list.length > MAX_NOTIFIED) list.splice(0, list.length - MAX_NOTIFIED);
      saveNotified();
      try {
        const p = notify({
          title: `${label} al ${Math.round(w.usedPct)} %`,
          body: `Se reinicia: ${formatReset(w.resetsAt, prefs.clock, now())}`,
        });
        if (p && typeof p.catch === 'function') p.catch(() => {});
      } catch { /* ignorar */ }
    }
  }

  function emit(snap) {
    last = snap;
    checkThreshold(snap);
    onSnapshot?.(snap);
  }

  function pollDelay() {
    const base = Math.max(1, Number(getPrefs().pollSec) || 60) * 1000;
    return Math.min(MAX_BACKOFF_MS, base * 2 ** failures);
  }

  function schedulePoll() {
    if (pollTimer !== null) clearTimer(pollTimer);
    pollTimer = null;
    if (!running) return;
    pollTimer = setTimer(() => { pollTimer = null; refresh(); }, pollDelay());
  }

  function scheduleTick() {
    if (tickTimer !== null) clearTimer(tickTimer);
    tickTimer = null;
    if (!running) return;
    tickTimer = setTimer(() => {
      tickTimer = null;
      if (last) {
        const next = recompute(last, now());
        if (next !== last) emit(next);
      }
      scheduleTick();
    }, TICK_MS);
  }

  function refresh() {
    if (inFlight) return inFlight;
    inFlight = (async () => {
      try {
        const snap = await provider.fetch();
        failures = 0;
        emit(snap);
      } catch {
        failures += 1;
        if (last) {
          const s = markStale(last);
          if (s !== last) emit(s);
        }
      } finally {
        inFlight = null;
        schedulePoll();
      }
    })();
    return inFlight;
  }

  return {
    start() {
      if (running) return;
      running = true;
      scheduleTick();
      refresh();
    },
    stop() {
      running = false;
      if (pollTimer !== null) clearTimer(pollTimer);
      if (tickTimer !== null) clearTimer(tickTimer);
      pollTimer = tickTimer = null;
    },
    refresh,
    last: () => last,
  };
}
