import test from 'node:test';
import assert from 'node:assert/strict';
import {
  stateToView, nextScreen, formatAnswer, pillText, homeTexts, truncate, paginate, ago, newEventIds,
  interpretState, interpretAck, pending,
} from '../zepp/shared/remote.js';

const NOW = new Date(2026, 11, 1, 12, 0, 0).getTime();
const sec = (ms) => Math.floor(ms / 1000);
const ID = (n) => String(n).padStart(12, '0').replace(/[^0-9a-f]/g, 'a');

const perm = (n, ts, extra = {}) => ({ v: 1, id: ID(n), kind: 'perm', ts, project: 'tow-repo', tool: 'Bash', summary: 'npm test', canAlways: false, ...extra });
const ask = (n, ts) => ({
  v: 1, id: ID(n), kind: 'ask', ts, project: 'tow-repo',
  questions: [
    { question: '¿Qué runner?', header: 'Runner', options: ['node --test', 'Vitest', 'Jest'] },
    { question: '¿Cuándo?', header: 'Cuándo', options: ['Ya', 'Luego'] },
  ],
});
const done = (n, ts) => ({ v: 1, id: ID(n), kind: 'done', ts, project: 'tow-repo', summary: 'Tests en verde.' });
const usage = { v: 1, captured_at: sec(NOW) - 10, rate_limits: { five_hour: { used_percentage: 24, resets_at: sec(NOW) + 3600 } } };

test('stateToView: estado completo', () => {
  const v = stateToView({ v: 1, away: true, awayTimeoutSec: 90, usage, events: [done(3, 30), perm(1, 10), ask(2, 20)] }, NOW);
  assert.equal(v.away, true);
  assert.equal(v.awayTimeoutSec, 90);
  assert.equal(v.snapshot.session.usedPct, 24);
  assert.deepEqual(v.events.map((e) => e.kind), ['done', 'perm', 'ask']);
  assert.equal(v.events[2].questions[0].options.length, 3);
});

test('stateToView: usage null, sin eventos y valores por defecto', () => {
  const v = stateToView({ v: 1, usage: null, events: [] }, NOW);
  assert.equal(v.snapshot, null);
  assert.equal(v.away, false);
  assert.equal(v.awayTimeoutSec, 120);
  assert.deepEqual(v.events, []);
});

test('stateToView: inválido', () => {
  assert.equal(stateToView(null, NOW), null);
  assert.equal(stateToView([], NOW), null);
  assert.equal(stateToView({ v: 2, events: [] }, NOW), null);
});

test('stateToView: descarta eventos inválidos y duplicados, y recorta a 4 opciones', () => {
  const big = ask(5, 1);
  big.questions[0].options = ['a', 'b', 'c', 'd', 'e'];
  const v = stateToView({
    v: 1,
    events: [
      { ...perm(1, 1), id: 'XYZ' },
      { ...perm(2, 1), kind: 'otra' },
      { ...ask(3, 1), questions: [] },
      { ...ask(4, 1), questions: [{ question: 'x', options: [] }] },
      perm(6, 1), perm(6, 2), big, 7, null,
    ],
  }, NOW);
  assert.deepEqual(v.events.map((e) => e.id), [ID(6), ID(5)]);
  assert.deepEqual(v.events[1].questions[0].options, ['a', 'b', 'c', 'd']);
});

test('nextScreen: perm/ask antes que done, el más antiguo primero', () => {
  const ev = stateToView({ v: 1, events: [done(1, 100), perm(2, 50), ask(3, 40), done(4, 200)] }, NOW).events;
  assert.equal(nextScreen(ev, []).id, ID(3));
  assert.equal(nextScreen(ev, [ID(3)]).id, ID(2));
  assert.equal(nextScreen(ev, new Set([ID(3), ID(2)])).id, ID(4)); // done más reciente
  assert.equal(nextScreen(ev, [ID(3), ID(2), ID(4)]).id, ID(1));
  assert.equal(nextScreen(ev, [ID(3), ID(2), ID(4), ID(1)]), null);
  assert.equal(nextScreen([], []), null);
  assert.equal(pending(ev, [ID(1)]).length, 3);
});

