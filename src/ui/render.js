/**
 * Render puro del widget: devuelve strings de HTML/SVG a partir de
 * (snapshot, prefs, now). Sin acceso al DOM, testeable en Node.
 * Las barras son SVG con atributos (sin estilos en línea); los colores
 * vienen de las clases definidas en theme.css.
 */
import { formatReset, formatCountdown } from '../scheduler/time.js';

export const WARN_PCT = 80;
export const CRIT_PCT = 95;

/** Escapa texto para HTML/SVG (contenido y atributos). */
export function esc(v) {
  return String(v ?? '').replace(/[&<>"']/g, (c) => (
    { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]
  ));
}

const KINDS = [
  { key: 'session', label: 'Sesión' },
  { key: 'week', label: 'Semana' },
];

/** Nivel de aviso: '', 'warn' o 'crit'. */
export function levelOf(pct) {
  return pct >= CRIT_PCT ? 'crit' : pct >= WARN_PCT ? 'warn' : '';
}

/**
 * Normaliza una ventana a lo que necesita la UI.
 * @returns {{absent:boolean, reset:boolean, pct:number, limit:boolean, level:string, resetsAt:string|null}}
 */
function info(win) {
  if (!win) return { absent: true, reset: false, pct: 0, limit: false, level: '', resetsAt: null };
  const raw = Number(win.usedPct);
  const reset = win.resetsAt == null;
  const pct = reset ? 0 : Math.min(100, Math.max(0, Number.isFinite(raw) ? raw : 0));
  return { absent: false, reset, pct, limit: pct >= 100, level: levelOf(pct), resetsAt: win.resetsAt };
}

function pctText(i) {
  return i.absent ? '—' : `${Math.round(i.pct)} %`;
}

/** Partes del texto de reinicio: [cabecera, cuenta atrás]. `short` omite "Reinicio". */
function resetParts(i, prefs, now, short = false) {
  if (i.absent) return ['', ''];
  if (i.reset) return ['reiniciado', ''];
  const cd = prefs.countdown ? formatCountdown(i.resetsAt, now) : '';
  const head = i.limit ? 'Límite alcanzado' : `${short ? '' : 'Reinicio '}${formatReset(i.resetsAt, prefs.clock, now)}`.trim();
  return [head, cd];
}

function resetText(i, prefs, now) {
  const [head, cd] = resetParts(i, prefs, now);
  return cd ? `${head} · ${cd}` : head;
}

function aria(label, i) {
  const base = `role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-label="${esc(label)}"`;
  if (i.absent) return `${base} aria-valuetext="sin datos"`;
  return `${base} aria-valuenow="${Math.round(i.pct)}"`;
}

function cls(...parts) {
  return parts.filter(Boolean).join(' ');
}

function hBar(kind, label, i) {
  return `<svg class="${cls('bar', i.level)}" data-win="${kind}" width="100%" height="5" ${aria(label, i)}>`
    + `<rect class="track" width="100%" height="5" rx="2.5"/>`
    + (i.pct > 0 ? `<rect class="${cls('fill', kind)}" width="${i.pct}%" height="5" rx="2.5"/>` : '')
    + `</svg>`;
}

function vBar(kind, label, i) {
  return `<svg class="${cls('bar', 'v', i.level)}" data-win="${kind}" width="5" height="100%" ${aria(label, i)}>`
    + `<rect class="track" width="5" height="100%" rx="2.5"/>`
    + (i.pct > 0 ? `<rect class="${cls('fill', kind)}" y="${100 - i.pct}%" width="5" height="${i.pct}%" rx="2.5"/>` : '')
    + `</svg>`;
}

function vSub(i, prefs, now) {
  const [head, cd] = resetParts(i, prefs, now, true);
  // En columna estrecha, con el límite alcanzado se omite la cuenta atrás.
  if (i.limit) return esc(head).replace(' ', '<br>');
  return esc(head) + (cd && !i.limit ? `<br>${esc(cd)}` : '');
}

/**
 * Barras. 'h': dos filas; 'v': dos columnas.
 * @param {object} snapshot UsageSnapshot
 * @param {object} prefs
 * @param {number} now epoch ms
 * @param {'h'|'v'} [orientation]
 */
export function renderBars(snapshot, prefs, now, orientation = 'h') {
  const vertical = orientation === 'v';
  const items = KINDS.map(({ key, label }) => {
    const i = info(snapshot?.[key]);
    const ariaLabel = `${label} ${i.absent ? 'sin datos' : pctText(i)}`;
    if (vertical) {
      return `<div class="col"><span class="label">${esc(label)}</span>`
        + `<div class="vbar">${vBar(key, ariaLabel, i)}</div>`
        + `<span class="${cls('num', 'pct', i.level)}">${esc(pctText(i))}</span>`
        + `<span class="muted sub">${vSub(i, prefs, now)}</span></div>`;
    }
    const muted = esc(resetText(i, prefs, now));
    return `<div class="row"><span class="label">${esc(label)}</span>`
      + hBar(key, ariaLabel, i)
      + `<span class="${cls('num', 'pct', i.level)}">${esc(pctText(i))}</span>`
      + `<span class="muted sub">${muted}</span></div>`;
  });
  return `<div class="${vertical ? 'bars-v' : 'bars-h'}">${items.join('')}</div>`;
}

