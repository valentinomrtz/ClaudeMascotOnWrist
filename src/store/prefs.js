/**
 * Preferencias de TOW (contrato §5). Módulo ES sin dependencias.
 * Persistencia: localStorage bajo KEY. Todo acceso a storage va en try/catch.
 */

/** @typedef {'bars-h'|'bars-v'|'ring'} View */
/** @typedef {'system'|'light'|'dark'} Theme */
/** @typedef {{ x: number, y: number }} Pos */
/**
 * @typedef {Object} Prefs
 * @property {View} view
 * @property {Theme} theme
 * @property {string} sessionColor  #RRGGBB en mayúsculas
 * @property {string} weekColor     #RRGGBB en mayúsculas
 * @property {number} pollSec       entero 10..600
 * @property {'24h'|'12h'} clock
 * @property {boolean} countdown
 * @property {boolean} alwaysOnTop
 * @property {number} notifyThreshold  0 o entero 50..100
 * @property {Pos|null} pos
 */

export const KEY = 'tow.prefs.v1';

/** @type {Readonly<Prefs>} */
export const DEFAULT_PREFS = Object.freeze({
  view: 'bars-h',
  theme: 'system',
  sessionColor: '#D97757',
  weekColor: '#6B8AFD',
  pollSec: 60,
  clock: '24h',
  countdown: true,
  alwaysOnTop: true,
  notifyThreshold: 90,
  pos: null,
});

/** Marca interna de valor no válido. */
const INVALID = Symbol('invalid');

const isPlainObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const isInt = (v) => typeof v === 'number' && Number.isInteger(v);
const oneOf = (list) => (v) => (list.includes(v) ? v : INVALID);
const bool = (v) => (typeof v === 'boolean' ? v : INVALID);
const hexColor = (v) =>
  typeof v === 'string' && /^#[0-9a-fA-F]{6}$/.test(v) ? v.toUpperCase() : INVALID;

/** Validador por campo: devuelve el valor normalizado o INVALID. */
const FIELDS = {
  view: oneOf(['bars-h', 'bars-v', 'ring']),
  theme: oneOf(['system', 'light', 'dark']),
  sessionColor: hexColor,
  weekColor: hexColor,
  pollSec: (v) => (isInt(v) && v >= 10 && v <= 600 ? v : INVALID),
  clock: oneOf(['24h', '12h']),
  countdown: bool,
  alwaysOnTop: bool,
  notifyThreshold: (v) => (isInt(v) && (v === 0 || (v >= 50 && v <= 100)) ? v : INVALID),
  // Enteros con signo: en multimonitor las coordenadas pueden ser negativas.
  pos: (v) => {
    if (v === null) return null;
    if (isPlainObject(v) && isInt(v.x) && isInt(v.y)) return { x: v.x, y: v.y };
    return INVALID;
  },
};

const KEYS = Object.keys(FIELDS);

/**
 * Valida un objeto de preferencias completo. Cada campo no válido (o ausente)
 * vuelve a su valor por defecto. Función pura: devuelve siempre un objeto nuevo.
 * @param {unknown} obj
 * @returns {Prefs}
 */
export function sanitizePrefs(obj) {
  const src = isPlainObject(obj) ? obj : {};
  const out = {};
  for (const k of KEYS) {
    const v = FIELDS[k](src[k]);
    out[k] = v === INVALID ? DEFAULT_PREFS[k] : v;
  }
  return out;
}

/** Solo los campos válidos de un parcial; los inválidos se ignoran (se conserva el valor actual). */
function validPatch(partial) {
  const patch = {};
  if (!isPlainObject(partial)) return patch;
  for (const k of KEYS) {
    if (!Object.prototype.hasOwnProperty.call(partial, k)) continue;
    const v = FIELDS[k](partial[k]);
    if (v !== INVALID) patch[k] = v;
  }
  return patch;
}

function defaultStorage() {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined; // acceso bloqueado (p. ej. datos de sitio deshabilitados)
  }
}

/**
 * Lee las preferencias guardadas. Si no hay nada, o falla el acceso, o el JSON
 * está roto, devuelve los valores por defecto.
 * @param {{ getItem(key: string): string | null } | undefined} [storage]
 * @returns {Prefs}
 */
export function loadPrefs(storage = defaultStorage()) {
  try {
    const raw = storage ? storage.getItem(KEY) : null;
    return sanitizePrefs(raw == null ? null : JSON.parse(raw));
  } catch {
    return sanitizePrefs(null);
  }
}

/** Suscriptores locales de esta ventana. */
const listeners = new Set();
/** Ventana donde está instalado el listener de `storage`, o null. */
let winRef = null;

function notify(prefs) {
  for (const fn of [...listeners]) fn(sanitizePrefs(prefs));
}

/** Evento `storage` de la otra ventana (mismo origen). */
function onStorage(e) {
  if (e && e.key !== KEY && e.key !== null) return; // null = storage.clear()
  notify(loadPrefs(e?.storageArea));
}

function attachStorage() {
  const win = globalThis.window;
  if (winRef || !win || typeof win.addEventListener !== 'function') return;
  win.addEventListener('storage', onStorage);
  winRef = win;
}

function detachStorage() {
  if (!winRef) return;
  if (typeof winRef.removeEventListener === 'function') winRef.removeEventListener('storage', onStorage);
  winRef = null;
}

/**
 * Fusiona un parcial con las preferencias actuales, valida, guarda y notifica
 * a los suscriptores locales. Los campos inválidos del parcial se ignoran.
 * Si el storage falla, los cambios siguen vigentes en memoria.
 * @param {Partial<Prefs>} partial
 * @param {{ getItem(k: string): string | null, setItem(k: string, v: string): void } | undefined} [storage]
 * @returns {Prefs} preferencias completas resultantes
 */
export function savePrefs(partial, storage = defaultStorage()) {
  const full = sanitizePrefs({ ...loadPrefs(storage), ...validPatch(partial) });
  try {
    storage?.setItem(KEY, JSON.stringify(full));
  } catch {
    // sin persistencia: se continúa en memoria
  }
  notify(full);
  return full;
}

/**
 * Suscribe a cambios de preferencias: los de esta ventana (savePrefs) y los de
 * otra ventana del mismo origen (evento `storage`).
 * @param {(prefs: Prefs) => void} cb
 * @returns {() => void} función para desuscribirse
 */
export function onPrefsChange(cb) {
  if (typeof cb !== 'function') return () => {};
  const entry = (prefs) => cb(prefs);
  listeners.add(entry);
  attachStorage();
  let active = true;
  return () => {
    if (!active) return;
    active = false;
    listeners.delete(entry);
    if (listeners.size === 0) detachStorage();
  };
}
