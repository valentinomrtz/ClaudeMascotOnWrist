import test from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, statSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import {
  displayMood, rawMood, normalizeActivity, mascotView, subText, MOOD_FRAMES, STATUS_TEXT, MIN_HOLD_MS,
} from '../zepp/shared/mascot.js';
import { MOODS } from '../zepp/tools/render-crab.mjs';
import { stateToView } from '../zepp/shared/remote.js';

const noon = new Date(2026, 11, 1, 12, 0, 0).getTime();
const at = (h, m = 0) => new Date(2026, 11, 1, h, m, 0).getTime();
const act = (mood, ageS, now = noon, extra = {}) => ({ mood, label: 'Leyendo a.js', project: 'tow', ts: Math.floor(now / 1000) - ageS, ...extra });
const permEv = { id: 'a'.repeat(12), kind: 'perm', tool: 'Bash', project: 'tow' };

test('sin actividad o idle antiguo -> doze', () => {
  assert.equal(rawMood(null, [], noon), 'doze');
  assert.equal(rawMood(act('idle', 30), [], noon), 'doze');
  assert.equal(rawMood(act('idle', 3600), [], noon), 'doze');
});

test('estado de herramienta vigente, y abandonado tras 10 min', () => {
  assert.equal(rawMood(act('read', 5), [], noon), 'read');
  assert.equal(rawMood(act('test', 599), [], noon), 'test');
  assert.equal(rawMood(act('test', 601), [], noon), 'doze');
});

test('done dura 60 s', () => {
  assert.equal(rawMood(act('done', 59), [], noon), 'done');
  assert.equal(rawMood(act('done', 61), [], noon), 'doze');
});

test('de 00:00 a 05:00 doze pasa a night', () => {
  assert.equal(rawMood(null, [], at(0, 0)), 'night');
  assert.equal(rawMood(null, [], at(4, 59)), 'night');
  assert.equal(rawMood(null, [], at(5, 0)), 'doze');
  assert.equal(rawMood(act('think', 2, at(3)), [], at(3)), 'think'); // solo el reposo duerme
});

test('perm o ask pendiente fuerza ask; done pendiente no', () => {
  assert.equal(rawMood(act('read', 1), [permEv], noon), 'ask');
  assert.equal(rawMood(null, [{ kind: 'ask' }], noon), 'ask');
  assert.equal(rawMood(null, [{ kind: 'done' }], noon), 'doze');
});

test('ask de activity sin evento pendiente no se queda fijo', () => {
  assert.equal(rawMood(act('ask', 5), [], noon), 'think');
  assert.equal(rawMood(act('ask', 60), [], noon), 'doze');
});

test('mínimo de 5 s por estado con prev inyectado', () => {
  let s = displayMood(act('read', 1), [], noon, null);
  assert.deepEqual(s, { mood: 'read', since: noon });
  const t1 = noon + 2000;
  s = displayMood(act('type', 0, t1), [], t1, s);
  assert.equal(s.mood, 'read'); // aún no han pasado 5 s
  const t2 = noon + MIN_HOLD_MS;
  s = displayMood(act('type', 0, t2), [], t2, s);
  assert.deepEqual(s, { mood: 'type', since: t2 });
  const same = displayMood(act('type', 0, t2 + 1000), [], t2 + 1000, s);
  assert.equal(same, s); // sin cambio: mismo objeto, `since` intacto
});

test('entrar en ask es inmediato', () => {
  const prev = { mood: 'read', since: noon };
  assert.equal(displayMood(act('read', 0), [permEv], noon + 100, prev).mood, 'ask');
});

test('textos en mayúsculas y subtítulo label · project', () => {
  for (const m of Object.keys(MOOD_FRAMES)) assert.equal(STATUS_TEXT[m], STATUS_TEXT[m].toLocaleUpperCase('es'));
  const v = mascotView('read', act('read', 1), []);
  assert.equal(v.status, 'LEYENDO');
  assert.equal(v.sub, 'Leyendo a.js · tow');
  assert.equal(subText('ask', null, [permEv]), 'tow · Bash');
  assert.equal(subText('doze', null, []), 'Sin tareas');
  assert.equal(subText('doze', act('idle', 9999), []), 'tow');
  assert.ok(subText('type', act('type', 1, noon, { label: 'x'.repeat(80) }), []).length <= 30);
});

test('normalizeActivity y stateToView.activity', () => {
  assert.equal(normalizeActivity({ mood: 'nope' }), null);
  assert.equal(normalizeActivity(null), null);
  assert.deepEqual(normalizeActivity({ v: 1, mood: 'git', label: 'git push', project: 'p', ts: 5 }), { mood: 'git', label: 'git push', project: 'p', ts: 5 });
  const v = stateToView({ v: 1, away: false, usage: null, events: [], activity: { mood: 'web', label: 'Buscando en la web', project: 'p', ts: 1 } });
  assert.equal(v.activity.mood, 'web');
  assert.equal(stateToView({ v: 1, events: [] }).activity, null);
});

test('MOOD_FRAMES coincide con el generador y los PNG existen', () => {
  assert.deepEqual(MOOD_FRAMES, MOODS);
  const dir = fileURLToPath(new URL('../zepp/assets/common.r/crab/', import.meta.url));
  const files = new Set(readdirSync(dir));
  for (const [m, { n }] of Object.entries(MOOD_FRAMES)) {
    assert.ok(n >= 6 && n <= 12, m);
    for (let i = 0; i < n; i++) {
      assert.ok(files.has(`${m}_${i}.png`), `${m}_${i}.png`);
      assert.ok(statSync(dir + `${m}_${i}.png`).size > 100);
    }
  }
});
