# TOW para Amazfit Active Max (Zepp OS 5)

App del reloj: página con dos arcos (semana fuera, sesión dentro) y una tarjeta rápida (Shortcut Card) con dos barras.
Flujo: TOW (PC) → HTTP por LAN → app Zepp del móvil (side service) → reloj por BLE.

> `appId` en `app.json` (1099001) es un número de prueba. Para publicar la app hay que pedir uno propio en la consola de Zepp OS Open Platform.

## Instalar en el reloj (Windows PowerShell)

```powershell
npm install -g @zeppos/zeus-cli
cd zepp
npm install
zeus login
zeus preview
```

Si `zeus preview` pregunta por el dispositivo o target, elige `common` / Amazfit Active Max. Muestra un código QR.

1. En la app Zepp del móvil: Perfil → Ajustes → Acerca de, toca 7 veces el icono de Zepp para activar el modo desarrollador.
2. Perfil → tu reloj → Modo desarrollador → Escanear, y escanea el QR.
3. En la app Zepp, abre los ajustes de la app TOW y escribe la dirección del PC (p. ej. `192.168.1.20:47615`) y el código que muestra TOW en el PC (TOW → Ajustes → Compartir con el reloj).
4. En el reloj, añade la tarjeta TOW desde la configuración de tarjetas rápidas (pantalla de esfera, desliza a la derecha, baja al final, icono de ajustes, añadir).

El PC y el móvil deben estar en la misma red, y el firewall de Windows debe permitir el puerto de TOW.
La tarjeta muestra el último dato guardado por la página; abre la app TOW (toca la tarjeta) para refrescar.

## Estructura

- `shared/usage.js`: mapeo y formato puros (copia de las reglas de `src/provider/statusline.js`), con tests en `tests/zepp-usage.test.js`.
- `app-side/`: side service que hace el `fetch` al PC. `setting/`: ajustes. `page/`: pantalla principal. `app-widget/`: tarjeta.
