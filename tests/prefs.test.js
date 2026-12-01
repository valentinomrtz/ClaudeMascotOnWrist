import { test, describe } from 'node:test';
import assert from 'node:assert/strict';
import {
  KEY,
  DEFAULT_PREFS,
  sanitizePrefs,
  loadPrefs,
  savePrefs,
  onPrefsChange,
} from '../src/store/prefs.js';

/** Storage falso en memoria con la misma forma que localStorage. */
function memoryStorage(initial = {}) {
  const map = new Map(Object.entries(initial));
  return {
    map,
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => map.set(k, String(v)),
  };
}

/** Storage que lanza en cualquier operación. */
const throwingStorage = {
  getItem() { throw new Error('SecurityError'); },
  setItem() { throw new Error('QuotaExceededError'); },
};

describe('DEFAULT_PREFS y KEY', () => {
  test('KEY es tow.prefs.v1', () => {
    assert.equal(KEY, 'tow.prefs.v1');
  });

  test('los valores por defecto son válidos según el contrato', () => {
    assert.deepStrictEqual(sanitizePrefs(DEFAULT_PREFS), DEFAULT_PREFS);
    assert.equal(DEFAULT_PREFS.view, 'bars-h');
    assert.equal(DEFAULT_PREFS.theme, 'system');
    assert.equal(DEFAULT_PREFS.pollSec, 60);
    assert.equal(DEFAULT_PREFS.notifyThreshold, 90);
    assert.equal(DEFAULT_PREFS.pos, null);
  });

  test('DEFAULT_PREFS está congelado', () => {
    assert.equal(Object.isFrozen(DEFAULT_PREFS), true);
  });
});

describe('sanitizePrefs', () => {
  test('entrada no objeto devuelve los valores por defecto', () => {
    for (const bad of [undefined, null, 'x', 42, [], [1, 2]]) {
      assert.deepStrictEqual(sanitizePrefs(bad), DEFAULT_PREFS);
    }
  });

  test('devuelve un objeto nuevo en cada llamada', () => {
    const a = sanitizePrefs({});
    a.sessionColor = '#000000';
    assert.equal(sanitizePrefs({}).sessionColor, DEFAULT_PREFS.sessionColor);
  });

  test('view acepta solo los tres valores válidos', () => {
    assert.equal(sanitizePrefs({ view: 'ring' }).view, 'ring');
    assert.equal(sanitizePrefs({ view: 'bars-v' }).view, 'bars-v');
    assert.equal(sanitizePrefs({ view: 'pie' }).view, 'bars-h');
    assert.equal(sanitizePrefs({ view: 1 }).view, 'bars-h');
  });

  test('theme acepta system, light y dark', () => {
    assert.equal(sanitizePrefs({ theme: 'light' }).theme, 'light');
    assert.equal(sanitizePrefs({ theme: 'dark' }).theme, 'dark');
    assert.equal(sanitizePrefs({ theme: 'auto' }).theme, 'system');
  });

  test('colores: #RRGGBB normalizado a mayúsculas', () => {
    assert.equal(sanitizePrefs({ sessionColor: '#d97757' }).sessionColor, '#D97757');
    assert.equal(sanitizePrefs({ weekColor: '#aBcDeF' }).weekColor, '#ABCDEF');
  });

  test('colores inválidos vuelven al defecto', () => {
    for (const bad of ['#abc', 'red', '#GGGGGG', ' #D97757', '#D977570', 'D97757', 123, null]) {
      assert.equal(sanitizePrefs({ sessionColor: bad }).sessionColor, DEFAULT_PREFS.sessionColor, String(bad));
      assert.equal(sanitizePrefs({ weekColor: bad }).weekColor, DEFAULT_PREFS.weekColor, String(bad));
    }
  });

  test('pollSec es entero en 10..600', () => {
    assert.equal(sanitizePrefs({ pollSec: 10 }).pollSec, 10);
    assert.equal(sanitizePrefs({ pollSec: 600 }).pollSec, 600);
    assert.equal(sanitizePrefs({ pollSec: 9 }).pollSec, 60);
    assert.equal(sanitizePrefs({ pollSec: 601 }).pollSec, 60);
    assert.equal(sanitizePrefs({ pollSec: 60.5 }).pollSec, 60);
    assert.equal(sanitizePrefs({ pollSec: '60' }).pollSec, 60);
    assert.equal(sanitizePrefs({ pollSec: NaN }).pollSec, 60);
    assert.equal(sanitizePrefs({ pollSec: Infinity }).pollSec, 60);
  });

  test('clock acepta 24h y 12h', () => {
    assert.equal(sanitizePrefs({ clock: '12h' }).clock, '12h');
    assert.equal(sanitizePrefs({ clock: '13h' }).clock, '24h');
  });

  test('countdown y alwaysOnTop solo aceptan booleanos', () => {
    assert.equal(sanitizePrefs({ countdown: false }).countdown, false);
    assert.equal(sanitizePrefs({ countdown: 0 }).countdown, true);
    assert.equal(sanitizePrefs({ countdown: 'no' }).countdown, true);
    assert.equal(sanitizePrefs({ alwaysOnTop: false }).alwaysOnTop, false);
    assert.equal(sanitizePrefs({ alwaysOnTop: 'yes' }).alwaysOnTop, true);
  });

  test('notifyThreshold es 0 o entero en 50..100', () => {
    assert.equal(sanitizePrefs({ notifyThreshold: 0 }).notifyThreshold, 0);
    assert.equal(sanitizePrefs({ notifyThreshold: 50 }).notifyThreshold, 50);
    assert.equal(sanitizePrefs({ notifyThreshold: 100 }).notifyThreshold, 100);
    assert.equal(sanitizePrefs({ notifyThreshold: 49 }).notifyThreshold, 90);
    assert.equal(sanitizePrefs({ notifyThreshold: 101 }).notifyThreshold, 90);
    assert.equal(sanitizePrefs({ notifyThreshold: -1 }).notifyThreshold, 90);
    assert.equal(sanitizePrefs({ notifyThreshold: 75.5 }).notifyThreshold, 90);
    assert.equal(sanitizePrefs({ notifyThreshold: '80' }).notifyThreshold, 90);
  });

  test('pos es {x,y} enteros o null; el resto de claves se descarta', () => {
    assert.deepStrictEqual(sanitizePrefs({ pos: { x: 10, y: -20 } }).pos, { x: 10, y: -20 });
    assert.deepStrictEqual(sanitizePrefs({ pos: { x: 1, y: 2, extra: true } }).pos, { x: 1, y: 2 });
    assert.equal(sanitizePrefs({ pos: null }).pos, null);
    for (const bad of [{ x: 1.5, y: 2 }, { x: '1', y: 2 }, { x: 1 }, [1, 2], 'pos', 0]) {
      assert.equal(sanitizePrefs({ pos: bad }).pos, null, JSON.stringify(bad));
    }
  });

  test('ignora claves desconocidas', () => {
    const out = sanitizePrefs({ foo: 1, view: 'ring' });
    assert.equal('foo' in out, false);
    assert.deepStrictEqual(Object.keys(out).sort(), Object.keys(DEFAULT_PREFS).sort());
  });
});

