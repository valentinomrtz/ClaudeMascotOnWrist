// Formateo de horas y cuenta atrás. Funciones puras, hora local.

/**
 * @param {string|null} iso
 * @param {'24h'|'12h'} clock
 * @param {string} [locale]
 */
export function formatTime(iso, clock = '24h', locale) {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  return new Intl.DateTimeFormat(locale, {
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: clock === '12h' ? 'h12' : 'h23',
  }).format(d);
}

/**
 * @param {string|null} iso
 * @param {number} now epoch ms
 */
export function formatCountdown(iso, now) {
  if (!iso) return '';
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return '';
  const total = Math.floor((t - now) / 60000);
  if (total < 1) return '<1 min';
  const h = Math.floor(total / 60);
  const m = total % 60;
  if (h >= 24) return `${Math.floor(h / 24)} d ${String(h % 24).padStart(2, '0')} h`;
  if (h > 0) return `${h} h ${String(m).padStart(2, '0')} min`;
  return `${m} min`;
}

/**
 * Hora de reinicio; antepone el día abreviado si no es hoy (p. ej. "lun 12:36").
 * @param {string|null} iso
 * @param {'24h'|'12h'} clock
 * @param {number} now epoch ms
 * @param {string} [locale]
 */
export function formatReset(iso, clock = '24h', now = Date.now(), locale) {
  const time = formatTime(iso, clock, locale);
  if (!time) return '';
  const d = new Date(iso);
  if (d.toDateString() === new Date(now).toDateString()) return time;
  const day = new Intl.DateTimeFormat(locale, { weekday: 'short' }).format(d).replace(/\.$/, '');
  return `${day} ${time}`;
}
