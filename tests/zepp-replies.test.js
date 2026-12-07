import test from 'node:test';
import assert from 'node:assert/strict';
import {
  stateToView, nextScreen, formatAnswer, interpretState, isBlocking, normalizeReplies, DEFAULT_REPLIES, REPLY_MAX,
} from '../zepp/shared/remote.js';
import { updatedText } from '../zepp/shared/usage.js';

const NOW = new Date(2026, 11, 1, 12, 0, 0).getTime();
const sec = (ms) => Math.floor(ms / 1000);
const done = (id, ts, extra = {}) => ({ v: 1, id, kind: 'done', ts, project: 'p', summary: 'Listo', ...extra });
const A = 'aaaaaaaaaaaa';
const B = 'bbbbbbbbbbbb';

test('done con canReply se normaliza y cuenta como bloqueante', () => {
  const v = stateToView({ v: 1, events: [done(A, sec(NOW), { canReply: true }), done(B, sec(NOW) - 5)] }, NOW);
  assert.equal(v.events[0].canReply, true);
  assert.equal(v.events[1].canReply, false);
  assert.equal(isBlocking(v.events[0]), true);
  assert.equal(isBlocking(v.events[1]), false);
  assert.equal(nextScreen(v.events, []).id, A);
});

test('un perm más antiguo va antes que un done con canReply', () => {
  const perm = { v: 1, id: B, kind: 'perm', ts: sec(NOW) - 10, project: 'p', tool: 'Bash', summary: 'ls' };
  const v = stateToView({ v: 1, events: [done(A, sec(NOW), { canReply: true }), perm] }, NOW);
  assert.equal(nextScreen(v.events, []).id, B);
});

test('formatAnswer: reply solo con canReply, recortado y sin control', () => {
  const ev = { id: A, kind: 'done', canReply: true };
  assert.deepEqual(formatAnswer(ev, '  Haz commit '), { id: A, reply: 'Haz commit' });
  assert.deepEqual(formatAnswer(ev, null), { id: A, dismiss: true });
  assert.equal(formatAnswer(ev, '   '), null);
  assert.equal(formatAnswer(ev, 'a\nb'), null);
  assert.equal(formatAnswer(ev, 'x'.repeat(REPLY_MAX + 1)), null);
  assert.equal(formatAnswer({ id: A, kind: 'done', canReply: false }, 'Sigue'), null);
});

test('normalizeReplies: por defecto, recorte, duplicados y máximo 3', () => {
  assert.deepEqual(normalizeReplies(undefined), DEFAULT_REPLIES);
  assert.deepEqual(normalizeReplies(['', '  ', 5]), DEFAULT_REPLIES);
  assert.deepEqual(normalizeReplies([' Sigue  así ', 'Sigue así', 'Tests', 'Commit', 'Otra']), ['Sigue así', 'Tests', 'Commit']);
  assert.equal(normalizeReplies(['x'.repeat(80)])[0].length, 40);
});

test('interpretState añade replies y stopPending', () => {
  const r = interpretState({ ok: true, status: 200, data: { v: 1, events: [], stopPending: true }, replies: ['Vale'] }, NOW);
  assert.equal(r.kind, 'ok');
  assert.deepEqual(r.view.replies, ['Vale']);
  assert.equal(r.view.stopPending, true);
  const r2 = interpretState({ ok: true, status: 200, data: { v: 1, events: [] } }, NOW);
  assert.equal(r2.view.stopPending, false);
  assert.deepEqual(r2.view.replies, DEFAULT_REPLIES);
});

test('updatedText', () => {
  const at = (msAgo) => ({ fetchedAt: new Date(NOW - msAgo).toISOString() });
  assert.equal(updatedText(at(20 * 1000), NOW), 'Actualizado ahora');
  assert.equal(updatedText(at(12 * 60000), NOW), 'Actualizado hace 12 min');
  assert.equal(updatedText(at(3 * 3600000), NOW), 'Actualizado hace 3 h');
  assert.equal(updatedText(at(50 * 3600000), NOW), 'Actualizado hace 2 d');
  assert.equal(updatedText(null, NOW), '');
});
