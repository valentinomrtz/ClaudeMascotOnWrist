import test from 'node:test';
import assert from 'node:assert/strict';
import { parseUsageFile, toSnapshot, markStale, recompute, STALE_MS } from '../src/provider/statusline.js';
import { createStatusLineProvider } from '../src/provider/index.js';

const NOW = 1764590000 * 1000;
const file = (extra = {}) => JSON.stringify({
  v: 1, captured_at: 1764590000,
  rate_limits: {
    five_hour: { used_percentage: 23.5, resets_at: 1764600000 },
    seven_day: { used_percentage: 41.2, resets_at: 1765000000 },
  },
  ...extra,
});

test('parse: válido', () => {
  const p = parseUsageFile(file());
  assert.equal(p.captured_at, 1764590000);
  assert.equal(p.rate_limits.five_hour.used_percentage, 23.5);
});

test('parse: inválidos', () => {
  assert.equal(parseUsageFile(null), null);
  assert.equal(parseUsageFile('{nope'), null);
  assert.equal(parseUsageFile('[]'), null);
  assert.equal(parseUsageFile(file({ v: 2 })), null);
  assert.equal(parseUsageFile(file({ captured_at: 'x' })), null);
  assert.equal(parseUsageFile(file({ rate_limits: { five_hour: { used_percentage: '5' } } })), null);
  assert.equal(parseUsageFile(file({ rate_limits: 5 })), null);
});

test('snapshot: mapeo, ISO y estado ok', () => {
  const s = toSnapshot(parseUsageFile(file()), { installed: true, now: NOW });
  assert.equal(s.state, 'ok');
  assert.equal(s.stale, false);
  assert.deepEqual(s.session, { usedPct: 23.5, resetsAt: new Date(1764600000 * 1000).toISOString() });
  assert.equal(s.week.usedPct, 41.2);
  assert.equal(s.fetchedAt, new Date(NOW).toISOString());
});

test('snapshot: clamp', () => {
  const p = parseUsageFile(file({ rate_limits: {
    five_hour: { used_percentage: 150, resets_at: 1764600000 },
    seven_day: { used_percentage: -3, resets_at: 1765000000 } } }));
  const s = toSnapshot(p, { installed: true, now: NOW });
  assert.equal(s.session.usedPct, 100);
  assert.equal(s.week.usedPct, 0);
});

test('snapshot: ventanas ausentes', () => {
  const s = toSnapshot(parseUsageFile(file({ rate_limits: { five_hour: { used_percentage: 10, resets_at: 1764600000 } } })), { installed: true, now: NOW });
  assert.equal(s.week, null);
  assert.equal(s.session.usedPct, 10);
  const e = toSnapshot(parseUsageFile(JSON.stringify({ v: 1, captured_at: 1764590000 })), { installed: true, now: NOW });
  assert.equal(e.session, null);
  assert.equal(e.state, 'ok');
});

test('snapshot: ventana reiniciada', () => {
  const p = parseUsageFile(file({ rate_limits: { five_hour: { used_percentage: 99, resets_at: 1764589999 } } }));
  assert.deepEqual(toSnapshot(p, { installed: true, now: NOW }).session, { usedPct: 0, resetsAt: null });
  const eq = parseUsageFile(file({ rate_limits: { five_hour: { used_percentage: 99, resets_at: 1764590000 } } }));
  assert.deepEqual(toSnapshot(eq, { installed: true, now: NOW }).session, { usedPct: 0, resetsAt: null });
});

test('snapshot: stale por antigüedad', () => {
  const p = parseUsageFile(file());
  assert.equal(toSnapshot(p, { installed: true, now: NOW + STALE_MS }).state, 'ok');
  const s = toSnapshot(p, { installed: true, now: NOW + STALE_MS + 1 });
  assert.equal(s.state, 'stale');
  assert.equal(s.stale, true);
});

test('snapshot: no-data y not-installed', () => {
  assert.equal(toSnapshot(null, { installed: true }).state, 'no-data');
  const n = toSnapshot(null, { installed: false });
  assert.equal(n.state, 'not-installed');
  assert.equal(n.session, null);
});

test('markStale', () => {
  const s = toSnapshot(parseUsageFile(file()), { installed: true, now: NOW });
  const m = markStale(s);
  assert.equal(m.state, 'stale');
  assert.equal(m.stale, true);
  assert.equal(m.session, s.session);
  assert.equal(s.state, 'ok');
  const nd = toSnapshot(null, { installed: true });
  assert.equal(markStale(nd), nd);
});

test('recompute', () => {
  const s = toSnapshot(parseUsageFile(file()), { installed: true, now: NOW });
  assert.equal(recompute(s, NOW + 1000), s);
  assert.equal(recompute(s, NOW + STALE_MS + 1).state, 'stale');
  const r = recompute(s, 1764600000 * 1000 + 1);
  assert.deepEqual(r.session, { usedPct: 0, resetsAt: null });
  assert.equal(r.week, s.week);
  const st = markStale(s);
  assert.equal(recompute(st, NOW + 1000), st);
});

test('provider: read_usage válido', async () => {
  const calls = [];
  const future = file({ rate_limits: { five_hour: { used_percentage: 23.5, resets_at: 4102444800 } } });
  const p = createStatusLineProvider(async (c) => { calls.push(c); return future; });
  const s = await p.fetch();
  assert.equal(s.session.usedPct, 23.5);
  assert.deepEqual(calls, ['read_usage']);
});

test('provider: null decide por statusline_status', async () => {
  const mk = (installed) => createStatusLineProvider(async (c) => (c === 'read_usage' ? null : { installed }));
  assert.equal((await mk(true).fetch()).state, 'no-data');
  assert.equal((await mk(false).fetch()).state, 'not-installed');
  const bad = createStatusLineProvider(async (c) => (c === 'read_usage' ? '{x' : { installed: true }));
  assert.equal((await bad.fetch()).state, 'no-data');
});

test('provider: errores se propagan', async () => {
  const p = createStatusLineProvider(async () => { throw new Error('boom'); });
  await assert.rejects(p.fetch(), /boom/);
});
