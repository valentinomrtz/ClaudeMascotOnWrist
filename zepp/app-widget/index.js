import { createWidget, widget, prop, align, text_style, event, getAppWidgetSize } from '@zos/ui';
import { LocalStorage } from '@zos/storage';
import { push } from '@zos/router';
import { recompute } from '../shared/usage.js';

const KEY = 'tow.snapshot';
const store = new LocalStorage();
const SESSION = 0xd97757;
const WEEK = 0x6b8afd;
const TRACK = 0x2a2a2e;

function load() {
  try {
    const s = store.getItem(KEY);
    return s ? recompute(JSON.parse(s), Date.now()) : null;
  } catch (e) {
    return null;
  }
}

AppWidget({
  state: { rows: [], bw: 0, badge: null },

  onInit() {},

  build() {
    let w = 400;
    let h = 240;
    try {
      const sz = getAppWidgetSize();
      if (sz && sz.w) w = sz.w;
      if (sz && sz.h) h = sz.h;
    } catch (e) {}
    const pad = 20;
    const bw = w - pad * 2;
    const rowH = Math.floor(h / 2);
    const labelH = Math.round(rowH * 0.4);
    const barH = Math.max(10, Math.round(rowH * 0.13));
    this.state.bw = bw;

    const bg = createWidget(widget.FILL_RECT, { x: 0, y: 0, w, h, color: 0x000000 });
    bg.addEventListener(event.CLICK_UP, () => push({ url: 'page/index' }));

    [['Sesión', SESSION], ['Semana', WEEK]].forEach(([name, color], i) => {
      const y = i * rowH + Math.round(rowH * 0.08);
      const label = createWidget(widget.TEXT, {
        x: pad, y, w: bw, h: labelH, text_size: Math.round(labelH * 0.75), color: 0xffffff,
        align_h: align.LEFT, align_v: align.CENTER_V, text_style: text_style.NONE, text: name,
      });
      const by = y + labelH + 4;
      createWidget(widget.FILL_RECT, { x: pad, y: by, w: bw, h: barH, radius: barH / 2, color: TRACK });
      const fill = createWidget(widget.FILL_RECT, { x: pad, y: by, w: bw, h: barH, radius: barH / 2, color });
      this.state.rows.push({ name, label, fill, barH });
    });
    // «N avisos» (los guarda la página en tow.snapshot), a la derecha de la fila de sesión.
    this.state.badge = createWidget(widget.TEXT, {
      x: pad, y: Math.round(rowH * 0.08), w: bw, h: labelH, text_size: Math.round(labelH * 0.6), color: SESSION,
      align_h: align.RIGHT, align_v: align.CENTER_V, text_style: text_style.NONE, text: '',
    });
    this.paint();
  },

  paint() {
    const snap = load();
    const n = snap && snap.pending > 0 ? Math.round(snap.pending) : 0;
    if (this.state.badge) this.state.badge.setProperty(prop.TEXT, n ? n + (n === 1 ? ' aviso' : ' avisos') : '');
    const wins = [snap && snap.session, snap && snap.week];
    this.state.rows.forEach((r, i) => {
      const win = wins[i];
      const pct = win ? Math.round(win.usedPct) : null;
      r.label.setProperty(prop.TEXT, r.name + ' ' + (pct === null ? '--' : pct + ' %'));
      const fw = pct === null ? 0 : Math.max(0, Math.round((this.state.bw * win.usedPct) / 100));
      if (fw < r.barH) {
        // Un rectángulo con radio más estrecho que su alto se deforma: se oculta si es casi cero.
        r.fill.setProperty(prop.VISIBLE, fw > 0);
        if (fw > 0) r.fill.setProperty(prop.MORE, { w: Math.max(fw, r.barH), radius: r.barH / 2 });
      } else {
        r.fill.setProperty(prop.VISIBLE, true);
        r.fill.setProperty(prop.MORE, { w: fw, radius: r.barH / 2 });
      }
    });
  },

  onResume() {
    try { this.paint(); } catch (e) {}
  },

  onPause() {},
  onDestroy() {},
});
