import { loadPrefs, savePrefs, onPrefsChange, DEFAULT_PREFS } from '../store/prefs.js';
import { applyTheme } from './theme.js';

const invoke = globalThis.__TAURI__?.core?.invoke ?? (async () => { throw new Error('Tauri no disponible'); });
const root = document.getElementById('settings');
const HEX = /^#[0-9a-fA-F]{6}$/;

/** Crea un elemento con atributos y hijos (texto siempre como textContent). */
function el(tag, attrs = {}, ...kids) {
  const n = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'class') n.className = v;
    else if (k.startsWith('on')) n.addEventListener(k.slice(2), v);
    else if (v === true) n.setAttribute(k, '');
    else if (v !== false && v != null) n.setAttribute(k, v);
  }
  for (const c of kids) n.append(c);
  return n;
}

const refs = {};
const field = (label, control) => el('div', { class: 'field' }, el('span', { class: 'lbl' }, label), control);

function segmented(name, options, onPick) {
  const wrap = el('div', { class: 'seg', role: 'radiogroup' });
  for (const [value, text] of options) {
    const input = el('input', { type: 'radio', name, value, onchange: () => onPick(value) });
    wrap.append(el('label', {}, input, text));
  }
  refs[name] = wrap;
  return wrap;
}

function colorField(key) {
  const picker = el('input', { type: 'color', 'aria-label': 'Selector de color' });
  const hex = el('input', { type: 'text', maxlength: '7', spellcheck: 'false', 'aria-label': 'Color en hexadecimal' });
  const reset = el('button', { type: 'button' }, 'Restablecer');
  picker.addEventListener('input', () => { hex.value = picker.value.toUpperCase(); savePrefs({ [key]: picker.value.toUpperCase() }); });
  hex.addEventListener('input', () => {
    const v = hex.value.startsWith('#') ? hex.value : `#${hex.value}`;
    if (HEX.test(v)) { picker.value = v; savePrefs({ [key]: v.toUpperCase() }); }
  });
  reset.addEventListener('click', () => savePrefs({ [key]: DEFAULT_PREFS[key] }));
  refs[key] = { picker, hex };
  return el('div', { class: 'color' }, picker, hex, reset);
}

const thresholdSel = el('select', { 'aria-label': 'Umbral de aviso', onchange: (e) => savePrefs({ notifyThreshold: Number(e.target.value) }) },
  el('option', { value: '0' }, 'Desactivado'),
  ...[50, 60, 70, 80, 90, 95, 100].map((n) => el('option', { value: String(n) }, `${n} %`)));
const pollInput = el('input', {
  type: 'number', min: '10', max: '600', step: '5', 'aria-label': 'Intervalo en segundos',
  onchange: (e) => savePrefs({ pollSec: Number(e.target.value) }),
});
const countdown = el('input', { type: 'checkbox', onchange: (e) => savePrefs({ countdown: e.target.checked }) });
const onTop = el('input', { type: 'checkbox', onchange: (e) => savePrefs({ alwaysOnTop: e.target.checked }) });

const connStatus = el('div', { class: 'conn' });
const connError = el('div', { class: 'err', role: 'alert' });
const connActions = el('div', { class: 'actions' });
const confirmBox = el('div', { class: 'confirm', hidden: true });

const shareToggle = el('input', { type: 'checkbox', 'aria-label': 'Compartir con el reloj' });
const shareToggleRow = el('label', { class: 'check' }, shareToggle, 'Compartir mis % de uso con el reloj');
const shareConfirm = el('div', { class: 'confirm', hidden: true });
const shareInfo = el('div', { class: 'conn' });
const shareError = el('div', { class: 'err', role: 'alert' });
const shareActions = el('div', { class: 'actions' });

const remoteInfo = el('div', { class: 'conn' });
const remoteConfirm = el('div', { class: 'confirm', hidden: true });
const remoteError = el('div', { class: 'err', role: 'alert' });
const remoteActions = el('div', { class: 'actions' });
const awayToggle = el('input', { type: 'checkbox', 'aria-label': 'Modo fuera' });
const awayTimeoutSel = el('select', { 'aria-label': 'Tiempo de espera' },
  ...[60, 120, 300].map((n) => el('option', { value: String(n) }, `${n} s`)));

function section(title, ...kids) {
  return el('section', {}, el('h2', {}, title), ...kids);
}

