import { createWidget, deleteWidget, widget, prop, align, text_style, anim_status } from '@zos/ui';
import { onGesture, offGesture, GESTURE_LEFT, GESTURE_RIGHT } from '@zos/interaction';
import { LocalStorage } from '@zos/storage';
import { Vibrator, VIBRATOR_SCENE_NOTIFICATION } from '@zos/sensor';
import { setPageBrightTime } from '@zos/display';
import { BasePage } from '@zeppos/zml/base-page';
import { arcEnd, interpretResponse, recompute, updatedText } from '../shared/usage.js';
import { displayMood, mascotView } from '../shared/mascot.js';
import {
  ago, formatAnswer, homeTexts, interpretAck, interpretState, isBlocking, newEventIds, nextScreen, paginate,
  pending, pillText, truncate, DEFAULT_REPLIES, WORKING_MOODS,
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
const PAGE_CHARS = 46; // caracteres por página de la caja de texto (20 px, 2 líneas de ~23 caracteres)
const CRAB_X = 88; // IMG_ANIM de 304x240 centrado
const CRAB_Y_FACE = 30; // cara principal
const CRAB_Y_EVENT = -12; // con comando y botones debajo: sube para dejar sitio (la parte alta de la imagen está vacía)
const MOOD_COLOR = {
  doze: 0x9db4ff, night: 0x9db4ff, think: 0xdddddd, read: 0xa9d6f5, type: SESSION, test: OK, git: 0x1d9e75,
  web: 0x6ea8ff, sub: 0xcfa3f0, mcp: 0x9f98f0, run: 0xdddddd, ask: 0x6ea8ff, done: OK,
};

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

// Texto corto para saber dónde se corta: «sin móvil» (Bluetooth / side
// service), «red» (el móvil no llega al PC) o el código HTTP.
function failDetail(res) {
  if (!res || typeof res !== 'object') return 'sin respuesta del móvil';
  if (res.link) return ('móvil: ' + String(res.error || 'sin enlace')).slice(0, 40);
  const host = res.host ? String(res.host) : '';
  const what = res.status === -1 ? 'red: ' + String(res.error || '').slice(0, 24)
    : res.status > 0 ? 'HTTP ' + res.status : String(res.error || '');
  return [host, what].filter(Boolean).join(' · ').slice(0, 40);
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
      holdTimer: null,
      w: {}, // widgets persistentes (uso y cara principal), creados una vez
      group: [], // widgets de la pantalla de evento actual
      crab: null, // IMG_ANIM actual
      crabKey: '',
      snapshot: null,
      activity: null,
      mood: null, // {mood, since} anterior, para el mínimo de 5 s
      failKind: null,
      events: [],
      known: null, // ids vistos; null hasta la primera respuesta
      dismissed: [],
      away: false,
      pane: 'face', // 'face' (cangrejo) | 'usage' (anillos)
      openId: null, // `done` abierto desde la pastilla
      key: '',
      flash: false,
      busy: false,
      textPage: 0,
      askStep: 0,
      askAnswers: [],
      replies: DEFAULT_REPLIES.slice(), // respuestas rápidas para «terminado» (§11.1)
      stopPending: false, // «Parar» pedido y aún no atendido por Claude Code (§11.2)
      stopArm: false, // primer toque en «Parar»: pide confirmación
      stopTimer: null,
    },

    build() {
      const w = this.state.w;
      try { setPageBrightTime({ brightTime: BRIGHT_MS }); } catch (e) {}
      createWidget(widget.FILL_RECT, { x: 0, y: 0, w: 480, h: 480, color: 0x000000 });
      // Vista de uso: anillos pegados al bisel. Exterior: semana. Interior: sesión.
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
      w.big = txt({ x: 100, y: 120, w: 280, h: 92, text_size: 80, color: SESSION, text: '--' });
      w.sess = txt({ x: 90, y: 214, w: 300, h: 32, text_size: 26, color: SESSION, text: '' });
      w.week = txt({ x: 70, y: 248, w: 340, h: 32, text_size: 26, color: WEEK, text: '' });
      w.note = txt({ x: 110, y: 296, w: 260, h: 28, text_size: 20, color: WARN, text: '' });
      w.msg = txt({
        x: 100, y: 170, w: 280, h: 140, text_size: 28, color: WARN,
        text_style: text_style.WRAP, text: '',
      });
      w.usageSet = [...w.rings, w.weekArc, w.sessArc, w.big, w.sess, w.week, w.note, w.msg];

      // Cara principal: estado, `label · project`, pastilla de avisos y «Fuera».
      w.status = txt({ x: 60, y: 258, w: 360, h: 38, text_size: 30, text: '' });
      w.sub = txt({ x: 70, y: 298, w: 340, h: 28, text_size: 22, color: GRAY, text: '' });
      // Diagnóstico de red bajo «PC no disponible» (qué IP y qué falla).
      w.diag = txt({ x: 80, y: 326, w: 320, h: 24, text_size: 17, color: GRAY, text: '' });
      w.pill = createWidget(widget.BUTTON, {
        x: 120, y: 340, w: 240, h: 54, radius: 27, normal_color: PANEL, press_color: 0x333338,
        color: 0xffffff, text_size: 24, text: '',
        click_func: () => this.openNext(),
      });
      w.away = createWidget(widget.BUTTON, {
        x: 165, y: 404, w: 150, h: 44, radius: 22, normal_color: PANEL, press_color: 0x333338,
        color: GRAY, text_size: 22, text: 'Fuera: no',
        click_func: () => this.toggleAway(),
        longpress_func: () => this.toggleAway(),
      });
      w.stop = createWidget(widget.BUTTON, {
        x: 243, y: 404, w: 145, h: 44, radius: 22, normal_color: PANEL, press_color: 0x333338,
        color: NO, text_size: 22, text: 'Parar',
        click_func: () => this.tapStop(),
      });
      w.faceSet = [w.status, w.sub, w.pill, w.away, w.diag, w.stop];
      this.setUsageVisible(false);
      this.setFaceVisible(false);

      // Deslizar a la derecha abre el uso (la acción por defecto, salir de la app, queda para el uso);
      // a la izquierda, vuelve al cangrejo. Solo se admite un listener de gesto por página.
      try {
        onGesture({
          callback: (ev) => {
            const s = this.state;
            if (s.pane === 'face' && ev === GESTURE_RIGHT) {
              this.showPane('usage');
              return true;
            }
            if (s.pane === 'usage' && ev === GESTURE_LEFT) {
              this.showPane('face');
              return true;
            }
            return false; // en el uso, deslizar a la derecha sigue siendo «volver/salir» del sistema
          },
        });
      } catch (e) {}

      const saved = loadSaved();
      if (saved) this.state.snapshot = saved;
      else this.state.failKind = 'loading';
      this.render();
      this.poll();
      this.state.timer = setInterval(() => this.poll(), POLL_MS);
    },

    // ---- red ----

    poll() {
      this.request({ method: 'GET_STATE' }, { timeout: 15000 })
        .then((res) => {
          const r = interpretState(res, Date.now());
          if (r.kind === 'ok') this.onState(r.view);
          else if (r.kind === 'nodata' || r.kind === 'error') this.pollUsage(r.kind);
          else this.onFail(r.kind, res);
        })
        .catch((e) => {
          const msg = String((e && e.message) || e);
          // El móvil aún ejecuta el side service de la 1.0 (solo GET_USAGE):
          // se muestra el uso y se avisa de que hay que reinstalar.
          if (msg.indexOf('unknown method') >= 0) {
            this.state.oldSide = true;
            this.pollUsage('error');
          } else this.onFail('network', { link: true, error: msg });
        });
    },

    // PC con una versión de TOW sin /v1/state: se pide solo el uso.
    pollUsage(kind) {
      this.request({ method: 'GET_USAGE' }, { timeout: 15000 })
        .then((res) => {
          const r = interpretResponse(res, Date.now());
          if (r.kind === 'ok') this.onState({ away: this.state.away, snapshot: r.snapshot, activity: null, events: [] });
          else this.onFail(r.kind === 'error' ? kind : r.kind, res);
        })
        .catch((e) => this.onFail('network', { link: true, error: String((e && e.message) || e) }));
    },

    onState(view) {
      const s = this.state;
      s.failKind = null;
      s.failDetail = '';
      s.away = view.away;
      s.events = view.events;
      if (view.replies) s.replies = view.replies;
      s.stopPending = view.stopPending === true;
      s.activity = view.activity || null;
      const ids = view.events.map((e) => e.id);
      s.dismissed = s.dismissed.filter((id) => ids.indexOf(id) >= 0);
      const fresh = s.known ? newEventIds(s.known, view.events) : [];
      s.known = ids;
      if (view.snapshot) s.snapshot = view.snapshot;
      if (fresh.length) {
        this.buzz();
        try { setPageBrightTime({ brightTime: BRIGHT_MS }); } catch (e) {}
        // Una decisión pendiente se atiende en la cara principal.
        if (view.events.some((e) => fresh.indexOf(e.id) >= 0 && isBlocking(e))) s.pane = 'face';
      }
      this.save();
      this.render();
    },

    onFail(kind, res) {
      this.state.failKind = kind;
      this.state.failDetail = failDetail(res);
      this.render();
    },

    save() {
      const s = this.state;
      if (!s.snapshot) return;
      const n = pending(s.events, s.dismissed).length;
      // La tarjeta pinta el estado con un fotograma estático y «N avisos».
      s.snapshot = { ...s.snapshot, pending: n, mood: s.mood ? s.mood.mood : 'doze' };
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

    // «Parar» (§11.2): el primer toque pide confirmación durante 3 s; el segundo lo envía.
    tapStop() {
      const s = this.state;
      if (s.stopPending || s.busy) return;
      if (!s.stopArm) {
        s.stopArm = true;
        if (s.stopTimer) clearTimeout(s.stopTimer);
        s.stopTimer = setTimeout(() => {
          s.stopTimer = null;
          s.stopArm = false;
          this.render();
        }, 3000);
        this.render();
        return;
      }
      if (s.stopTimer) clearTimeout(s.stopTimer);
      s.stopTimer = null;
      s.stopArm = false;
      s.busy = true;
      this.request({ method: 'STOP' })
        .then((res) => {
          s.busy = false;
          const r = interpretAck(res);
          if (r.kind === 'ok') {
            s.stopPending = true;
            this.flashMsg('Parando', 'Claude se detendrá en su siguiente paso', true);
          } else {
            this.flashMsg('No enviado', STATUS_TEXT[r.kind] ? STATUS_TEXT[r.kind].split('\n')[0] : 'Error', false);
          }
        })
        .catch(() => {
          s.busy = false;
          this.flashMsg('No enviado', 'PC no disponible', false);
        });
    },

    // ---- navegación ----

    showPane(pane) {
      const s = this.state;
      if (s.flash || s.pane === pane) return;
      s.pane = pane;
      s.key = '';
      this.render();
    },

    // Abre un `done` pendiente desde la pastilla.
    openNext() {
      const s = this.state;
      const ev = nextScreen(s.events, s.dismissed);
      if (!ev) return;
      s.openId = ev.id;
      s.askStep = 0;
      s.askAnswers = [];
      s.textPage = 0;
      this.render();
    },

    // Evento de la cara principal: primero perm/ask (aparecen solos); si no, el `done` abierto.
    currentEvent() {
      const s = this.state;
      const next = nextScreen(s.events, s.dismissed);
      if (next && isBlocking(next)) {
        if (s.openId !== next.id) {
          s.openId = next.id;
          s.askStep = 0;
          s.askAnswers = [];
          s.textPage = 0;
        }
        return next;
      }
      if (s.openId) {
        const cur = pending(s.events, s.dismissed).filter((e) => e.id === s.openId && e.kind === 'done')[0];
        if (cur) return cur;
        s.openId = null;
      }
      return null;
    },

    clearGroup() {
      this.state.group.forEach((x) => { try { deleteWidget(x); } catch (e) {} });
      this.state.group = [];
    },

    setUsageVisible(v) {
      this.state.w.usageSet.forEach((x) => x.setProperty(prop.VISIBLE, v));
    },

    setFaceVisible(v) {
      this.state.w.faceSet.forEach((x) => x.setProperty(prop.VISIBLE, v));
    },

    // ---- cangrejo ----

    // El IMG_ANIM solo se recrea cuando cambia el estado (o la altura); se para y se borra al salir.
    setCrab(mood, y) {
      const s = this.state;
      const key = mood + ':' + y;
      if (s.crab && s.crabKey === key) return;
      this.killCrab();
      const v = mascotView(mood, null, []);
      try {
        s.crab = createWidget(widget.IMG_ANIM, {
          x: CRAB_X, y, w: 304, h: 240,
          anim_path: 'crab', anim_prefix: mood, anim_ext: 'png',
          anim_fps: v.fps, anim_size: v.frames, repeat_count: 0, anim_repeat: true,
        });
        s.crab.setProperty(prop.ANIM_STATUS, anim_status.START);
        s.crabKey = key;
      } catch (e) {
        s.crab = null;
        s.crabKey = '';
      }
    },

    killCrab() {
      const s = this.state;
      if (s.crab) {
        try { s.crab.setProperty(prop.ANIM_STATUS, anim_status.STOP); } catch (e) {}
        try { deleteWidget(s.crab); } catch (e) {}
      }
      s.crab = null;
      s.crabKey = '';
    },

    // ---- pintado ----

    render() {
      const s = this.state;
      if (s.flash) return; // el «Enviado» manda hasta que termine
      if (s.pane === 'usage') {
        this.renderUsage();
        return;
      }
      const ev = this.currentEvent();
      this.renderFace(ev);
    },

    // Estado mostrado con el mínimo de 5 s; si lo retiene, se vuelve a pintar cuando acabe.
    holdMood(ev) {
      const s = this.state;
      const now = Date.now();
      const pend = pending(s.events, s.dismissed);
      const cur = displayMood(s.activity, pend, now, s.mood);
      s.mood = cur;
      if (s.holdTimer) clearTimeout(s.holdTimer);
      s.holdTimer = setTimeout(() => {
        s.holdTimer = null;
        this.render();
      }, 5200);
      return cur.mood;
    },

    renderFace(ev) {
      const s = this.state;
      const w = s.w;
      this.setUsageVisible(false);
      this.setFaceVisible(true);
      let mood = this.holdMood(ev);
      if (ev && ev.kind === 'done') mood = 'done';
      const pend = pending(s.events, s.dismissed);
      const view = mascotView(mood, s.activity, pend);
      let status = view.status;
      let sub = view.sub;
      if (ev) {
        if (ev.kind === 'perm') sub = truncate([ev.project, ev.tool].filter(Boolean).join(' · '), 30);
        else if (ev.kind === 'ask') {
          const total = ev.questions.length;
          status = 'PREGUNTA';
          sub = truncate([ev.project, total > 1 ? (Math.min(s.askStep, total - 1) + 1) + '/' + total : ''].filter(Boolean).join(' · '), 30);
        } else sub = truncate([ev.project, ago(ev.ts, Date.now())].filter(Boolean).join(' · '), 30);
      } else if (s.failKind && STATUS_TEXT[s.failKind] && !s.activity) {
        sub = STATUS_TEXT[s.failKind].split('\n')[0];
      }
      const col = MOOD_COLOR[mood] || 0xffffff;
      if (!ev) {
        // Cara principal sin evento.
        if (s.key !== 'face') {
          this.clearGroup();
          s.key = 'face';
        }
        this.setCrab(mood, CRAB_Y_FACE);
        w.status.setProperty(prop.MORE, { x: 60, y: 258, w: 360, h: 38, text_size: 30, text: status, color: col });
        w.sub.setProperty(prop.MORE, { x: 70, y: 298, w: 340, h: 28, text_size: 22, text: sub, color: s.failKind && !s.activity ? WARN : GRAY });
        const diag = s.oldSide ? 'app del móvil antigua: reinstala' : s.failKind && !s.activity ? s.failDetail || '' : '';
        w.diag.setProperty(prop.VISIBLE, !!diag);
        if (diag) w.diag.setProperty(prop.TEXT, diag);
        const n = pend.length;
        w.pill.setProperty(prop.VISIBLE, n > 0);
        if (n > 0) w.pill.setProperty(prop.TEXT, pillText(n));
        if (s.oldSide && !s.failKind) w.sub.setProperty(prop.MORE, { text: 'Solo uso (desliza →)', color: WARN });
        w.away.setProperty(prop.VISIBLE, true);
        // «Parar» solo mientras Claude trabaja (o con una petición en curso).
        const working = !s.failKind && (WORKING_MOODS.indexOf(mood) >= 0 || s.stopPending);
        w.away.setProperty(prop.MORE, {
          x: working ? 92 : 165, y: 404, w: working ? 145 : 150, h: 44,
          text: s.away ? 'Fuera: sí' : 'Fuera: no', color: s.away ? OK : GRAY,
        });
        w.stop.setProperty(prop.VISIBLE, working);
        if (working) {
          w.stop.setProperty(prop.MORE, {
            x: 243, y: 404, w: 145, h: 44,
            text: s.stopPending ? 'Parando…' : s.stopArm ? '¿Parar?' : 'Parar',
            color: s.stopPending ? GRAY : s.stopArm ? 0xffffff : NO,
            normal_color: s.stopArm ? NO : PANEL,
          });
        }
        return;
      }
      // Cara con evento: cangrejo más alto y el contenido debajo.
      w.pill.setProperty(prop.VISIBLE, false);
      w.away.setProperty(prop.VISIBLE, false);
      w.diag.setProperty(prop.VISIBLE, false);
      w.stop.setProperty(prop.VISIBLE, false);
      this.setCrab(mood, CRAB_Y_EVENT);
      w.status.setProperty(prop.MORE, { x: 60, y: 204, w: 360, h: 32, text_size: 28, text: status, color: col });
      w.sub.setProperty(prop.MORE, { x: 70, y: 232, w: 340, h: 24, text_size: 20, text: sub, color: GRAY });
      const key = ev.id + ':' + (ev.kind === 'ask' ? s.askStep : '') + ':' + s.textPage;
      if (key === s.key) return;
      s.key = key;
      this.clearGroup();
      if (ev.kind === 'perm') this.drawPerm(ev);
      else if (ev.kind === 'ask') this.drawAsk(ev);
      else this.drawDone(ev);
    },

    setArc(arc, win) {
      if (!win) {
        arc.setProperty(prop.VISIBLE, false);
        return;
      }
      arc.setProperty(prop.MORE, { start_angle: START, end_angle: arcEnd(win.usedPct, START, SPAN) });
      arc.setProperty(prop.VISIBLE, win.usedPct > 0);
    },

    renderUsage() {
      const s = this.state;
      const w = s.w;
      this.killCrab();
      this.clearGroup();
      this.setFaceVisible(false);
      s.key = 'usage';
      const snap = s.snapshot && recompute(s.snapshot, Date.now());
      const hasData = !!snap && (snap.session || snap.week);
      w.rings.forEach((x) => x.setProperty(prop.VISIBLE, true));
      const show = (wd, v) => wd.setProperty(prop.VISIBLE, v);
      if (!hasData) {
        [w.big, w.sess, w.week, w.note].forEach((x) => show(x, false));
        this.setArc(w.sessArc, null);
        this.setArc(w.weekArc, null);
        show(w.msg, true);
        w.msg.setProperty(prop.TEXT, STATUS_TEXT[s.failKind] || 'Esperando datos de Claude Code');
        return;
      }
      show(w.msg, false);
      [w.big, w.sess, w.week, w.note].forEach((x) => show(x, true));
      const t = homeTexts(snap, Date.now());
      this.setArc(w.sessArc, snap.session);
      this.setArc(w.weekArc, snap.week);
      w.big.setProperty(prop.TEXT, t.big);
      w.sess.setProperty(prop.TEXT, t.session);
      w.week.setProperty(prop.TEXT, t.week);
      const warn = s.failKind ? STATUS_TEXT[s.failKind].split('\n')[0] : '';
      // Cuándo llegó el dato: el uso solo se refresca cuando Claude Code responde en el PC.
      const upd = updatedText(snap, Date.now());
      w.note.setProperty(prop.MORE, {
        x: 90, y: 296, w: 300, h: 28, text: warn || upd,
        color: warn || snap.stale ? WARN : GRAY,
      });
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
        radius: 32, press_color: 0x444448, color: 0x000000, text_size: 26, ...o,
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
        x: x + 10, y: y + 4, w: bw - 20, h: h - (more ? 34 : 8), text_size: 20,
        color: 0xeeeeee, align_h: align.LEFT, align_v: align.TOP, text_style: text_style.WRAP, text: pages[i],
      });
      this.state.group.push(t);
      if (more) {
        this.gButton({
          x: x + 10, y: y + h - 32, w: bw - 20, h: 28, radius: 14, normal_color: 0x2a2a2e, press_color: 0x3a3a3e,
          color: GRAY, text_size: 16, text: (i + 1) + '/' + pages.length + ' · ver más',
          click_func: () => {
            s.textPage = (s.textPage + 1) % pages.length;
            this.render();
          },
        });
      }
    },

    drawPerm(ev) {
      this.drawBox(ev.summary || '(sin detalle)', 260, 88);
      const by = 356;
      const bh = 62;
      if (ev.canAlways) {
        this.gButton({
          x: 84, y: by, w: 100, h: bh, normal_color: NO, color: 0xffffff, text_size: 22, text: 'Denegar',
          click_func: () => this.send(ev, 'deny', 'Denegado', false),
        });
        this.gButton({
          x: 190, y: by, w: 100, h: bh, normal_color: PANEL, color: 0xffffff, text_size: 20, text: 'Siempre',
          click_func: () => this.send(ev, 'allow_always', 'Permitido en esta sesión', true),
        });
        this.gButton({
          x: 296, y: by, w: 100, h: bh, normal_color: OK, text_size: 22, text: 'Permitir',
          click_func: () => this.send(ev, 'allow', 'Permitido', true),
        });
      } else {
        this.gButton({
          x: 88, y: by, w: 150, h: bh, normal_color: NO, color: 0xffffff, text: 'Denegar',
          click_func: () => this.send(ev, 'deny', 'Denegado', false),
        });
        this.gButton({
          x: 242, y: by, w: 150, h: bh, normal_color: OK, text: 'Permitir',
          click_func: () => this.send(ev, 'allow', 'Permitido', true),
        });
      }
    },

    drawAsk(ev) {
      const s = this.state;
      const total = ev.questions.length;
      const step = Math.min(s.askStep, total - 1);
      const q = ev.questions[step];
      this.gText({
        x: 90, y: 258, w: 300, h: 52, text_size: 22, text_style: text_style.WRAP,
        text: truncate(q.question, 60),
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
        const rh = opts.length === 3 ? 46 : 58;
        const gap = 5;
        opts.forEach((label, i) => {
          const y = 314 + i * (rh + gap);
          const bw = Math.min(340, chord(y + rh, 24));
          this.gButton({
            x: Math.round((480 - bw) / 2), y, w: bw, h: rh, radius: rh / 2, normal_color: 0x26262b, color: 0xffffff,
            text_size: 22, text: truncate(label, Math.max(8, Math.floor(bw / 13))),
            click_func: () => pick(label),
          });
        });
      } else {
        // 4 opciones: rejilla de 2x2.
        opts.forEach((label, i) => {
          const col = i % 2;
          const row = Math.floor(i / 2);
          this.gButton({
            x: 96 + col * 148, y: 316 + row * 60, w: 142, h: 54, radius: 27, normal_color: 0x26262b,
            color: 0xffffff, text_size: 20, text: truncate(label, 10),
            click_func: () => pick(label),
          });
        });
      }
    },

    drawDone(ev) {
      if (!ev.canReply) {
        this.drawBox(ev.summary || '(sin resumen)', 260, 88);
        this.gButton({
          x: 150, y: 356, w: 180, h: 62, normal_color: 0x26262b, color: 0xffffff, text: 'Cerrar',
          click_func: () => this.send(ev, null, 'Cerrado', true),
        });
        return;
      }
      // Claude espera una orden (§11.1): respuestas rápidas en rejilla 2x2 con «Cerrar».
      this.drawBox(ev.summary || '(sin resumen)', 258, 64);
      const items = this.state.replies.slice(0, 3).map((t) => ({ t, reply: true }));
      items.push({ t: 'Cerrar', reply: false });
      items.forEach((it, i) => {
        const col = i % 2;
        const row = Math.floor(i / 2);
        this.gButton({
          x: 92 + col * 150, y: 328 + row * 52, w: 146, h: 46, radius: 23,
          normal_color: it.reply ? 0x24324a : 0x26262b, press_color: 0x3a3a3e, color: 0xffffff,
          text_size: 18, text: truncate(it.t, 13),
          click_func: () => (it.reply
            ? this.send(ev, it.t, 'Enviado', true, 'Claude sigue: ' + truncate(it.t, 20))
            : this.send(ev, null, 'Cerrado', true)),
        });
      });
    },

    // ---- respuestas ----

    // Envía la respuesta; `input` según formatAnswer. `positive` solo cambia el icono y el color del aviso.
    send(ev, input, label, positive, sub) {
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
            this.finish(ev, r.kind === 'ok' ? label : 'Ya no estaba', positive && r.kind === 'ok', r.kind === 'ok' ? sub : '');
          } else {
            s.askStep = 0;
            s.askAnswers = [];
            this.flashMsg('No enviado', STATUS_TEXT[r.kind] ? STATUS_TEXT[r.kind].split('\n')[0] : 'Error', false);
          }
        })
        .catch(() => {
          s.busy = false;
          s.askStep = 0;
          s.askAnswers = [];
          this.flashMsg('No enviado', 'PC no disponible', false);
        });
    },

    finish(ev, label, positive, sub) {
      const s = this.state;
      s.dismissed.push(ev.id);
      if (s.openId === ev.id) s.openId = null;
      s.askStep = 0;
      s.askAnswers = [];
      s.textPage = 0;
      this.save();
      this.flashMsg(label, sub || (ev.kind === 'done' ? '' : 'Enviado a Claude Code'), positive);
    },

    // Pantalla de 1,2 s con ✓/✕; después vuelve a la cara (siguiente evento o cangrejo).
    flashMsg(title, sub, positive) {
      const s = this.state;
      s.flash = true;
      this.killCrab();
      this.setUsageVisible(false);
      this.setFaceVisible(false);
      this.clearGroup();
      this.gText({ x: 190, y: 120, w: 100, h: 90, text_size: 76, color: positive ? OK : NO, text: positive ? '✓' : '✕' });
      this.gText({ x: 60, y: 216, w: 360, h: 80, text_size: 32, text_style: text_style.WRAP, text: title });
      if (sub) this.gText({ x: 80, y: 300, w: 320, h: 32, text_size: 22, color: GRAY, text: sub });
      setTimeout(() => {
        s.flash = false;
        s.key = '';
        this.render();
      }, FLASH_MS);
    },

    onDestroy() {
      const s = this.state;
      if (s.timer) clearInterval(s.timer);
      if (s.holdTimer) clearTimeout(s.holdTimer);
      if (s.stopTimer) clearTimeout(s.stopTimer);
      s.stopTimer = null;
      s.timer = null;
      s.holdTimer = null;
      this.killCrab();
      try { offGesture(); } catch (e) {}
    },
  })
);
