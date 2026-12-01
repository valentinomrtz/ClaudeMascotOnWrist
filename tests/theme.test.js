import { test, describe } from 'node:test';
import assert from 'node:assert/strict';
import { resolveTheme, applyTheme } from '../src/ui/theme.js';
import { DEFAULT_PREFS } from '../src/store/prefs.js';

/** Elemento raíz falso con atributos y style.setProperty. */
function fakeRoot() {
  const attrs = {};
  const props = {};
  return {
    attrs,
    props,
    setAttribute(k, v) { attrs[k] = String(v); },
    getAttribute(k) { return attrs[k] ?? null; },
    style: { setProperty(k, v) { props[k] = v; } },
  };
}

/** Document falso con matchMedia controlable. */
function fakeDoc({ dark = false, withMatchMedia = true } = {}) {
  const mql = {
    matches: dark,
    query: null,
    listeners: new Set(),
    addEventListener(type, fn) { if (type === 'change') this.listeners.add(fn); },
    removeEventListener(type, fn) { if (type === 'change') this.listeners.delete(fn); },
    emit(matches) {
      this.matches = matches;
      for (const fn of [...this.listeners]) fn({ matches });
    },
  };
  const defaultView = withMatchMedia
    ? { matchMedia(q) { mql.query = q; return mql; } }
    : {};
  return { documentElement: fakeRoot(), defaultView, mql };
}

describe('resolveTheme', () => {
  test('light y dark se devuelven tal cual, sin mirar el sistema', () => {
    assert.equal(resolveTheme('light', true), 'light');
    assert.equal(resolveTheme('dark', false), 'dark');
  });

  test('system sigue prefers-color-scheme', () => {
    assert.equal(resolveTheme('system', true), 'dark');
    assert.equal(resolveTheme('system', false), 'light');
  });

  test('un valor desconocido se trata como system', () => {
    assert.equal(resolveTheme('auto', true), 'dark');
    assert.equal(resolveTheme(undefined, false), 'light');
  });
});

describe('applyTheme', () => {
  test('fija data-theme, --session y --week en documentElement', () => {
    const doc = fakeDoc();
    const out = applyTheme({ ...DEFAULT_PREFS, theme: 'dark', sessionColor: '#aaaaaa', weekColor: '#bbbbbb' }, doc);
    assert.equal(out, 'dark');
    assert.equal(doc.documentElement.attrs['data-theme'], 'dark');
    assert.equal(doc.documentElement.props['--session'], '#AAAAAA');
    assert.equal(doc.documentElement.props['--week'], '#BBBBBB');
  });

  test('theme light no consulta matchMedia ni deja escucha', () => {
    const doc = fakeDoc({ dark: true });
    const out = applyTheme({ ...DEFAULT_PREFS, theme: 'light' }, doc);
    assert.equal(out, 'light');
    assert.equal(doc.documentElement.attrs['data-theme'], 'light');
    assert.equal(doc.mql.query, null);
    assert.equal(doc.mql.listeners.size, 0);
  });

  test('theme system resuelve con matchMedia y escucha cambios', () => {
    const doc = fakeDoc({ dark: true });
    applyTheme({ ...DEFAULT_PREFS, theme: 'system' }, doc);
    assert.equal(doc.mql.query, '(prefers-color-scheme: dark)');
    assert.equal(doc.documentElement.attrs['data-theme'], 'dark');
    assert.equal(doc.mql.listeners.size, 1);

    doc.mql.emit(false);
    assert.equal(doc.documentElement.attrs['data-theme'], 'light');
    doc.mql.emit(true);
    assert.equal(doc.documentElement.attrs['data-theme'], 'dark');
  });

  test('llamadas repetidas no acumulan listeners de matchMedia', () => {
    const doc = fakeDoc({ dark: false });
    applyTheme({ ...DEFAULT_PREFS, theme: 'system' }, doc);
    applyTheme({ ...DEFAULT_PREFS, theme: 'system', sessionColor: '#111111' }, doc);
    applyTheme({ ...DEFAULT_PREFS, theme: 'system' }, doc);
    assert.equal(doc.mql.listeners.size, 1);
  });

  test('pasar de system a light retira la escucha', () => {
    const doc = fakeDoc({ dark: false });
    applyTheme({ ...DEFAULT_PREFS, theme: 'system' }, doc);
    assert.equal(doc.mql.listeners.size, 1);
    applyTheme({ ...DEFAULT_PREFS, theme: 'light' }, doc);
    assert.equal(doc.mql.listeners.size, 0);
  });

  test('una escucha antigua ya retirada no vuelve a pintar', () => {
    const doc = fakeDoc({ dark: false });
    applyTheme({ ...DEFAULT_PREFS, theme: 'system' }, doc);
    applyTheme({ ...DEFAULT_PREFS, theme: 'dark' }, doc);
    doc.mql.emit(false);
    assert.equal(doc.documentElement.attrs['data-theme'], 'dark');
  });

  test('sin matchMedia en system cae a light sin lanzar', () => {
    const doc = fakeDoc({ withMatchMedia: false });
    const out = applyTheme({ ...DEFAULT_PREFS, theme: 'system' }, doc);
    assert.equal(out, 'light');
    assert.equal(doc.documentElement.attrs['data-theme'], 'light');
  });

  test('prefs sin sanear se sustituyen por valores válidos', () => {
    const doc = fakeDoc();
    applyTheme({ theme: 'neon', sessionColor: 'rojo' }, doc);
    assert.equal(doc.documentElement.attrs['data-theme'], 'light');
    assert.equal(doc.documentElement.props['--session'], DEFAULT_PREFS.sessionColor);
    assert.equal(doc.documentElement.props['--week'], DEFAULT_PREFS.weekColor);
  });
});
