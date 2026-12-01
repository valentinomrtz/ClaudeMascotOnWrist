/**
 * Tema de la UI (contrato §6). Aplica data-theme, --session y --week en <html>.
 */
import { sanitizePrefs } from '../store/prefs.js';

const DARK_QUERY = '(prefers-color-scheme: dark)';

/** Suscripción activa a matchMedia; se sustituye en cada applyTheme (sin acumular). */
let active = null; // { mql, handler } | null

/**
 * Resuelve el tema efectivo. Función pura.
 * @param {'system'|'light'|'dark'|string} theme
 * @param {boolean} prefersDark
 * @returns {'light'|'dark'}
 */
export function resolveTheme(theme, prefersDark) {
  if (theme === 'light' || theme === 'dark') return theme;
  return prefersDark ? 'dark' : 'light';
}

function paint(root, prefs, prefersDark) {
  root.setAttribute('data-theme', resolveTheme(prefs.theme, prefersDark));
  root.style.setProperty('--session', prefs.sessionColor);
  root.style.setProperty('--week', prefs.weekColor);
}

function release() {
  if (!active) return;
  active.mql.removeEventListener('change', active.handler);
  active = null;
}

/**
 * Aplica el tema a `doc.documentElement`. Si el tema es 'system', escucha los
 * cambios de prefers-color-scheme; cada llamada sustituye la escucha anterior.
 * @param {object} prefs preferencias (se sanean antes de usarlas)
 * @param {Document | { documentElement: any, defaultView?: any }} [doc]
 * @returns {'light'|'dark'} tema resuelto
 */
export function applyTheme(prefs, doc = globalThis.document) {
  const p = sanitizePrefs(prefs);
  const root = doc.documentElement;
  const win = doc.defaultView ?? globalThis;

  release();

  if (p.theme === 'system' && typeof win.matchMedia === 'function') {
    const mql = win.matchMedia(DARK_QUERY);
    if (mql && typeof mql.addEventListener === 'function') {
      const handler = () => paint(root, p, mql.matches);
      mql.addEventListener('change', handler);
      active = { mql, handler };
      paint(root, p, mql.matches);
      return resolveTheme(p.theme, mql.matches);
    }
  }

  paint(root, p, false);
  return resolveTheme(p.theme, false);
}
