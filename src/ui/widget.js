// Placeholder: la lógica del widget la implementa otro agente.
import { loadPrefs, onPrefsChange } from '../store/prefs.js';
import { applyTheme } from './theme.js';

applyTheme(loadPrefs());
onPrefsChange(applyTheme);

document.body.addEventListener('mousedown', () => {
  window.__TAURI__.window.getCurrentWindow().startDragging();
});
