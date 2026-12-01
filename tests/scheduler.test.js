import test from 'node:test';
import assert from 'node:assert/strict';
import { createScheduler } from '../src/scheduler/scheduler.js';

function fakeTimers() {
  let id = 0;
  const timers = new Map();
  return {
    timers,
    setTimer(fn, ms) { id += 1; timers.set(id, { fn, ms }); return id; },
    clearTimer(h) { timers.delete(h); },
    pending: (ms) => [...timers.values()].filter((t) => t.ms === ms),
    delays: () => [...timers.values()].map((t) => t.ms),
    fireByMs(ms) {
      for (const [h, t] of [...timers]) if (t.ms === ms) { timers.delete(h); t.fn(); }
    },
  };
}
const flush = () => new Promise((r) => setImmediate(r));
const memStorage = (init = {}) => {
  const m = { ...init };
  return { m, getItem: (k) => m[k] ?? null, setItem: (k, v) => { m[k] = v; } };
};
const iso = (s) => new Date(s * 1000).toISOString();
const snap = (over = {}) => ({
  session: { usedPct: 10, resetsAt: iso(1000) }, week: { usedPct: 10, resetsAt: iso(5000) },
  fetchedAt: iso(0), stale: false, state: 'ok', ...over,
});

function setup({ results, prefs = {}, storage = memStorage(), nowFn } = {}) {
  const t = fakeTimers();
  const snaps = []; const notes = [];
  const p = { pollSec: 60, notifyThreshold: 90, clock: '24h', ...prefs };
  let i = 0;
  const provider = {
    calls: 0,
    fetch() {
      this.calls += 1;
      const r = typeof results === 'function' ? results(this.calls) : results[Math.min(i++, results.length - 1)];
      return r instanceof Error ? Promise.reject(r) : Promise.resolve(r);
    },
  };
  const s = createScheduler({
    provider, getPrefs: () => p, onSnapshot: (x) => snaps.push(x), notify: (n) => notes.push(n),
    now: nowFn ?? (() => 0), setTimer: t.setTimer, clearTimer: t.clearTimer, storage,
  });
  return { s, t, snaps, notes, provider, prefs: p, storage };
}

test('start hace fetch y programa el siguiente según pollSec (leído cada ciclo)', async () => {
  const { s, t, snaps, provider, prefs } = setup({ results: [snap()] });
  s.start(); await flush();
  assert.equal(provider.calls, 1);
  assert.equal(snaps.length, 1);
  assert.equal(t.pending(60000).length, 1);
  prefs.pollSec = 45;
  t.fireByMs(60000); await flush();
  assert.equal(provider.calls, 2);
  assert.equal(t.pending(45000).length, 1);
  s.stop();
  assert.equal(t.timers.size, 0);
});

test('error: emite stale con último valor y backoff exponencial con tope y reinicio', async () => {
  const err = new Error('x');
  const { s, t, snaps } = setup({ results: [snap(), err, err, err, err, err, err, err, snap()], prefs: { pollSec: 60 } });
  s.start(); await flush();
  const delays = [];
  for (let k = 0; k < 7; k++) {
    const d = t.delays().filter((x) => x !== 30000);
    delays.push(d[0]);
    t.fireByMs(d[0]); await flush();
  }
  const after = t.delays().filter((x) => x !== 30000)[0];
  assert.deepEqual(delays, [60000, 120000, 240000, 480000, 600000, 600000, 600000]);
  assert.equal(after, 600000);
  assert.equal(snaps[1].state, 'stale');
  assert.equal(snaps[1].session.usedPct, 10);
  t.fireByMs(600000); await flush();
  assert.equal(t.delays().filter((x) => x !== 30000)[0], 60000);
  assert.equal(snaps.at(-1).state, 'ok');
  s.stop();
});

test('error sin snapshot previo no emite', async () => {
  const { s, snaps } = setup({ results: [new Error('x')] });
  s.start(); await flush();
  assert.equal(snaps.length, 0);
  assert.equal(s.last(), null);
  s.stop();
});

test('nunca dos fetch a la vez', async () => {
  let resolve; let calls = 0;
  const t = fakeTimers();
  const s = createScheduler({
    provider: { fetch: () => { calls += 1; return new Promise((r) => { resolve = r; }); } },
    getPrefs: () => ({ pollSec: 60, notifyThreshold: 0 }), onSnapshot() {}, notify() {},
    setTimer: t.setTimer, clearTimer: t.clearTimer, storage: memStorage(),
  });
  s.start();
  const a = s.refresh(); const b = s.refresh();
  assert.equal(a, b);
  assert.equal(calls, 1);
  resolve(snap()); await a;
  s.refresh(); await flush();
  assert.equal(calls, 2);
  s.stop();
});