const RING = { session: { r: 32, sw: 7 }, week: { r: 43, sw: 7 } };

function arc(kind, label, i) {
  const { r, sw } = RING[kind];
  const c = 2 * Math.PI * r;
  const len = (c * i.pct) / 100;
  const track = `<circle class="track" cx="50" cy="50" r="${r}" fill="none" stroke-width="${sw}"/>`;
  const fill = `<circle class="${cls('arc', kind, i.level)}" data-win="${kind}" cx="50" cy="50" r="${r}" fill="none"`
    + ` stroke-width="${sw}" stroke-linecap="round" stroke-dasharray="${len.toFixed(2)} ${c.toFixed(2)}"`
    + ` transform="rotate(-90 50 50)" ${aria(label, i)}/>`;
  // Con 0 % un trazo redondo dejaría un punto: se omite el arco.
  return track + (i.pct > 0 ? fill : `<circle class="arc-empty" data-win="${kind}" cx="50" cy="50" r="${r}" fill="none" ${aria(label, i)}/>`);
}

/** Anillo concéntrico: semanal fuera, sesión dentro, % de sesión al centro. */
export function renderRing(snapshot, prefs, now) {
  const s = info(snapshot?.session);
  const w = info(snapshot?.week);
  const sLabel = `Sesión ${s.absent ? 'sin datos' : pctText(s)}`;
  const wLabel = `Semana ${w.absent ? 'sin datos' : pctText(w)}`;
  const tip = `Sesión: ${pctText(s)}${s.absent ? '' : ' · ' + resetText(s, prefs, now)}\n`
    + `Semana: ${pctText(w)}${w.absent ? '' : ' · ' + resetText(w, prefs, now)}`;
  const short = (i) => (i.absent ? '—' : i.reset ? 'reiniciado' : i.limit ? 'límite' : formatReset(i.resetsAt, prefs.clock, now));
  return `<div class="ring">`
    + `<svg viewBox="0 0 100 100" width="96" height="96"><title>${esc(tip)}</title>`
    + arc('week', wLabel, w) + arc('session', sLabel, s)
    + `<text class="${cls('center', 'num', s.level)}" x="50" y="50" text-anchor="middle" dominant-baseline="central">${esc(pctText(s))}</text>`
    + `</svg>`
    + `<div class="muted ring-foot"><span class="dot session"></span>${esc(short(s))}`
    + ` <span class="sep">·</span> <span class="dot week"></span>${esc(short(w))}</div></div>`;
}

function agoText(fetchedAt, now) {
  const t = Date.parse(fetchedAt ?? '');
  if (Number.isNaN(t)) return '';
  const min = Math.max(0, Math.floor((now - t) / 60000));
  if (min < 60) return `hace ${Math.max(1, min)} min`;
  return `hace ${Math.floor(min / 60)} h`;
}

/**
 * Estados F9. loading/no-data/not-installed devuelven el panel de estado;
 * stale devuelve solo el indicador discreto (se añade a los datos normales);
 * ok devuelve ''.
 */
export function renderState(snapshot, now = Date.now()) {
  switch (snapshot?.state ?? 'loading') {
    case 'loading':
      return `<div class="state"><span class="muted">Cargando…</span></div>`;
    case 'no-data':
      return `<div class="state"><span class="muted">Esperando datos de Claude Code</span></div>`;
    case 'not-installed':
      return `<div class="state"><span class="muted">Configura la conexión en Ajustes</span>`
        + `<button type="button" data-action="open-settings">Abrir ajustes</button></div>`;
    case 'stale': {
      const ago = agoText(snapshot.fetchedAt, now);
      return `<div class="stale muted">desactualizado${ago ? ' · ' + esc(ago) : ''}</div>`;
    }
    default:
      return '';
  }
}

/** Composición completa que pinta widget.js. */
export function renderWidget(snapshot, prefs, now = Date.now()) {
  const state = snapshot?.state ?? 'loading';
  if (state === 'loading' || state === 'no-data' || state === 'not-installed') return renderState(snapshot, now);
  const body = prefs.view === 'ring' ? renderRing(snapshot, prefs, now)
    : renderBars(snapshot, prefs, now, prefs.view === 'bars-v' ? 'v' : 'h');
  return body + renderState(snapshot, now);
}
