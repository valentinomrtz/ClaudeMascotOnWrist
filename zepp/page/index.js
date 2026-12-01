import { createWidget, widget, prop, align, text_style } from '@zos/ui';
import { LocalStorage } from '@zos/storage';
import { BasePage } from '@zeppos/zml/base-page';
import { arcEnd, formatReset, interpretResponse, recompute } from '../shared/usage.js';

const KEY = 'tow.snapshot';
const REFRESH_MS = 60 * 1000;
const SESSION = 0xd97757;
const WEEK = 0x6b8afd;
const TRACK = 0x2a2a2e;
const GRAY = 0x9a9aa2;
const WARN = 0xe0b050;
const START = -90;
const SPAN = 359.9; // 360 exactos dibujan un arco vacío
const LW = 22;

const store = new LocalStorage();

function loadSaved() {
  try {
    const s = store.getItem(KEY);
    return s ? recompute(JSON.parse(s), Date.now()) : null;
  } catch (e) {
    return null;
  }
}

const STATUS_TEXT = {
  loading: 'Conectando…',
  config: 'Configura TOW en la app Zepp',
  network: 'PC no disponible',
  auth: 'PC no disponible\nCódigo incorrecto',
  nodata: 'Esperando datos de Claude Code',
  error: 'PC no disponible',
};

Page(
  BasePage({
    state: { timer: null, snapshot: null, w: {} },

    build() {
      const w = this.state.w;
      createWidget(widget.FILL_RECT, { x: 0, y: 0, w: 480, h: 480, color: 0x000000 });
      // Pistas y rellenos. Exterior: semana. Interior: sesión (480 con margen de 20 para el bisel).
      const outer = { x: 20, y: 20, w: 440, h: 440, line_width: LW };
      const inner = { x: 50, y: 50, w: 380, h: 380, line_width: LW };
      createWidget(widget.ARC, { ...outer, start_angle: START, end_angle: START + SPAN, color: TRACK });
      w.weekArc = createWidget(widget.ARC, { ...outer, start_angle: START, end_angle: START + 1, color: WEEK });
      createWidget(widget.ARC, { ...inner, start_angle: START, end_angle: START + SPAN, color: TRACK });
      w.sessArc = createWidget(widget.ARC, { ...inner, start_angle: START, end_angle: START + 1, color: SESSION });

      const txt = (o) =>
        createWidget(widget.TEXT, {
          align_h: align.CENTER_H,
          align_v: align.CENTER_V,
          text_style: text_style.NONE,
          color: 0xffffff,
          ...o,
        });
      w.label = txt({ x: 120, y: 100, w: 240, h: 36, text_size: 28, color: GRAY, text: 'Sesión' });
      w.big = txt({ x: 100, y: 136, w: 280, h: 96, text_size: 80, color: SESSION, text: '--' });
      w.week = txt({ x: 100, y: 236, w: 280, h: 44, text_size: 32, color: WEEK, text: '' });
      w.rs = txt({ x: 120, y: 286, w: 240, h: 30, text_size: 22, color: GRAY, text: '' });
      w.rw = txt({ x: 120, y: 314, w: 240, h: 30, text_size: 22, color: GRAY, text: '' });
      w.stale = txt({ x: 130, y: 346, w: 220, h: 30, text_size: 22, color: WARN, text: '' });
      w.msg = txt({
        x: 100, y: 170, w: 280, h: 140, text_size: 28, color: WARN,
        text_style: text_style.WRAP, text: '',
      });

      const saved = loadSaved();
      if (saved) this.render(saved, null);
      else this.render(null, 'loading');
      this.refresh();
      this.state.timer = setInterval(() => this.refresh(), REFRESH_MS);
    },

    refresh() {
      this.request({ method: 'GET_USAGE' })
        .then((res) => {
          const r = interpretResponse(res, Date.now());
          if (r.kind === 'ok') {
            try { store.setItem(KEY, JSON.stringify(r.snapshot)); } catch (e) {}
            this.render(r.snapshot, null);
          } else {
            this.onFail(r.kind);
          }
        })
        .catch(() => this.onFail('network'));
    },

    onFail(kind) {
      // Con datos guardados se mantienen en pantalla marcados como desactualizados.
      const saved = loadSaved();
      if (saved && kind !== 'config') {
        this.render({ ...saved, stale: true }, null);
      } else {
        this.render(null, kind);
      }
    },

    setArc(arc, win) {
      if (!win) {
        arc.setProperty(prop.VISIBLE, false);
        return;
      }
      arc.setProperty(prop.MORE, { start_angle: START, end_angle: arcEnd(win.usedPct, START, SPAN) });
      arc.setProperty(prop.VISIBLE, win.usedPct > 0);
    },

    render(snap, failKind) {
      const w = this.state.w;
      const hasData = !!snap && (snap.session || snap.week);
      const show = (wd, v) => wd.setProperty(prop.VISIBLE, v);
      if (!hasData) {
        [w.label, w.big, w.week, w.rs, w.rw, w.stale].forEach((x) => show(x, false));
        this.setArc(w.sessArc, null);
        this.setArc(w.weekArc, null);
        show(w.msg, true);
        w.msg.setProperty(prop.TEXT, STATUS_TEXT[failKind] || 'Esperando datos de Claude Code');
        return;
      }
      show(w.msg, false);
      [w.label, w.big, w.week, w.rs, w.rw].forEach((x) => show(x, true));
      const now = Date.now();
      const s = snap.session;
      const k = snap.week;
      this.setArc(w.sessArc, s);
      this.setArc(w.weekArc, k);
      w.big.setProperty(prop.TEXT, s ? Math.round(s.usedPct) + ' %' : '--');
      w.week.setProperty(prop.TEXT, k ? 'Semana ' + Math.round(k.usedPct) + ' %' : 'Semana --');
      w.rs.setProperty(prop.TEXT, s ? (s.resetsAt ? 'Sesión ' + formatReset(s.resetsAt, now) : 'Sesión reiniciada') : '');
      w.rw.setProperty(prop.TEXT, k ? (k.resetsAt ? 'Semana ' + formatReset(k.resetsAt, now) : 'Semana reiniciada') : '');
      w.stale.setProperty(prop.TEXT, snap.stale ? 'desactualizado' : '');
      show(w.stale, !!snap.stale);
    },

    onDestroy() {
      if (this.state.timer) clearInterval(this.state.timer);
      this.state.timer = null;
    },
  })
);
