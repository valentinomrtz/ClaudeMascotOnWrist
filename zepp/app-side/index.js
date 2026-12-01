import { BaseSideService } from '@zeppos/zml/base-side';

function cleanHost(h) {
  return String(h || '')
    .trim()
    .replace(/^https?:\/\//i, '')
    .replace(/\/+$/, '');
}

async function getUsage(res) {
  const host = cleanHost(settings.settingsStorage.getItem('host'));
  const token = String(settings.settingsStorage.getItem('token') || '').trim();
  if (!host || !token) {
    res(null, { ok: false, status: 0, error: 'config' });
    return;
  }
  try {
    const r = await fetch({
      url: 'http://' + host + '/v1/usage',
      method: 'GET',
      headers: { Authorization: 'Bearer ' + token },
    });
    let data = r.body;
    if (typeof data === 'string') {
      try { data = JSON.parse(data); } catch (e) { data = null; }
    }
    const status = Number(r.status) || 0;
    res(null, { ok: status >= 200 && status < 300, status, data });
  } catch (e) {
    res(null, { ok: false, status: -1, error: String(e) });
  }
}

AppSideService(
  BaseSideService({
    onInit() {},
    onRequest(req, res) {
      if (req.method === 'GET_USAGE') {
        getUsage(res);
      } else {
        res('unknown method');
      }
    },
    onRun() {},
    onDestroy() {},
  })
);