test('formatAnswer: perm', () => {
  assert.deepEqual(formatAnswer(perm(1, 1), 'allow'), { id: ID(1), decision: 'allow' });
  assert.deepEqual(formatAnswer(perm(1, 1), 'deny'), { id: ID(1), decision: 'deny' });
  assert.equal(formatAnswer(perm(1, 1), 'allow_always'), null); // sin canAlways
  assert.deepEqual(formatAnswer(perm(1, 1, { canAlways: true }), 'allow_always'), { id: ID(1), decision: 'allow_always' });
  assert.equal(formatAnswer(perm(1, 1), 'quizá'), null);
});

test('formatAnswer: ask (todas las respuestas juntas)', () => {
  const e = stateToView({ v: 1, events: [ask(2, 1)] }, NOW).events[0];
  assert.deepEqual(formatAnswer(e, ['Vitest', 'Ya']), { id: ID(2), answers: { '¿Qué runner?': 'Vitest', '¿Cuándo?': 'Ya' } });
  assert.equal(formatAnswer(e, ['Vitest']), null); // faltan respuestas
  assert.equal(formatAnswer(e, ['Vitest', 'Nunca']), null); // etiqueta no válida
  assert.equal(formatAnswer(e, 'Vitest'), null);
});

test('formatAnswer: done e id inválido', () => {
  assert.deepEqual(formatAnswer(done(3, 1)), { id: ID(3), dismiss: true });
  assert.equal(formatAnswer({ ...done(3, 1), id: 'zz' }), null);
  assert.equal(formatAnswer(null, 'allow'), null);
});

test('textos de Inicio', () => {
  const v = stateToView({ v: 1, usage, events: [] }, NOW);
  const t = homeTexts(v.snapshot, NOW);
  assert.equal(t.big, '24 %');
  assert.match(t.session, /^Sesión · \d\d:\d\d$/);
  assert.equal(t.week, 'Semana --');
  assert.equal(homeTexts(null, NOW).big, '--');
  assert.equal(pillText(0), 'Sin avisos');
  assert.equal(pillText(1), '1 aviso pendiente');
  assert.equal(pillText(2), '2 avisos pendientes');
});

test('truncate y paginate', () => {
  assert.equal(truncate('hola', 10), 'hola');
  assert.equal(truncate('abcdefghij', 5), 'abcd…');
  assert.deepEqual(paginate('corto', 66), ['corto']);
  assert.deepEqual(paginate('', 66), ['']);
  const long = 'npm run build && npx tauri build --release --target x86_64-pc-windows-msvc && echo listo';
  const pages = paginate(long, 30);
  assert.ok(pages.length >= 3);
  assert.ok(pages.every((p) => p.length <= 30));
  assert.equal(pages.join(' '), long);
  const blob = 'x'.repeat(100);
  assert.equal(paginate(blob, 40).join(''), blob);
});

test('ago y newEventIds', () => {
  assert.equal(ago(sec(NOW) - 5, NOW), 'ahora');
  assert.equal(ago(sec(NOW) - 120, NOW), 'hace 2 min');
  assert.equal(ago(NOW - 3 * 3600 * 1000, NOW), 'hace 3 h');
  assert.equal(ago(0, NOW), '');
  const ev = [perm(1, 1), perm(2, 2)];
  assert.deepEqual(newEventIds([ID(1)], ev), [ID(2)]);
  assert.deepEqual(newEventIds(new Set([ID(1), ID(2)]), ev), []);
});

test('interpretState e interpretAck', () => {
  const ok = interpretState({ ok: true, status: 200, data: { v: 1, events: [] } }, NOW);
  assert.equal(ok.kind, 'ok');
  assert.equal(interpretState({ ok: true, status: 200, data: { v: 9 } }, NOW).kind, 'error');
  assert.equal(interpretState({ ok: false, status: 429, error: 'locked' }).kind, 'locked');
  assert.equal(interpretState({ ok: false, status: 401 }).kind, 'auth');
  assert.equal(interpretState({ ok: false, status: 0, error: 'config' }).kind, 'config');
  assert.equal(interpretState({ ok: false, status: -1, error: 'x' }).kind, 'network');
  assert.equal(interpretState(undefined).kind, 'network');
  assert.equal(interpretAck({ ok: true, status: 204, data: null }).kind, 'ok');
  assert.equal(interpretAck({ ok: false, status: 404 }).kind, 'gone');
  assert.equal(interpretAck({ ok: false, status: 400 }).kind, 'invalid');
  assert.equal(interpretAck({ ok: false, status: 429, error: 'locked' }).kind, 'locked');
  assert.equal(interpretAck({ ok: false, status: 0, error: 'config' }).kind, 'config');
});
