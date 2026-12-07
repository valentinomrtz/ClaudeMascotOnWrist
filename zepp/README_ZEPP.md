# TOW para Amazfit Active Max (Zepp OS 5)

App del reloj con tres partes:
- **Página**: la cara principal es la mascota (un cangrejo animado con `IMG_ANIM`) con el estado de Claude Code y `label · project`. Deslizando a la derecha se ve el uso: dos anillos pegados al bisel (semana fuera, sesión dentro) con el % de sesión, «Sesión · hh:mm» y «Semana N % · día hh:mm»; deslizando a la izquierda se vuelve al cangrejo (desde el uso, deslizar a la derecha sale de la app como siempre).
- **Modo fuera**: responde a Claude Code desde el reloj (permisos, preguntas y tareas terminadas). Contrato en `docs/contracts.md` §9.
- **Tarjeta rápida** (Shortcut Card): fotograma estático del estado, «N avisos» y dos barras de uso.

Flujo: TOW (PC) → HTTP por LAN → app Zepp del móvil (side service) → reloj por BLE.

> `appId` en `app.json` (1099002) es un número de prueba. Para publicar la app hay que pedir uno propio en la consola de Zepp OS Open Platform.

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

### Si la app no aparece en el reloj

`app.json` se ha contrastado con el sample oficial `fetch-api` (4.0) y la referencia de `app.json`, y no tiene nada que impida la instalación: `configVersion v3`, `platforms` `{st:"r", dw:480}` (igual que el sample), icono `assets/common.r/icon.png` de 248x248 (mismo tamaño que el del sample; la carpeta `common.r` corresponde al target `common` en pantalla redonda), `apiVersion` 4.0 (el reloj es 4.2), permisos válidos e i18n completo. Prueba por este orden:
1. Que `zeus preview` termine sin errores y que el reloj esté conectado por Bluetooth a la app Zepp durante el escaneo.
2. Mira la app en la lista de aplicaciones del reloj (tecla lateral o desliza hacia arriba desde la esfera) y baja hasta el final: las apps instaladas en modo desarrollador se añaden al final de la lista.
3. En la app Zepp, Perfil → tu reloj → Modo desarrollador, y comprueba que la app aparece y el estado de la instalación.
4. Vuelve a escanear un QR nuevo tras cada `zeus preview` (cada QR caduca). Si sigue sin salir, `zeus build` y escanea el QR del `.zab` desde el modo desarrollador.
5. La versión sube a 1.2.0 (code 3) para que el reloj trate la instalación como una actualización.

## Mascota y estados

Estados (contracts.md §10): `doze` CHILLING, `night` DURMIENDO (00:00-05:00, solo en reposo), `think` PENSANDO, `read` LEYENDO, `type` EDITANDO, `test` TESTS, `git` GIT, `web` BUSCANDO, `sub` AGENTES, `mcp` MCP, `run` EJECUTANDO, `ask` ¿PERMISO? y `done` ¡LISTO!. El estado viene de `activity` en `GET /v1/state`; `shared/mascot.js` aplica las reglas: `idle` o un estado sin renovar en más de 10 min pasa a `doze`, `done` dura 60 s, hay un `perm` o `ask` pendiente fuerza `ask`, y cada estado se mantiene al menos 5 s en pantalla (entrar en `ask` es inmediato).

Los fotogramas están en `assets/common.r/crab/<estado>_<n>.png` (304x240, de 6 a 12 por estado, ~100 KB en total) y se generan con `node zepp/tools/render-crab.mjs` (Node sin dependencias, PNG con `zlib`). `doze`, `think`, `read`, `type`, `test`, `git`, `ask` y `done` reproducen la maqueta (`docs/mockups/watch-remote.html`); `night`, `web`, `sub`, `mcp` y `run` no tenían arte y se componen con las mismas piezas (luna, globo, cangrejito ayudante, enchufe, prompt). Si cambias el arte, vuelve a ejecutar el generador y mantén `MOOD_FRAMES` de `shared/mascot.js` igual que `MOODS` del generador (hay un test).