root.append(
  section('Vista',
    field('Vista', segmented('view', [['bars-h', 'Barras'], ['bars-v', 'Vertical'], ['ring', 'Anillo']], (v) => savePrefs({ view: v }))),
    field('Tema', segmented('theme', [['system', 'Sistema'], ['light', 'Claro'], ['dark', 'Oscuro']], (v) => savePrefs({ theme: v }))),
    field('Color de sesión', colorField('sessionColor')),
    field('Color semanal', colorField('weekColor')),
  ),
  section('Datos y avisos',
    field('Intervalo (s)', pollInput),
    field('Formato de hora', segmented('clock', [['24h', '24 h'], ['12h', '12 h']], (v) => savePrefs({ clock: v }))),
    field('Cuenta atrás', el('label', { class: 'check' }, countdown, 'Mostrar tiempo restante')),
    field('Siempre visible', el('label', { class: 'check' }, onTop, 'Sobre otras ventanas')),
    field('Avisar al llegar a', thresholdSel),
  ),
  section('Conexión con Claude Code', connStatus, confirmBox, connError, connActions),
  section('Compartir con el reloj', shareToggleRow, shareConfirm, shareInfo, shareError, shareActions),
  section('Responder desde el reloj',
    remoteInfo, remoteConfirm, remoteActions,
    field('Modo fuera', el('label', { class: 'check' }, awayToggle, 'Contestar a Claude Code en el reloj')),
    field('Tiempo de espera', awayTimeoutSel),
    remoteError,
  ),
  el('footer', { class: 'muted' }, 'TokenUsageWidget no está afiliado con Anthropic.'),
);

function showPrefs(p) {
  for (const name of ['view', 'theme', 'clock']) {
    refs[name].querySelectorAll('input').forEach((i) => { i.checked = i.value === p[name]; });
  }
  for (const key of ['sessionColor', 'weekColor']) {
    refs[key].picker.value = p[key].toLowerCase();
    if (document.activeElement !== refs[key].hex) refs[key].hex.value = p[key].toUpperCase();
  }
  if (document.activeElement !== pollInput) pollInput.value = String(p.pollSec);
  countdown.checked = p.countdown;
  onTop.checked = p.alwaysOnTop;
  thresholdSel.value = String(p.notifyThreshold);
}

let prefs = loadPrefs();
showPrefs(prefs);
applyTheme(prefs);
onPrefsChange((p) => { prefs = p; applyTheme(p); showPrefs(p); });

// ---- Conexión ----
let status = null;
let busy = false;

function renderConn() {
  connStatus.replaceChildren();
  connActions.replaceChildren();
  if (!status) {
    connStatus.append(el('span', { class: 'muted' }, 'Comprobando…'));
    return;
  }
  connStatus.append(el('div', {}, status.installed ? 'Conectado: TOW está en tu status line.' : 'No conectado.'));
  if (status.settingsPath) connStatus.append(el('div', { class: 'muted path' }, status.settingsPath));
  if (status.installed) {
    connStatus.append(el('div', { class: 'muted' }, status.previous
      ? 'Tu status line anterior se sigue mostrando (encadenada).'
      : 'No había una status line previa.'));
    connActions.append(el('button', { type: 'button', disabled: busy, onclick: () => run('statusline_uninstall') }, 'Desconectar'));
  } else {
    connActions.append(el('button', { type: 'button', disabled: busy, onclick: askConfirm }, 'Conectar'));
  }
}

function askConfirm() {
  confirmBox.replaceChildren(
    el('div', {}, 'TOW añadirá una status line a tu settings.json de Claude Code. Se crea una copia de seguridad y tu status line actual, si la tienes, se seguirá mostrando.'),
    el('div', { class: 'actions' },
      el('button', { type: 'button', onclick: () => { confirmBox.hidden = true; run('statusline_install'); } }, 'Continuar'),
      el('button', { type: 'button', onclick: () => { confirmBox.hidden = true; } }, 'Cancelar')),
  );
  confirmBox.hidden = false;
}

async function run(cmd) {
  busy = true; connError.textContent = ''; renderConn();
  try { status = await invoke(cmd); } catch (e) { connError.textContent = `Error: ${e?.message ?? e}`; }
  busy = false;
  if (cmd === 'statusline_status') return renderConn();
  try { status = await invoke('statusline_status'); } catch { /* se mantiene el último estado */ }
  renderConn();
}

renderConn();
run('statusline_status');

// ---- Compartir con el reloj ----
let share = null;
let shareBusy = false;

