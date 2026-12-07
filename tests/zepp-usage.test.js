import test from 'node:test';
import assert from 'node:assert/strict';
import { toSnapshot, formatReset, arcEnd, recompute, interpretResponse } from '../zepp/shared/usage.js';

const NOW = new Date(2026, 11, 1, 12, 0, 0).getTime(); // martes 1-dic-2026, hora local
const sec = (ms) => Math.floor(ms / 1000);
const raw = (rl, capturedAt = sec(NOW) - 30) => ({ v: 1, captured_at: capturedAt, rate_limits: rl });

test('toSnapshot: caso normal', () => {
  const s = toSnapshot(raw({
    five_hour: { used_percentage: 24, resets_at: sec(NOW) + 3600 },
    seven_day: { used_percentage: 41.5, resets_at: sec(NOW) + 86400 },
  }), NOW);
  assert.equal(s.state, 'ok');
  assert.equal(s.stale, false);
  assert.equal(s.session.usedPct, 24);
  assert.equal(s.week.usedPct, 41.5);
  assert.equal(s.session.resetsAt, new Date((sec(NOW) + 3600) * 1000).toISOString());
});

test('toSnapshot: ventana reiniciada', () => {
  const s = toSnapshot(raw({ five_hour: { used_percentage: 90, resets_at: sec(NOW) - 5 } }), NOW);
  assert.deepEqual(s.session, { usedPct: 0, resetsAt: null });
  assert.equal(s.week, null);
});

test('toSnapshot: ventana ausente, sin rate_limits e inválido', () => {
  assert.equal(toSnapshot(raw({}), NOW).session, null);
  assert.equal(toSnapshot({ v: 1, captured_at: sec(NOW) }, NOW).week, null);
  assert.equal(toSnapshot(raw({ five_hour: { used_percentage: 'x' } }), NOW), null);
  assert.equal(toSnapshot({ v: 2, captured_at: 1 }, NOW), null);
  assert.equal(toSnapshot('no json', NOW), null);
  assert.equal(toSnapshot(null, NOW), null);
});

test('toSnapshot: stale pasados 10 min', () => {
  const rl = { five_hour: { used_percentage: 10, resets_at: sec(NOW) + 100 } };
  assert.equal(toSnapshot(raw(rl, sec(NOW) - 600), NOW).state, 'ok');
  const s = toSnapshot(raw(rl, sec(NOW) - 601), NOW);
  assert.equal(s.stale, true);
  assert.equal(s.state, 'stale');
});

test('toSnapshot: clamp y string JSON', () => {
  const s = toSnapshot(JSON.stringify(raw({
    five_hour: { used_percentage: 130, resets_at: null },
    seven_day: { used_percentage: -5, resets_at: null },
  })), NOW);
  assert.equal(s.session.usedPct, 100);
  assert.equal(s.week.usedPct, 0);
});

test('recompute: reinicio y stale sin red', () => {
  const s = toSnapshot(raw({ five_hour: { used_percentage: 50, resets_at: sec(NOW) + 60 } }), NOW);
  const later = recompute(s, NOW + 11 * 60 * 1000);
  assert.deepEqual(later.session, { usedPct: 0, resetsAt: null });
  assert.equal(later.state, 'stale');
});

test('formatReset: hoy y otro día', () => {
  const today = new Date(2026, 11, 1, 18, 5).getTime();
  assert.equal(formatReset(new Date(today).toISOString(), NOW), '18:05');
  assert.equal(formatReset(sec(today), NOW), '18:05');
  const mon = new Date(2026, 11, 7, 9, 3).getTime(); // lunes
  assert.equal(formatReset(new Date(mon).toISOString(), NOW), 'lun 09:03');
  const wed = new Date(2026, 11, 2, 0, 0).getTime();
  assert.equal(formatReset(wed, NOW), 'mié 00:00');
  assert.equal(formatReset(null, NOW), '');
  assert.equal(formatReset('basura', NOW), '');
});

test('arcEnd', () => {
  assert.equal(arcEnd(0, -90, 360), -90);
  assert.equal(arcEnd(25, -90, 360), 0);
  assert.equal(arcEnd(100, -90, 360), 270);
  assert.equal(arcEnd(250, -90, 360), 270);
  assert.equal(arcEnd(NaN, -90, 360), -90);
});

test('interpretResponse', () => {
  assert.equal(interpretResponse({ ok: false, status: 0, error: 'config' }).kind, 'config');
  assert.equal(interpretResponse({ ok: false, status: -1, error: 'x' }).kind, 'network');
  assert.equal(interpretResponse({ ok: false, status: 401 }).kind, 'auth');
  assert.equal(interpretResponse({ ok: false, status: 404 }).kind, 'nodata');
  assert.equal(interpretResponse(undefined).kind, 'network');
  const ok = interpretResponse({ ok: true, status: 200, data: raw({}) }, NOW);
  assert.equal(ok.kind, 'ok');
});