Crédito: el cangrejo, sus movimientos y el mapeo herramienta → estado están adaptados de [crab-buddy](https://github.com/pvjbuilds/crab-buddy) (licencia MIT, © 2026 pvjbuilds). El aviso completo está en `THIRD_PARTY_NOTICES.md`.

## Uso

- **Cara principal**: cangrejo, estado en mayúsculas y `label · project`. Se actualiza cada 5 s mientras la app está abierta. El botón «Fuera: no/sí» (abajo, también con pulsación larga) activa o desactiva el Modo fuera en TOW. La pastilla «N avisos pendientes» abre el siguiente `done`.
- **Permiso**: aparece solo en la cara principal. El cangrejo pasa a `ask`; debajo van proyecto · herramienta, el comando completo en una caja (si no cabe, «ver más» pasa de página) y Denegar / Permitir. Si Claude ofrece una regla, se añade «Siempre» (en esta sesión).
- **Pregunta**: igual, una pregunta tras otra, un botón por opción (máximo 4; con 4, rejilla de 2x2 y etiquetas recortadas). Al acabar se envían todas las respuestas juntas.
- **Tarea terminada**: cangrejo `done`, proyecto, resumen y Cerrar.
- Tras responder sale «Enviado» durante 1,2 s y pasa al siguiente aviso o al cangrejo. Si el aviso ya no existe en el PC (caducó o se contestó allí), se da por atendido.
- Cuando llega un aviso nuevo, el reloj vibra (`@zos/sensor` Vibrator) y la pantalla se mantiene encendida 2 min (`@zos/display` `setPageBrightTime`).
- Gesto: `onGesture` de `@zos/interaction` (`GESTURE_RIGHT` / `GESTURE_LEFT`). Solo admite un listener y devolver `true` anula la acción por defecto; en el cangrejo se consume el deslizamiento a la derecha, y en el uso solo el de la izquierda, de modo que el «volver» del sistema sigue funcionando desde el uso.
- El `IMG_ANIM` solo se recrea cuando cambia el estado; se para y se borra al abrir el uso, al mostrar «Enviado» y al salir.
- El Modo fuera y los avisos solo llegan con la app TOW abierta en el reloj (ver abajo).

## Avisos con la app cerrada

No implementado, porque las docs confirman dos de las tres piezas pero no la que las une.

Confirmado en las docs:
- **Ejecutar algo periódicamente con la app cerrada: sí.** `@zos/alarm` `set()` (permiso `device:os.alarm`) despierta un App Service con `url`, con `repeat_type` `REPEAT_MINUTE`, y `store:true` lo mantiene tras reiniciar. https://docs.zepp.com/docs/reference/device-app-api/newAPI/alarm/set/
- **Notificación del sistema en el reloj: sí.** `@zos/notification` `notify({title, content, actions})` (permiso `device:os.notification`, API_LEVEL 3.0) funciona desde un App Service. https://docs.zepp.com/docs/reference/device-app-api/newAPI/notification/notify/ y https://docs.zepp.com/docs/guides/framework/device/system-notification/
- App Service: se registra en `app.json` → `module.app-service.services`; una ejecución única se invoca con `@zos/alarm`, `@zos/notification` o un System Event. https://docs.zepp.com/docs/guides/framework/device/app-service/

Lo que no está claro o lo impide:
- **Hablar con el side service desde el App Service: no confirmado.** La tabla de límites de App Service dice que `@zos/ble` está disponible «excepto las APIs que empiezan por `mst`» y que los temporizadores (`setTimeout`...) NO están disponibles. ZML (`this.request`) usa `@zos/ble` y `setTimeout` de `@zos/timer` para el handshake, el timeout y las respuestas, y las docs no dicen que ZML funcione en un App Service. https://docs.zepp.com/docs/guides/framework/device/app-service/
- **Límite de 600 ms** por ejecución única: una petición reloj → móvil → PC → móvil → reloj por BLE y LAN no cabe con garantías.
- El side service no puede empujar una notificación al reloj sin que el reloj ejecute código: la única vía es `call` de ZML hacia una página abierta.

Para probarlo en el futuro: un `app-service/poll.js` con `device:os.alarm` y `device:os.notification`, `alarm.set({url:'app-service/poll', delay:60, repeat_type:REPEAT_MINUTE, store:true})` desde la página, y comprobar en el reloj con modo desarrollador si `messaging` funciona dentro del servicio. Hasta que se pruebe, no se añade ningún permiso extra a `app.json`.

## Estructura

- `shared/usage.js`: mapeo y formato puros del uso (copia de las reglas de `src/provider/statusline.js`), con tests en `tests/zepp-usage.test.js`.
- `shared/remote.js`: lógica pura del Modo fuera (`stateToView`, `nextScreen`, `formatAnswer`, paginación, interpretación de respuestas), con tests en `tests/zepp-remote.test.js`.
- `app-side/`: side service con `GET_USAGE`, `GET_STATE`, `ANSWER` y `SET_AWAY`; el 429 del PC (bloqueo por tokens erróneos) se devuelve como `error:'locked'`.
- `shared/mascot.js`: estado de la mascota (reglas de `activity`, mínimo de 5 s, textos), con tests en `tests/zepp-mascot.test.js`.
- `tools/render-crab.mjs`: generador de los fotogramas del cangrejo.
- `setting/`: ajustes. `page/`: cara principal (cangrejo), uso y avisos. `app-widget/`: tarjeta.
