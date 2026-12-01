import { test } from 'node:test';
import assert from 'node:assert/strict';
import { renderBars, renderRing, renderState, renderWidget, esc } from '../src/ui/render.js';

const NOW = Date.parse('2026-01-01T12:00:00Z');
const iso = (min) => new Date(NOW + min * 60000).toISOString();
const prefs = { view: 'bars-h', clock: '24h', countdown: true };
const snap = (session, week, extra = {}) => ({ session, week, fetchedAt: iso(0), stale: false, state: 'ok', ...extra });
const normal = snap({ usedPct: 23.5, resetsAt: iso(125) }, { usedPct: 41, resetsAt: iso(3000) });

test('barras h: filas, %, reinicio y cuenta atrás', () => {
  const h = renderBars(normal, prefs, NOW, 'h');
  assert.match(h, /Sesión/); assert.match(h, /Semana/);
  assert.match(h, /class="num pct">24 %/);
  assert.match(h, /Reinicio \d\d:\d\d · 2 h 05 min/);
  assert.match(h, /fill session/); assert.match(h, /fill week/);
  assert.match(h, /class="muted sub"/);
});

test('barras sin cuenta atrás y en 12h', () => {
  const h = renderBars(normal, { ...prefs, countdown: false, clock: '12h' }, NOW, 'h');
  assert.doesNotMatch(h, /2 h 05/);
  assert.match(h, /Reinicio /);
});

test('barras verticales: dos columnas', () => {
  const v = renderBars(normal, prefs, NOW, 'v');
  assert.equal((v.match(/class="col"/g) || []).length, 2);
  assert.match(v, /bars-v/);
});

test('ventana ausente: guion', () => {
  const h = renderBars(snap(null, normal.week), prefs, NOW);
  assert.match(h, />—</);
  assert.match(h, /aria-valuetext="sin datos"/);
  assert.match(renderRing(snap(null, null), prefs, NOW), />—</);
});

test('ventana reiniciada: 0 % y "reiniciado"', () => {
  const h = renderBars(snap({ usedPct: 55, resetsAt: null }, normal.week), prefs, NOW);
  assert.match(h, />0 %</); assert.match(h, /reiniciado/);
  assert.match(h, /aria-valuenow="0"/);
});

test('límite alcanzado sustituye a la hora', () => {
  const h = renderBars(snap({ usedPct: 100, resetsAt: iso(30) }, normal.week), prefs, NOW);
  assert.match(h, /Límite alcanzado/);
  assert.doesNotMatch(h.split('Semana')[0], /Reinicio/);
});

test('warn >= 80 y crit >= 95', () => {
  const h = renderBars(snap({ usedPct: 80, resetsAt: iso(5) }, { usedPct: 96, resetsAt: iso(5) }), prefs, NOW);
  assert.match(h, /class="bar warn" data-win="session"/);
  assert.match(h, /class="bar crit" data-win="week"/);
  assert.doesNotMatch(renderBars(snap({ usedPct: 79, resetsAt: iso(5) }, null), prefs, NOW), /warn|crit/);
  assert.match(renderRing(snap({ usedPct: 85, resetsAt: iso(5) }, { usedPct: 99, resetsAt: iso(5) }), prefs, NOW), /arc session warn[\s\S]*arc week crit|arc week crit[\s\S]*arc session warn/);
});

test('accesibilidad: progressbar con valores', () => {
  for (const html of [renderBars(normal, prefs, NOW), renderRing(normal, prefs, NOW)]) {
    assert.equal((html.match(/role="progressbar"/g) || []).length, 2);
    assert.match(html, /aria-valuemin="0"/); assert.match(html, /aria-valuemax="100"/);
    assert.match(html, /aria-valuenow="24"/); assert.match(html, /aria-label="Semana 41 %"/);
  }
});

test('anillo: longitud de trazo proporcional al %', () => {
  const html = renderRing(snap({ usedPct: 25, resetsAt: iso(60) }, { usedPct: 50, resetsAt: iso(60) }), prefs, NOW);
  for (const [kind, pct] of [['session', 0.25], ['week', 0.5]]) {
    const m = html.match(new RegExp(`arc ${kind}[^>]*r="([\\d.]+)"[^>]*stroke-dasharray="([\\d.]+) ([\\d.]+)"`));
    assert.ok(m, kind);
    const circ = 2 * Math.PI * Number(m[1]);
    assert.ok(Math.abs(Number(m[3]) - circ) < 0.01);
    assert.ok(Math.abs(Number(m[2]) / circ - pct) < 0.001);
  }
  assert.match(html, /stroke-linecap="round"/);
  assert.match(html, /<title>[^<]*Sesión: 25 %/);
  assert.match(html, />25 %</);
});

test('estados F9', () => {
  const s = (state, extra) => ({ session: null, week: null, fetchedAt: null, stale: false, state, ...extra });
  assert.match(renderState(s('loading')), /Cargando…/);
  assert.match(renderState(s('no-data')), /Esperando datos de Claude Code/);
  const ni = renderState(s('not-installed'));
  assert.match(ni, /Configura la conexión en Ajustes/); assert.match(ni, /<button[^>]*data-action="open-settings"/);
  assert.equal(renderState(s('ok')), '');
  const st = renderState(s('stale', { fetchedAt: iso(-25) }), NOW);
  assert.match(st, /desactualizado · hace 25 min/);
  const full = renderWidget({ ...normal, state: 'stale', stale: true, fetchedAt: iso(-25) }, prefs, NOW);
  assert.match(full, /Reinicio/); assert.match(full, /desactualizado · hace 25 min/);
  assert.doesNotMatch(renderWidget(s('no-data'), prefs, NOW), /progressbar/);
});

test('escape de texto', () => {
  assert.equal(esc('<b a="x">&\''), '&lt;b a=&quot;x&quot;&gt;&amp;&#39;');
  const evil = renderState({ state: 'stale', fetchedAt: '<script>' }, NOW);
  assert.doesNotMatch(evil, /<script>/);
  const h = renderBars(snap({ usedPct: 10, resetsAt: '"><img src=x>' }, null), prefs, NOW);
  assert.doesNotMatch(h, /<img/);
});
