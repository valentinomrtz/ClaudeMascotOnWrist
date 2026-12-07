import { BaseSideService } from '@zeppos/zml/base-side';

// Versión de este side service (para detectar en el reloj uno antiguo).
const SIDE_VERSION = 3;

function cleanHost(h) {
  return String(h || '')
    .trim()
    .replace(/^https?:\/\//i, '')
    .replace(/\/+$/, '');
}

// Respuestas rápidas para «terminado» (§11.1), configuradas en la app Zepp.
function replies() {
  return ['reply1', 'reply2', 'reply3'].map((k) => String(settings.settingsStorage.getItem(k) || ''));
}

// Llamada HTTP al PC. Responde siempre { ok, status, data } o { ok:false, status, error }.
async function callPc(svc, res, method, path, body) {
  const host = cleanHost(settings.settingsStorage.getItem('host'));
  const token = String(settings.settingsStorage.getItem('token') || '').trim();
  if (!host || !token) {
    res(null, { ok: false, status: 0, error: 'config' });
    return;
  }
  const headers = { Authorization: 'Bearer ' + token };
  const opts = { url: 'http://' + host + path, method, headers, timeout: 8000 };
  if (body !== undefined) {
    headers['Content-Type'] = 'application/json';
    opts.body = JSON.stringify(body);
  }
  try {
    const r = await svc.fetch(opts);
    let data = r.body;
    if (typeof data === 'string') {
      try { data = JSON.parse(data); } catch (e) { data = null; }
    }
    const status = Number(r.status) || 0;
    if (status === 429) {
      res(null, { ok: false, status, error: 'locked', host });
      return;
    }
    res(null, { ok: status >= 200 && status < 300, status, data, host, replies: replies() });
  } catch (e) {
    res(null, { ok: false, status: -1, error: String((e && e.message) || e), host });
  }
}

AppSideService(
  BaseSideService({
    onInit() {},
    onRequest(req, res) {
      const p = (req && req.params) || {};
      if (req.method === 'PING') {
        res(null, { ok: true, side: SIDE_VERSION });
      } else if (req.method === 'GET_USAGE') {
        callPc(this, res, 'GET', '/v1/usage');
      } else if (req.method === 'GET_STATE') {
        callPc(this, res, 'GET', '/v1/state');
      } else if (req.method === 'ANSWER') {
        callPc(this, res, 'POST', '/v1/answer', p);
      } else if (req.method === 'STOP') {
        callPc(this, res, 'POST', '/v1/stop', { stop: true });
      } else if (req.method === 'SET_AWAY') {
        callPc(this, res, 'POST', '/v1/away', { away: p.away === true });
      } else {
        res('unknown method');
      }
    },
    onRun() {},
    onDestroy() {},
  })
);