describe('loadPrefs', () => {
  test('sin datos guardados devuelve los valores por defecto', () => {
    assert.deepStrictEqual(loadPrefs(memoryStorage()), DEFAULT_PREFS);
  });

  test('lee y sanea lo guardado', () => {
    const st = memoryStorage({ [KEY]: JSON.stringify({ view: 'ring', pollSec: 5, sessionColor: '#aaaaaa' }) });
    const p = loadPrefs(st);
    assert.equal(p.view, 'ring');
    assert.equal(p.pollSec, 60);
    assert.equal(p.sessionColor, '#AAAAAA');
  });

  test('JSON roto devuelve los valores por defecto y no toca el storage', () => {
    const st = memoryStorage({ [KEY]: '{no json' });
    assert.deepStrictEqual(loadPrefs(st), DEFAULT_PREFS);
    assert.equal(st.map.get(KEY), '{no json');
  });

  test('storage que lanza devuelve los valores por defecto', () => {
    assert.deepStrictEqual(loadPrefs(throwingStorage), DEFAULT_PREFS);
  });

  test('sin storage (undefined) devuelve los valores por defecto', () => {
    assert.deepStrictEqual(loadPrefs(undefined), DEFAULT_PREFS);
    assert.deepStrictEqual(loadPrefs(null), DEFAULT_PREFS);
  });
});

describe('savePrefs', () => {
  test('fusiona con lo existente, guarda y devuelve las prefs completas', () => {
    const st = memoryStorage({ [KEY]: JSON.stringify({ view: 'ring', pollSec: 120 }) });
    const out = savePrefs({ weekColor: '#123abc' }, st);

    assert.equal(out.view, 'ring');
    assert.equal(out.pollSec, 120);
    assert.equal(out.weekColor, '#123ABC');
    assert.equal(out.theme, 'system');

    const stored = JSON.parse(st.map.get(KEY));
    assert.deepStrictEqual(stored, out);
  });

  test('sobre storage vacío parte de los valores por defecto', () => {
    const st = memoryStorage();
    const out = savePrefs({ clock: '12h' }, st);
    assert.deepStrictEqual(out, { ...DEFAULT_PREFS, clock: '12h' });
    assert.equal(JSON.parse(st.map.get(KEY)).clock, '12h');
  });

  test('los campos inválidos del parcial se ignoran: se conserva el valor actual', () => {
    const st = memoryStorage({ [KEY]: JSON.stringify({ pollSec: 120, view: 'ring' }) });
    const out = savePrefs({ pollSec: 5, view: 'pie', notifyThreshold: 10 }, st);
    assert.equal(out.pollSec, 120);
    assert.equal(out.view, 'ring');
    assert.equal(out.notifyThreshold, 90);
  });

  test('claves desconocidas del parcial no se guardan', () => {
    const st = memoryStorage();
    savePrefs({ hacked: true }, st);
    assert.equal('hacked' in JSON.parse(st.map.get(KEY)), false);
  });

  test('parcial no objeto no cambia nada', () => {
    const st = memoryStorage();
    assert.deepStrictEqual(savePrefs(null, st), DEFAULT_PREFS);
    assert.deepStrictEqual(savePrefs(undefined, st), DEFAULT_PREFS);
  });

  test('storage que lanza: devuelve las prefs igualmente y notifica', () => {
    const seen = [];
    const unsub = onPrefsChange((p) => seen.push(p));
    try {
      const out = savePrefs({ theme: 'dark' }, throwingStorage);
      assert.equal(out.theme, 'dark');
      assert.equal(seen.length, 1);
      assert.equal(seen[0].theme, 'dark');
    } finally {
      unsub();
    }
  });

  test('la copia devuelta no altera el estado interno', () => {
    const st = memoryStorage();
    const out = savePrefs({ pos: { x: 1, y: 2 } }, st);
    out.pos.x = 999;
    assert.deepStrictEqual(loadPrefs(st).pos, { x: 1, y: 2 });
  });
});

