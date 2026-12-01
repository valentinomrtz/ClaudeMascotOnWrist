import { loadPrefs, savePrefs, onPrefsChange } from '../store/prefs.js';
import { applyTheme } from './theme.js';
import { createStatusLineProvider } from '../provider/index.js';
import { createScheduler } from '../scheduler/scheduler.js';
import { renderWidget } from './render.js';

const SIZES = { 'bars-h': [220, 90], 'bars-v': [140, 150], ring: [120, 132] };

const T = globalThis.__TAURI__;
const invoke = T?.core?.invoke ?? null;
const win = (() => { try { return T?.window?.getCurrentWindow?.() ?? null; } catch { return null; } })();
const safe = (fn) => { try { const r = fn(); if (r?.catch) r.catch(() => {}); } catch { /* sin Tauri */ } };

const root = document.getElementById('widget');
let prefs = loadPrefs();
let snapshot = { session: null, week: null, fetchedAt: null, stale: false, state: 'loading' };
let lastLevels = {};
let lastHtml = '';
let lastWinKey = '';

function paint() {
  const html = renderWidget(snapshot, prefs, Date.now());
  if (html === lastHtml) return;
  lastHtml = html;
  root.innerHTML = html;
  // El pulso solo se ve cuando una ventana cambia de nivel, no en cada repintado.
  const levels = {};
  root.querySelectorAll('[data-win]').forEach((el) => {
    const k = el.getAttribute('data-win');
    const lvl = el.classList.contains('crit') ? 'crit' : el.classList.contains('warn') ? 'warn' : '';
    levels[k] = lvl;
    if (lastLevels[k] === lvl) el.classList.add('still');
  });
  lastLevels = levels;
}

function applyWindow() {
  const [w, h] = SIZES[prefs.view] ?? SIZES['bars-h'];
  const key = `${prefs.view}|${prefs.alwaysOnTop}`;
  if (key === lastWinKey || !win || !T?.dpi) return;
  lastWinKey = key;
  safe(() => win.setSize(new T.dpi.LogicalSize(w, h)));
  safe(() => win.setAlwaysOnTop(!!prefs.alwaysOnTop));
}

function onPrefs(p) {
  const viewChanged = p.view !== prefs.view;
  prefs = p;
  applyTheme(p);
  if (viewChanged) lastHtml = '';
  applyWindow();
  paint();
}

applyTheme(prefs);
applyWindow();
paint();
onPrefsChange(onPrefs);

if (win && prefs.pos && T?.dpi) {
  safe(() => win.setPosition(new T.dpi.PhysicalPosition(prefs.pos.x, prefs.pos.y)));
}
if (win?.onMoved) {
  let timer = null;
  safe(() => win.onMoved(({ payload }) => {
    clearTimeout(timer);
    timer = setTimeout(() => savePrefs({ pos: { x: payload.x, y: payload.y } }), 500);
  }));
}

const openSettings = () => { if (invoke) safe(() => invoke('open_settings')); };

document.body.addEventListener('mousedown', (e) => {
  if (e.button !== 0 || e.target.closest('button')) return;
  if (win) safe(() => win.startDragging());
});
document.body.addEventListener('dblclick', (e) => { if (!e.target.closest('button')) openSettings(); });
document.body.addEventListener('contextmenu', (e) => { e.preventDefault(); openSettings(); });
root.addEventListener('click', (e) => {
  if (e.target.closest('[data-action="open-settings"]')) openSettings();
});

if (invoke) {
  const scheduler = createScheduler({
    provider: createStatusLineProvider(invoke),
    getPrefs: () => prefs,
    onSnapshot: (s) => { snapshot = s; paint(); },
    notify: (m) => invoke('notify', m),
  });
  scheduler.start();
}