function renderShare() {
  shareInfo.replaceChildren();
  shareActions.replaceChildren();
  shareToggle.disabled = shareBusy || !share;
  shareToggle.checked = !!share?.enabled;
  if (!share?.enabled) return;
  if (share.addresses.length === 0) {
    shareInfo.append(el('div', { class: 'muted' }, 'No se encontró ninguna dirección de red local.'));
  }
  for (const ip of share.addresses) shareInfo.append(el('div', {}, `Dirección: ${ip}:${share.port}`));
  shareInfo.append(el('div', {}, 'Código: ', el('span', { class: 'code' }, share.token)));
  shareActions.append(el('button', { type: 'button', disabled: shareBusy, onclick: () => runShare('share_regenerate_token') }, 'Generar código nuevo'));
}

async function runShare(cmd) {
  shareBusy = true; shareError.textContent = ''; renderShare();
  try { share = await invoke(cmd); } catch (e) { shareError.textContent = `Error: ${e?.message ?? e}`; }
  shareBusy = false;
  renderShare();
  // Desactivar Compartir apaga también el modo Fuera.
  if (cmd !== 'share_status') runRemote('remote_status');
}

shareToggle.addEventListener('change', () => {
  if (!shareToggle.checked) { shareConfirm.hidden = true; runShare('share_disable'); return; }
  shareToggle.checked = false; // hasta que se confirme
  const port = share?.port ?? 47615;
  shareConfirm.replaceChildren(
    el('div', {}, `TOW abrirá el puerto ${port} en tu red local para que la app del reloj lea tus % de uso. Windows puede pedirte permiso en el firewall: acepta solo para redes privadas.`),
    el('div', { class: 'actions' },
      el('button', { type: 'button', onclick: () => { shareConfirm.hidden = true; runShare('share_enable'); } }, 'Activar'),
      el('button', { type: 'button', onclick: () => { shareConfirm.hidden = true; } }, 'Cancelar')),
  );
  shareConfirm.hidden = false;
});

renderShare();
runShare('share_status');

// ---- Responder desde el reloj ----
let remote = null;
let remoteBusy = false;

function renderRemote() {
  remoteInfo.replaceChildren();
  remoteActions.replaceChildren();
  awayToggle.disabled = remoteBusy || !remote;
  awayTimeoutSel.disabled = remoteBusy || !remote;
  if (!remote) {
    remoteInfo.append(el('span', { class: 'muted' }, 'Comprobando…'));
    return;
  }
  remoteInfo.append(el('div', {}, remote.hooksInstalled
    ? 'Hooks conectados: con el Modo fuera activado, los permisos y preguntas de Claude Code llegan al reloj.'
    : 'Hooks no conectados.'));
  remoteActions.append(remote.hooksInstalled
    ? el('button', { type: 'button', disabled: remoteBusy, onclick: () => runRemote('remote_uninstall') }, 'Desconectar hooks')
    : el('button', { type: 'button', disabled: remoteBusy, onclick: askRemoteConfirm }, 'Conectar hooks'));
  awayToggle.checked = !!remote.away;
  const sec = String(remote.awayTimeoutSec);
  if (![...awayTimeoutSel.options].some((o) => o.value === sec)) {
    awayTimeoutSel.append(el('option', { value: sec }, `${sec} s`));
  }
  awayTimeoutSel.value = sec;
}

function askRemoteConfirm() {
  remoteConfirm.replaceChildren(
    el('div', {}, 'TOW añadirá hooks a tu settings.json de Claude Code. Solo actúan con el Modo fuera activado; si no respondes en el reloj, verás el diálogo normal.'),
    el('div', { class: 'actions' },
      el('button', { type: 'button', onclick: () => { remoteConfirm.hidden = true; runRemote('remote_install'); } }, 'Continuar'),
      el('button', { type: 'button', onclick: () => { remoteConfirm.hidden = true; } }, 'Cancelar')),
  );
  remoteConfirm.hidden = false;
}

async function runRemote(cmd, args) {
  remoteBusy = true; remoteError.textContent = ''; renderRemote();
  try { remote = await invoke(cmd, args); } catch (e) { remoteError.textContent = `Error: ${e?.message ?? e}`; }
  remoteBusy = false;
  if (cmd !== 'remote_status') {
    try { remote = await invoke('remote_status'); } catch { /* se mantiene el último estado */ }
  }
  renderRemote();
}

awayToggle.addEventListener('change', () => runRemote('set_away', { away: awayToggle.checked }));
awayTimeoutSel.addEventListener('change', () => runRemote('set_away_timeout', { sec: Number(awayTimeoutSel.value) }));

// Cambios desde el reloj o desde la bandeja.
globalThis.__TAURI__?.event?.listen?.('tow://remote', () => { if (!remoteBusy) runRemote('remote_status'); });

renderRemote();
runRemote('remote_status');