test('tick local recalcula sin I/O y solo emite si hay cambios', async () => {
  let nowMs = 500 * 1000;
  const { s, t, snaps, provider } = setup({ results: [snap({ fetchedAt: iso(500) })], nowFn: () => nowMs, prefs: { notifyThreshold: 0 } });
  s.start(); await flush();
  t.fireByMs(30000);
  assert.equal(snaps.length, 1);
  nowMs = 1001 * 1000;
  t.fireByMs(30000);
  assert.equal(snaps.length, 2);
  assert.deepEqual(snaps[1].session, { usedPct: 0, resetsAt: null });
  assert.equal(snaps[1].state, 'ok');
  nowMs = 1200 * 1000;
  t.fireByMs(30000);
  assert.equal(snaps.length, 3);
  assert.equal(snaps[2].state, 'stale');
  t.fireByMs(30000);
  assert.equal(snaps.length, 3);
  assert.equal(provider.calls, 1);
  s.stop();
});

test('umbral: una vez por ventana y de nuevo al cambiar resetsAt', async () => {
  const hi = (r) => snap({ session: { usedPct: 92.4, resetsAt: iso(r) }, week: { usedPct: 5, resetsAt: iso(9000) } });
  const { s, t, notes } = setup({ results: [hi(1000), hi(1000), hi(2000)] });
  s.start(); await flush();
  assert.equal(notes.length, 1);
  assert.equal(notes[0].title, 'Sesión al 92 %');
  assert.match(notes[0].body, /^Se reinicia: (\S+ )?\d\d:\d\d$/);
  t.fireByMs(60000); await flush();
  assert.equal(notes.length, 1);
  t.fireByMs(60000); await flush();
  assert.equal(notes.length, 2);
  s.stop();
});

test('umbral: week, desactivado y bajo umbral', async () => {
  const w = snap({ week: { usedPct: 95, resetsAt: iso(5000) } });
  const a = setup({ results: [w] });
  a.s.start(); await flush();
  assert.equal(a.notes.length, 1);
  assert.match(a.notes[0].title, /^Semana al 95/);
  const b = setup({ results: [w], prefs: { notifyThreshold: 0 } });
  b.s.start(); await flush();
  assert.equal(b.notes.length, 0);
  const c = setup({ results: [snap()] });
  c.s.start(); await flush();
  assert.equal(c.notes.length, 0);
  for (const x of [a, b, c]) x.s.stop();
});

test('notified: persiste, se respeta al reiniciar y limita a 20', async () => {
  const storage = memStorage();
  const hi = (r) => snap({ session: { usedPct: 95, resetsAt: iso(r) } });
  const a = setup({ results: [hi(1000)], storage });
  a.s.start(); await flush(); a.s.stop();
  assert.equal(a.notes.length, 1);
  assert.deepEqual(JSON.parse(storage.m['tow.notified.v1']), [`session|${iso(1000)}`]);
  const b = setup({ results: [hi(1000)], storage });
  b.s.start(); await flush(); b.s.stop();
  assert.equal(b.notes.length, 0);
  const c = setup({ results: (n) => hi(2000 + n), storage, prefs: { pollSec: 10 } });
  c.s.start(); await flush();
  for (let k = 0; k < 25; k++) { c.t.fireByMs(10000); await flush(); }
  c.s.stop();
  assert.equal(JSON.parse(storage.m['tow.notified.v1']).length, 20);
});

test('storage roto no rompe', async () => {
  const bad = { getItem() { throw new Error('x'); }, setItem() { throw new Error('x'); } };
  const { s, notes } = setup({ results: [snap({ session: { usedPct: 99, resetsAt: iso(1000) } })], storage: bad });
  s.start(); await flush(); s.stop();
  assert.equal(notes.length, 1);
});

test('formato 12h en el cuerpo', async () => {
  const { s, notes } = setup({ results: [snap({ session: { usedPct: 99, resetsAt: iso(1000) } })], prefs: { clock: '12h' } });
  s.start(); await flush(); s.stop();
  assert.match(notes[0].body, /(AM|PM|a\. m\.|p\. m\.)/i);
});
