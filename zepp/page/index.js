import { createWidget, deleteWidget, widget, prop, align, text_style } from '@zos/ui';
import { LocalStorage } from '@zos/storage';
import { Vibrator, VIBRATOR_SCENE_NOTIFICATION } from '@zos/sensor';
import { setPageBrightTime } from '@zos/display';
import { BasePage } from '@zeppos/zml/base-page';
import { arcEnd, interpretResponse, recompute } from '../shared/usage.js';
import {
  ago, formatAnswer, homeTexts, interpretAck, interpretState, newEventIds, nextScreen, paginate,
  pending, pillText, truncate,
} from '../shared/remote.js';

const KEY = 'tow.snapshot';
const POLL_MS = 5000;
const FLASH_MS = 1200;
const BRIGHT_MS = 120000;
const SESSION = 0xd97757;
const WEEK = 0x6b8afd;
const TRACK = 0x2a2a2e;
const GRAY = 0x9a9aa2;
const WARN = 0xe0b050;
const OK = 0x3dbe7a;
const NO = 0xe5534b;
const PANEL = 0x1c1c1c;
const START = -90;
const SPAN = 359.9; // 360 exactos dibujan un arco vacío
const LW = 16;
const R = 240; // radio de la pantalla
const PAGE_CHARS = 66; // caracteres por página de la caja de texto (22 px, unas 3 líneas de ~22 caracteres)

const store = new LocalStorage();
let vibrator = null;
try { vibrator = new Vibrator(); } catch (e) { vibrator = null; }

function loadSaved() {
  try {
    const s = store.getItem(KEY);
    return s ? recompute(JSON.parse(s), Date.now()) : null;
  } catch (e) {
    return null;
  }
}

// Ancho útil dentro del círculo en la fila cuyo borde más alejado del centro está en `y`.
function chord(y, margin) {
  const dy = Math.abs(y - R);
  return Math.max(60, Math.floor(2 * Math.sqrt(Math.max(0, R * R - dy * dy))) - margin);
}

const STATUS_TEXT = {
  loading: 'Conectando…',
  config: 'Configura TOW en la app Zepp',
  network: 'PC no disponible',
  auth: 'PC no disponible\nCódigo incorrecto',
  locked: 'Demasiados intentos\nEspera 1 minuto',
  nodata: 'Esperando datos de Claude Code',
  error: 'PC no disponible',
};

