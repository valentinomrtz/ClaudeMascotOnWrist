import test from 'node:test';
import assert from 'node:assert/strict';
import { formatTime, formatCountdown, formatReset } from '../src/scheduler/time.js';

const iso = (h, m) => new Date(2026, 0, 15, h, m).toISOString();

test('formatTime 24h', () => {
  assert.equal(formatTime(iso(18, 40), '24h', 'en-US'), '18:40');
  assert.equal(formatTime(iso(0, 5), '24h', 'en-US'), '00:05');
});

test('formatTime 12h', () => {
  const s = formatTime(iso(18, 40), '12h', 'en-US');
  assert.match(s, /^06:40\s?PM$/);
});

test('formatTime null o inválido', () => {
  assert.equal(formatTime(null, '24h'), '');
  assert.equal(formatTime('nope', '24h'), '');
});

test('formatCountdown', () => {
  const now = Date.parse('2026-01-15T10:00:00Z');
  const at = (ms) => new Date(now + ms).toISOString();
  assert.equal(formatCountdown(null, now), '');
  assert.equal(formatCountdown(at(125 * 60000), now), '2 h 05 min');
  assert.equal(formatCountdown(at(12 * 60000), now), '12 min');
  assert.equal(formatCountdown(at(30000), now), '<1 min');
  assert.equal(formatCountdown(at(-5000), now), '<1 min');
  assert.equal(formatCountdown(at(120 * 60000), now), '2 h 00 min');
});

test('formatCountdown en días', () => {
  const now = Date.UTC(2026, 0, 1, 0, 0);
  assert.equal(formatCountdown(new Date(now + (50 * 60) * 60000).toISOString(), now), '2 d 02 h');
});

test('formatReset añade el día si no es hoy', () => {
  const now = new Date(2026, 0, 5, 10, 0).getTime(); // lunes local
  assert.equal(formatReset(new Date(2026, 0, 5, 18, 40).toISOString(), '24h', now, 'es-ES'), '18:40');
  assert.match(formatReset(new Date(2026, 0, 7, 9, 5).toISOString(), '24h', now, 'es-ES'), /^mi\S* 09:05$/);
  assert.equal(formatReset(null, '24h', now), '');
});