describe('onPrefsChange', () => {
  test('recibe las prefs completas tras cada savePrefs', () => {
    const st = memoryStorage();
    const seen = [];
    const unsub = onPrefsChange((p) => seen.push(p));
    try {
      savePrefs({ view: 'ring' }, st);
      savePrefs({ countdown: false }, st);
      assert.equal(seen.length, 2);
      assert.equal(seen[0].view, 'ring');
      assert.equal(seen[1].view, 'ring');
      assert.equal(seen[1].countdown, false);
    } finally {
      unsub();
    }
  });

  test('desuscribirse deja de notificar', () => {
    const st = memoryStorage();
    let calls = 0;
    const unsub = onPrefsChange(() => calls++);
    savePrefs({ view: 'ring' }, st);
    unsub();
    unsub(); // idempotente
    savePrefs({ view: 'bars-v' }, st);
    assert.equal(calls, 1);
  });

  test('suscripciones independientes: desuscribir una no afecta a otra', () => {
    const st = memoryStorage();
    let a = 0;
    let b = 0;
    const ua = onPrefsChange(() => a++);
    const ub = onPrefsChange(() => b++);
    ua();
    savePrefs({ view: 'ring' }, st);
    ub();
    assert.equal(a, 0);
    assert.equal(b, 1);
  });

  test('un argumento que no es función devuelve una desuscripción válida', () => {
    const unsub = onPrefsChange(null);
    assert.equal(typeof unsub, 'function');
    unsub();
  });

  describe('evento storage de window', () => {
    function fakeWindow() {
      const handlers = new Set();
      return {
        handlers,
        addEventListener(type, fn) { if (type === 'storage') handlers.add(fn); },
        removeEventListener(type, fn) { if (type === 'storage') handlers.delete(fn); },
        fire(event) { for (const fn of [...handlers]) fn(event); },
      };
    }

    test('un cambio de otra ventana notifica con las prefs leídas de storageArea', () => {
      const win = fakeWindow();
      globalThis.window = win;
      const seen = [];
      const unsub = onPrefsChange((p) => seen.push(p));
      try {
        const other = memoryStorage({ [KEY]: JSON.stringify({ alwaysOnTop: false }) });
        win.fire({ key: KEY, storageArea: other });
        assert.equal(seen.length, 1);
        assert.equal(seen[0].alwaysOnTop, false);
      } finally {
        unsub();
        delete globalThis.window;
      }
    });

    test('ignora storage events de otras claves; atiende storage.clear() (key null)', () => {
      const win = fakeWindow();
      globalThis.window = win;
      let calls = 0;
      const unsub = onPrefsChange(() => calls++);
      try {
        win.fire({ key: 'otra.clave', storageArea: memoryStorage() });
        assert.equal(calls, 0);
        win.fire({ key: null, storageArea: memoryStorage() });
        assert.equal(calls, 1);
      } finally {
        unsub();
        delete globalThis.window;
      }
    });

    test('un storageArea que lanza devuelve los valores por defecto', () => {
      const win = fakeWindow();
      globalThis.window = win;
      const seen = [];
      const unsub = onPrefsChange((p) => seen.push(p));
      try {
        win.fire({ key: KEY, storageArea: throwingStorage });
        assert.deepStrictEqual(seen[0], DEFAULT_PREFS);
      } finally {
        unsub();
        delete globalThis.window;
      }
    });

    test('el listener de window se instala una vez y se retira al quedar sin suscriptores', () => {
      const win = fakeWindow();
      globalThis.window = win;
      try {
        const u1 = onPrefsChange(() => {});
        const u2 = onPrefsChange(() => {});
        assert.equal(win.handlers.size, 1);
        u1();
        assert.equal(win.handlers.size, 1);
        u2();
        assert.equal(win.handlers.size, 0);
      } finally {
        delete globalThis.window;
      }
    });

    test('sin window (Node) no falla al suscribirse', () => {
      assert.equal(typeof globalThis.window, 'undefined');
      const unsub = onPrefsChange(() => {});
      unsub();
    });
  });
});
