// Lógica pura del modo «Fuera» (contracts.md §9.2 y §9.4). Sin APIs de Zepp: la usan la página y los tests.
import { toSnapshot, formatReset } from './usage.js';
import { normalizeActivity } from './mascot.js';

export const ID_RE = /^[0-9a-f]{12}$/;
export const MAX_OPTIONS = 4;
export const REPLY_MAX = 300;
export const MAX_REPLIES = 3;
export const DEFAULT_REPLIES = ['Continúa', 'Ejecuta los tests', 'Haz commit'];
/** Estados en los que Claude está trabajando (se ofrece «Parar»). */
export const WORKING_MOODS = ['think', 'read', 'type', 'test', 'git', 'web', 'sub', 'mcp', 'run', 'ask'];

const isNum = (v) => typeof v === 'number' && Number.isFinite(v);
const isStr = (v) => typeof v === 'string';

function normalizeQuestion(q) {
  if (!q || typeof q !== 'object' || !isStr(q.question) || !q.question) return null;
  const options = (Array.isArray(q.options) ? q.options : []).filter((o) => isStr(o) && o).slice(0, MAX_OPTIONS);
  if (options.length === 0) return null;
  return { question: q.question, header: isStr(q.header) ? q.header : '', options };
}

/** Evento del servidor -> evento normalizado, o null si no es válido. */
export function normalizeEvent(raw) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  if (!isStr(raw.id) || !ID_RE.test(raw.id)) return null;
  const base = { id: raw.id, kind: raw.kind, ts: isNum(raw.ts) ? raw.ts : 0, project: isStr(raw.project) ? raw.project : '' };
  if (raw.kind === 'perm') {
    return { ...base, tool: isStr(raw.tool) ? raw.tool : '', summary: isStr(raw.summary) ? raw.summary : '', canAlways: raw.canAlways === true };
  }
  if (raw.kind === 'ask') {
    if (!Array.isArray(raw.questions) || raw.questions.length === 0) return null;
    const questions = raw.questions.map(normalizeQuestion);
    if (questions.some((q) => !q)) return null;
    return { ...base, questions };
  }
  if (raw.kind === 'done') return { ...base, summary: isStr(raw.summary) ? raw.summary : '', canReply: raw.canReply === true };
  return null;
}

/** ¿Hay alguien esperando? perm/ask, o un `done` cuyo hook espera una orden (§11.1). */
export function isBlocking(e) {
  return !!e && (e.kind === 'perm' || e.kind === 'ask' || (e.kind === 'done' && e.canReply === true));
}

/** Respuestas rápidas configuradas en la app Zepp (máx. 3, ≤ 40 caracteres); si no hay, las de por defecto. */
export function normalizeReplies(list) {
  const out = [];
  for (const r of Array.isArray(list) ? list : []) {
    if (!isStr(r)) continue;
    const t = r.replace(/\s+/g, ' ').trim().slice(0, 40);
    if (t && out.indexOf(t) < 0) out.push(t);
    if (out.length >= MAX_REPLIES) break;
  }
  return out.length ? out : DEFAULT_REPLIES.slice();
}

/**
 * Respuesta de GET /v1/state -> vista para la página, o null si no es válida.
 * @returns {{away:boolean, awayTimeoutSec:number, snapshot:object|null, activity:object|null, events:object[]}|null}
 */
export function stateToView(state, now = Date.now()) {
  if (!state || typeof state !== 'object' || Array.isArray(state) || state.v !== 1) return null;
  const events = [];
  const seen = new Set();
  for (const raw of Array.isArray(state.events) ? state.events : []) {
    const e = normalizeEvent(raw);
    if (e && !seen.has(e.id)) {
      seen.add(e.id);
      events.push(e);
    }
  }
  return {
    away: state.away === true,
    awayTimeoutSec: isNum(state.awayTimeoutSec) ? state.awayTimeoutSec : 120,
    snapshot: state.usage ? toSnapshot(state.usage, now) : null,
    activity: normalizeActivity(state.activity),
    events,
    stopPending: state.stopPending === true,
  };
}

const asSet = (d) => (d instanceof Set ? d : new Set(Array.isArray(d) ? d : []));

/** Eventos aún sin atender (no descartados en el reloj). */
export function pending(events, dismissed) {
  const d = asSet(dismissed);
  return (events || []).filter((e) => e && !d.has(e.id));
}

/**
 * Siguiente evento a mostrar. Primero los que esperan respuesta (perm/ask), el más antiguo primero porque
 * caduca antes; después los `done`, el más reciente primero. null si no queda ninguno.
 */
export function nextScreen(events, dismissed) {
  const list = pending(events, dismissed);
  const blocking = list.filter(isBlocking).sort((a, b) => a.ts - b.ts);
  if (blocking.length) return blocking[0];
  const done = list.filter((e) => e.kind === 'done').sort((a, b) => b.ts - a.ts);
  return done[0] || null;
}

/**
 * Body de POST /v1/answer (§9.2), o null si la entrada no es válida.
 * perm: input = 'allow' | 'deny' | 'allow_always'. ask: input = array con la etiqueta elegida de cada pregunta.
 * done: sin input.
 */
