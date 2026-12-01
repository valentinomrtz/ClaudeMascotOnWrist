import { parseUsageFile, toSnapshot } from './statusline.js';

/** @param {(cmd: string, args?: object) => Promise<any>} [invoke] */
export function createStatusLineProvider(invoke = globalThis.__TAURI__?.core?.invoke) {
  return {
    async fetch() {
      const parsed = parseUsageFile(await invoke('read_usage'));
      if (parsed) return toSnapshot(parsed, { installed: true });
      const status = await invoke('statusline_status');
      return toSnapshot(null, { installed: !!status?.installed });
    },
  };
}