Page(
  BasePage({
    state: {
      timer: null,
      w: {}, // widgets de Inicio, creados una vez
      group: [], // widgets de la pantalla de evento actual
      snapshot: null,
      failKind: null,
      events: [],
      known: null, // ids vistos; null hasta la primera respuesta
      dismissed: [],
      away: false,
      view: 'home', // 'home' | 'event'
      openId: null,
      key: '',
      flash: false,
      busy: false,
      textPage: 0,
      askStep: 0,
      askAnswers: [],
    },

    build() {
      const w = this.state.w;
      try { setPageBrightTime({ brightTime: BRIGHT_MS }); } catch (e) {}
      createWidget(widget.FILL_RECT, { x: 0, y: 0, w: 480, h: 480, color: 0x000000 });
      // Anillos pegados al bisel. Exterior: semana. Interior: sesión.
      const outer = { x: 6, y: 6, w: 468, h: 468, line_width: LW };
      const inner = { x: 6 + LW + 6, y: 6 + LW + 6, w: 468 - 2 * (LW + 6), h: 468 - 2 * (LW + 6), line_width: LW };
      w.rings = [
        createWidget(widget.ARC, { ...outer, start_angle: START, end_angle: START + SPAN, color: TRACK }),
        createWidget(widget.ARC, { ...inner, start_angle: START, end_angle: START + SPAN, color: TRACK }),
      ];
      w.weekArc = createWidget(widget.ARC, { ...outer, start_angle: START, end_angle: START + 1, color: WEEK });
      w.sessArc = createWidget(widget.ARC, { ...inner, start_angle: START, end_angle: START + 1, color: SESSION });

      const txt = (o) =>
        createWidget(widget.TEXT, {
          align_h: align.CENTER_H,
          align_v: align.CENTER_V,
          text_style: text_style.NONE,
          color: 0xffffff,
          ...o,
        });
      w.away = createWidget(widget.BUTTON, {
        x: 165, y: 62, w: 150, h: 46, radius: 23, normal_color: PANEL, press_color: 0x333338,
        color: GRAY, text_size: 22, text: 'Fuera: no',
        click_func: () => this.toggleAway(),
        longpress_func: () => this.toggleAway(),
      });
      w.big = txt({ x: 100, y: 112, w: 280, h: 92, text_size: 80, color: SESSION, text: '--' });
      w.sess = txt({ x: 90, y: 206, w: 300, h: 32, text_size: 26, color: SESSION, text: '' });
      w.week = txt({ x: 70, y: 240, w: 340, h: 32, text_size: 26, color: WEEK, text: '' });
      w.pill = createWidget(widget.BUTTON, {
        x: 120, y: 288, w: 240, h: 56, radius: 28, normal_color: PANEL, press_color: 0x333338,
        color: GRAY, text_size: 24, text: 'Sin avisos',
        click_func: () => this.openNext(),
      });
      w.note = txt({ x: 110, y: 352, w: 260, h: 28, text_size: 20, color: WARN, text: '' });
      w.msg = txt({
        x: 100, y: 170, w: 280, h: 140, text_size: 28, color: WARN,
        text_style: text_style.WRAP, text: '',
      });
      w.homeSet = [w.away, w.big, w.sess, w.week, w.pill, w.note, w.msg];

      const saved = loadSaved();
      if (saved) this.state.snapshot = saved;
      else this.state.failKind = 'loading';
      this.render();
      this.poll();
      this.state.timer = setInterval(() => this.poll(), POLL_MS);
    },

    // ---- red ----

    poll() {
      this.request({ method: 'GET_STATE' })
        .then((res) => {
          const r = interpretState(res, Date.now());
          if (r.kind === 'ok') this.onState(r.view);
          else if (r.kind === 'nodata' || r.kind === 'error') this.pollUsage(r.kind);
          else this.onFail(r.kind);
        })
        .catch(() => this.onFail('network'));
    },

    // PC con una versión de TOW sin /v1/state: se pide solo el uso.
    pollUsage(kind) {
      this.request({ method: 'GET_USAGE' })
        .then((res) => {
          const r = interpretResponse(res, Date.now());
          if (r.kind === 'ok') this.onState({ away: this.state.away, snapshot: r.snapshot, events: [] });
          else this.onFail(r.kind === 'error' ? kind : r.kind);
        })
        .catch(() => this.onFail('network'));
    },

    onState(view) {
      const s = this.state;
      s.failKind = null;
      s.away = view.away;
      s.events = view.events;
      const ids = view.events.map((e) => e.id);
      s.dismissed = s.dismissed.filter((id) => ids.indexOf(id) >= 0);
      const fresh = s.known ? newEventIds(s.known, view.events) : [];
      s.known = ids;
      if (view.snapshot) s.snapshot = view.snapshot;
      if (fresh.length) {
        this.buzz();
        try { setPageBrightTime({ brightTime: BRIGHT_MS }); } catch (e) {}
      }
      this.save();
      this.render();
    },

    onFail(kind) {
      this.state.failKind = kind;
      this.render();
    },

    save() {
      const s = this.state;
      if (!s.snapshot) return;
      const n = pending(s.events, s.dismissed).length;
      s.snapshot = { ...s.snapshot, pending: n };
      try { store.setItem(KEY, JSON.stringify(s.snapshot)); } catch (e) {}
    },

    buzz() {
      try {
        if (!vibrator) return;
        vibrator.setMode({ mode: VIBRATOR_SCENE_NOTIFICATION });
        vibrator.start();
      } catch (e) {}
    },

    toggleAway() {
      const s = this.state;
      const next = !s.away;
      this.request({ method: 'SET_AWAY', params: { away: next } })
        .then((res) => {
          const r = interpretAck(res);
          if (r.kind === 'ok') {
            s.away = next;
            s.failKind = null;
          } else {
            s.failKind = r.kind === 'gone' ? 'nodata' : r.kind;
          }
          this.render();
          this.poll();
        })
        .catch(() => this.onFail('network'));
    },

    // ---- navegación ----

    openNext() {
      const s = this.state;
      const ev = nextScreen(s.events, s.dismissed);
      if (!ev) return;
      s.view = 'event';
      s.openId = ev.id;
      s.askStep = 0;
      s.askAnswers = [];
      s.textPage = 0;
      this.render();
    },

    currentEvent() {
      const s = this.state;
      if (s.view !== 'event') return null;
      const list = pending(s.events, s.dismissed);
      const cur = list.filter((e) => e.id === s.openId)[0];
      if (cur) return cur;
      // El evento abierto ya no existe (respondido en el PC o caducado): siguiente o Inicio.
      const next = nextScreen(s.events, s.dismissed);
      if (next) {
        s.openId = next.id;
        return next;
      }
      s.view = 'home';
      s.openId = null;
      return null;
    },

    clearGroup() {
      this.state.group.forEach((x) => { try { deleteWidget(x); } catch (e) {} });
      this.state.group = [];
    },

    // ---- pintado ----

    render() {
      const s = this.state;
      if (s.flash) return; // el «Enviado» manda hasta que termine
      const ev = this.currentEvent();
      if (!ev) {
        if (s.key !== 'home') {
          this.clearGroup();
          s.key = 'home';
        }
        this.renderHome();
        return;
      }
      const key = ev.id + ':' + (ev.kind === 'ask' ? s.askStep : '') + ':' + s.textPage;
      if (key === s.key) return;
      s.key = key;
      this.setHomeVisible(false);
      this.clearGroup();
      if (ev.kind === 'perm') this.drawPerm(ev);
      else if (ev.kind === 'ask') this.drawAsk(ev);
      else this.drawDone(ev);
    },

    setHomeVisible(v) {
      const w = this.state.w;
      w.homeSet.forEach((x) => x.setProperty(prop.VISIBLE, v));
      w.rings.forEach((x) => x.setProperty(prop.VISIBLE, v));
      if (!v) {
        w.weekArc.setProperty(prop.VISIBLE, false);
        w.sessArc.setProperty(prop.VISIBLE, false);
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

    renderHome() {
      const s = this.state;
      const w = s.w;
      const snap = s.snapshot && recompute(s.snapshot, Date.now());
      const hasData = !!snap && (snap.session || snap.week);
      w.rings.forEach((x) => x.setProperty(prop.VISIBLE, true));
      [w.away].forEach((x) => x.setProperty(prop.VISIBLE, true));
      w.away.setProperty(prop.MORE, {
        x: 165, y: 62, w: 150, h: 46,
        text: s.away ? 'Fuera: sí' : 'Fuera: no',
        color: s.away ? OK : GRAY,
      });
      const show = (wd, v) => wd.setProperty(prop.VISIBLE, v);
      if (!hasData) {
        [w.big, w.sess, w.week, w.pill, w.note].forEach((x) => show(x, false));
        this.setArc(w.sessArc, null);
        this.setArc(w.weekArc, null);
        show(w.msg, true);
        w.msg.setProperty(prop.TEXT, STATUS_TEXT[s.failKind] || 'Esperando datos de Claude Code');
        return;
      }
      show(w.msg, false);
      [w.big, w.sess, w.week, w.pill, w.note].forEach((x) => show(x, true));
      const t = homeTexts(snap, Date.now());
      this.setArc(w.sessArc, snap.session);
      this.setArc(w.weekArc, snap.week);
      w.big.setProperty(prop.TEXT, t.big);
      w.sess.setProperty(prop.TEXT, t.session);
      w.week.setProperty(prop.TEXT, t.week);
      const n = pending(s.events, s.dismissed).length;
      w.pill.setProperty(prop.MORE, {
        x: 120, y: 288, w: 240, h: 56,
        text: pillText(n),
        color: n ? 0xffffff : GRAY,
      });
      const warn = s.failKind ? STATUS_TEXT[s.failKind].split('\n')[0] : snap.stale ? 'desactualizado' : '';
      w.note.setProperty(prop.TEXT, warn);
    },

    // Helpers de widgets de pantalla de evento
    gText(o) {
      const x = createWidget(widget.TEXT, {
        align_h: align.CENTER_H, align_v: align.CENTER_V, text_style: text_style.NONE, color: 0xffffff, ...o,
      });
      this.state.group.push(x);
      return x;
    },

    gButton(o) {
      const x = createWidget(widget.BUTTON, {
        radius: 40, press_color: 0x444448, color: 0x000000, text_size: 30, ...o,
      });
      this.state.group.push(x);
      return x;
    },

    gPanel(x, y, w, h) {
      const p = createWidget(widget.FILL_RECT, { x, y, w, h, radius: 16, color: 0x161616 });
      this.state.group.push(p);
      return p;
    },

    // Caja con el texto completo, en páginas: la franja de abajo pasa a la siguiente.
    drawBox(text, y, h) {
      const s = this.state;
      const pages = paginate(text, PAGE_CHARS);
      const i = s.textPage % pages.length;
      const x = 90;
      const bw = 300;
      const more = pages.length > 1;
      this.gPanel(x, y, bw, h);
      const t = createWidget(widget.TEXT, {
        x: x + 10, y: y + 4, w: bw - 20, h: h - (more ? 42 : 8), text_size: 22,
        color: 0xeeeeee, align_h: align.LEFT, align_v: align.TOP, text_style: text_style.WRAP, text: pages[i],
      });
      this.state.group.push(t);
      if (more) {
        this.gButton({
          x: x + 10, y: y + h - 38, w: bw - 20, h: 34, radius: 17, normal_color: 0x2a2a2e, press_color: 0x3a3a3e,
          color: GRAY, text_size: 18, text: (i + 1) + '/' + pages.length + ' · ver más',
          click_func: () => {
            s.textPage = (s.textPage + 1) % pages.length;
            this.render();
          },
        });
      }
    },

    drawPerm(ev) {
      const s = this.state;
      const head = [ev.project, ev.tool].filter(Boolean).join(' · ');
      this.gText({ x: 110, y: 52, w: 260, h: 30, text_size: 22, color: GRAY, text: truncate(head, 28) });
      this.gText({ x: 110, y: 84, w: 260, h: 42, text_size: 34, text: '¿Permitir?' });
      const always = !!ev.canAlways;
      this.drawBox(ev.summary || '(sin detalle)', 132, always ? 126 : 150);
      const by = always ? 266 : 292;
      const bh = always ? 84 : 92;
      this.gButton({
        x: 70, y: by, w: 160, h: bh, normal_color: NO, color: 0xffffff, text: 'Denegar',
        click_func: () => this.send(ev, 'deny', 'Denegado', false),
      });
      this.gButton({
        x: 250, y: by, w: 160, h: bh, normal_color: OK, text: 'Permitir',
        click_func: () => this.send(ev, 'allow', 'Permitido', true),
      });
      if (always) {
        this.gButton({
          x: 110, y: 360, w: 260, h: 80, radius: 40, normal_color: PANEL, color: 0xffffff, text_size: 24,
          text: 'Siempre en esta sesión',
          click_func: () => this.send(ev, 'allow_always', 'Permitido en esta sesión', true),
        });
      }
    },

    drawAsk(ev) {
      const s = this.state;
      const total = ev.questions.length;
      const step = Math.min(s.askStep, total - 1);
      const q = ev.questions[step];
      const head = [ev.project, total > 1 ? 'Pregunta ' + (step + 1) + '/' + total : 'Pregunta'].filter(Boolean).join(' · ');
      this.gText({ x: 110, y: 50, w: 260, h: 28, text_size: 22, color: GRAY, text: truncate(head, 28) });
      this.gText({
        x: 90, y: 80, w: 300, h: 84, text_size: 24, text_style: text_style.WRAP,
        text: truncate(q.question, 90),
      });
      const pick = (label) => {
        s.askAnswers[step] = label;
        if (step + 1 < total) {
          s.askStep = step + 1;
          this.render();
        } else {
          const answers = s.askAnswers.slice(0, total);
          this.send(ev, answers, 'Enviado', true);
        }
      };
      const opts = q.options;
      if (opts.length <= 3) {
        const rh = 80;
        const gap = 6;
        opts.forEach((label, i) => {
          const y = 170 + i * (rh + gap);
          const bw = Math.min(380, chord(y + rh, 28));
          this.gButton({
            x: Math.round((480 - bw) / 2), y, w: bw, h: rh, radius: 40, normal_color: 0x26262b, color: 0xffffff,
            text_size: 26, text: truncate(label, Math.max(8, Math.floor(bw / 15))),
            click_func: () => pick(label),
          });
        });
      } else {
        // 4 opciones: rejilla de 2x2 con botones de 80 px de alto como mínimo.
        opts.forEach((label, i) => {
          const col = i % 2;
          const row = Math.floor(i / 2);
          this.gButton({
            x: 58 + col * 186, y: 176 + row * 92, w: 178, h: 84, radius: 36, normal_color: 0x26262b,
            color: 0xffffff, text_size: 24, text: truncate(label, 11),
            click_func: () => pick(label),
          });
        });
      }
    },

    drawDone(ev) {
      this.gText({ x: 190, y: 44, w: 100, h: 80, text_size: 70, color: OK, text: '✓' });
      this.gText({ x: 90, y: 126, w: 300, h: 42, text_size: 34, text: 'Tarea terminada' });
      const sub = [ev.project, ago(ev.ts, Date.now())].filter(Boolean).join(' · ');
      this.gText({ x: 90, y: 168, w: 300, h: 28, text_size: 22, color: GRAY, text: truncate(sub, 30) });
      this.drawBox(ev.summary || '(sin resumen)', 196, 128);
      this.gButton({
        x: 120, y: 334, w: 240, h: 88, normal_color: 0x26262b, color: 0xffffff, text: 'Cerrar',
        click_func: () => this.send(ev, null, 'Cerrado', true),
      });
    },

    // ---- respuestas ----

    // Envía la respuesta; `input` según formatAnswer. `positive` solo cambia el icono y el color del aviso.
    send(ev, input, label, positive) {
      const s = this.state;
      if (s.busy) return;
      const body = formatAnswer(ev, input);
      if (!body) return;
      s.busy = true;
      this.request({ method: 'ANSWER', params: body })
        .then((res) => {
          s.busy = false;
          const r = interpretAck(res);
          // 404: ya no existe (caducó o se respondió en el PC); se da por atendido.
          if (r.kind === 'ok' || r.kind === 'gone') {
            this.finish(ev, r.kind === 'ok' ? label : 'Ya no estaba', positive && r.kind === 'ok');
          } else {
            s.askStep = 0;
            s.askAnswers = [];
            this.flashMsg('No enviado', STATUS_TEXT[r.kind] ? STATUS_TEXT[r.kind].split('\n')[0] : 'Error', false, false);
          }
        })
        .catch(() => {
          s.busy = false;
          s.askStep = 0;
          s.askAnswers = [];
          this.flashMsg('No enviado', 'PC no disponible', false, false);
        });
    },

    finish(ev, label, positive) {
      const s = this.state;
      s.dismissed.push(ev.id);
      s.askStep = 0;
      s.askAnswers = [];
      s.textPage = 0;
      this.save();
      this.flashMsg(label, ev.kind === 'done' ? '' : 'Enviado a Claude Code', positive, true);
    },

    // Pantalla de 1,2 s con ✓/✕. Si `advance`, después pasa al siguiente evento o a Inicio.
    flashMsg(title, sub, positive, advance) {
      const s = this.state;
      s.flash = true;
      this.setHomeVisible(false);
      this.clearGroup();
      this.gText({ x: 190, y: 120, w: 100, h: 90, text_size: 76, color: positive ? OK : NO, text: positive ? '✓' : '✕' });
      this.gText({ x: 60, y: 216, w: 360, h: 80, text_size: 32, text_style: text_style.WRAP, text: title });
      if (sub) this.gText({ x: 80, y: 300, w: 320, h: 32, text_size: 22, color: GRAY, text: sub });
      setTimeout(() => {
        s.flash = false;
        s.key = '';
        if (advance) {
          const next = nextScreen(s.events, s.dismissed);
          s.view = next ? 'event' : 'home';
          s.openId = next ? next.id : null;
        }
        this.render();
      }, FLASH_MS);
    },

    onDestroy() {
      if (this.state.timer) clearInterval(this.state.timer);
      this.state.timer = null;
    },
  })
);