export function formatAnswer(event, input) {
  if (!event || !isStr(event.id) || !ID_RE.test(event.id)) return null;
  if (event.kind === 'perm') {
    if (input === 'allow' || input === 'deny') return { id: event.id, decision: input };
    if (input === 'allow_always' && event.canAlways) return { id: event.id, decision: 'allow_always' };
    return null;
  }
  if (event.kind === 'ask') {
    if (!Array.isArray(input) || !Array.isArray(event.questions) || input.length !== event.questions.length) return null;
    const answers = {};
    for (let i = 0; i < input.length; i++) {
      if (!event.questions[i].options.includes(input[i])) return null;
      answers[event.questions[i].question] = input[i];
    }
    return { id: event.id, answers };
  }
  if (event.kind === 'done') {
    if (input === null || input === undefined) return { id: event.id, dismiss: true };
    if (!event.canReply || !isStr(input)) return null;
    const t = input.trim();
    // eslint-disable-next-line no-control-regex
    if (!t || t.length > REPLY_MAX || /[\u0000-\u001f\u007f]/.test(t)) return null;
    return { id: event.id, reply: t };
  }
  return null;
}

/** Texto de la pastilla de avisos. */
export function pillText(n) {
  if (!n) return 'Sin avisos';
  return n + (n === 1 ? ' aviso pendiente' : ' avisos pendientes');
}

/** Textos de Inicio: «24 %», «Sesión · 13:05», «Semana 41 % · jue 18:40». */
export function homeTexts(snap, now = Date.now()) {
  const s = snap && snap.session;
  const k = snap && snap.week;
  const at = (w) => (w && w.resetsAt ? ' · ' + formatReset(w.resetsAt, now) : '');
  return {
    big: s ? Math.round(s.usedPct) + ' %' : '--',
    session: s ? 'Sesión' + (s.resetsAt ? at(s) : ' · reiniciada') : 'Sesión · --',
    week: k ? 'Semana ' + Math.round(k.usedPct) + ' %' + (k.resetsAt ? at(k) : ' · reiniciada') : 'Semana --',
  };
}

/** Recorta con «…» si pasa de `max` caracteres. */
export function truncate(text, max) {
  const t = String(text == null ? '' : text);
  return t.length <= max ? t : t.slice(0, Math.max(0, max - 1)).trimEnd() + '…';
}

/** Parte un texto en páginas de como mucho `size` caracteres, cortando en espacios o saltos si puede. */
export function paginate(text, size) {
  const t = String(text == null ? '' : text).replace(/\s+$/, '');
  if (!t) return [''];
  const pages = [];
  let rest = t;
  while (rest.length > size) {
    let cut = rest.lastIndexOf(' ', size);
    const nl = rest.lastIndexOf('\n', size);
    if (nl > cut) cut = nl;
    if (cut < size * 0.5) cut = size;
    pages.push(rest.slice(0, cut).trimEnd());
    rest = rest.slice(cut).replace(/^\s+/, '');
  }
  if (rest) pages.push(rest);
  return pages;
}

/** «hace 1 min» a partir de ts (segundos o milisegundos). */
export function ago(ts, now = Date.now()) {
  if (!isNum(ts) || ts <= 0) return '';
  const t = ts < 1e12 ? ts * 1000 : ts;
  const m = Math.floor((now - t) / 60000);
  if (m < 1) return 'ahora';
  if (m < 60) return 'hace ' + m + ' min';
  const h = Math.floor(m / 60);
  if (h < 24) return 'hace ' + h + ' h';
  return 'hace ' + Math.floor(h / 24) + ' d';
}

/** Ids de `events` que no estaban en `knownIds` (array o Set). */
export function newEventIds(knownIds, events) {
  const k = asSet(knownIds);
  return (events || []).filter((e) => !k.has(e.id)).map((e) => e.id);
}

/**
 * Interpreta la respuesta del side service a GET_STATE.
 * @returns {{kind:'ok', view:object}|{kind:'config'|'network'|'auth'|'locked'|'nodata'|'error'}}
 */
export function interpretState(res, now = Date.now()) {
  if (!res || typeof res !== 'object') return { kind: 'network' };
  if (res.ok) {
    const view = stateToView(res.data, now);
    if (view) view.replies = normalizeReplies(res.replies);
    return view ? { kind: 'ok', view } : { kind: 'error' };
  }
  return { kind: failKind(res) };
}

/** Interpreta la respuesta a ANSWER o SET_AWAY: ok, o gone (404, el aviso ya no existe), invalid (400), etc. */
export function interpretAck(res) {
  if (!res || typeof res !== 'object') return { kind: 'network' };
  if (res.ok) return { kind: 'ok' };
  if ((res.status === 404 || res.status === 409) && res.error !== 'config') return { kind: 'gone' }; // 409: ya respondido
  if (res.status === 400) return { kind: 'invalid' };
  return { kind: failKind(res) };
}

function failKind(res) {
  if (res.error === 'config') return 'config';
  if (res.error === 'locked' || res.status === 429) return 'locked';
  if (res.status === 401) return 'auth';
  if (res.status === 404) return 'nodata';
  if (res.status === -1 || res.status === 0) return 'network';
  return 'error';
}
