# TOW para Amazfit Active Max (Zepp OS 5)

App del reloj con tres partes:
- **Página** (Inicio): dos anillos pegados al bisel (semana fuera, sesión dentro) con todos los textos dentro: el % de sesión, «Sesión · hh:mm», «Semana N % · día hh:mm» y la pastilla de avisos pendientes.
- **Modo fuera**: responde a Claude Code desde el reloj (permisos, preguntas y tareas terminadas). Contrato en `docs/contracts.md` §9.
- **Tarjeta rápida** (Shortcut Card) con dos barras y «N avisos» si hay pendientes.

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

### Si la app no aparece en el reloj

`app.json` se ha contrastado con el sample oficial `fetch-api` (4.0) y la referencia de `app.json`, y no tiene nada que impida la instalación: `configVersion v3`, `platforms` `{st:"r", dw:480}` (igual que el sample), icono `assets/common.r/icon.png` de 248x248 (mismo tamaño que el del sample; la carpeta `common.r` corresponde al target `common` en pantalla redonda), `apiVersion` 4.0 (el reloj es 4.2), permisos válidos e i18n completo. Prueba por este orden:
1. Que `zeus preview` termine sin errores y que el reloj esté conectado por Bluetooth a la app Zepp durante el escaneo.
2. Mira la app en la lista de aplicaciones del reloj (tecla lateral o desliza hacia arriba desde la esfera) y baja hasta el final: las apps instaladas en modo desarrollador se añaden al final de la lista.
3. En la app Zepp, Perfil → tu reloj → Modo desarrollador, y comprueba que la app aparece y el estado de la instalación.
4. Vuelve a escanear un QR nuevo tras cada `zeus preview` (cada QR caduca). Si sigue sin salir, `zeus build` y escanea el QR del `.zab` desde el modo desarrollador.
5. La versión sube a 1.1.0 (code 2) para que el reloj trate la instalación como una actualización.

## Uso

- **Inicio**: se actualiza cada 5 s mientras la app está abierta. El botón pequeño «Fuera: no/sí» (arriba, también con pulsación larga) activa o desactiva el Modo fuera en TOW. La pastilla «N avisos pendientes» abre el siguiente aviso.
- **Permiso**: proyecto · herramienta, «¿Permitir?», el comando completo en una caja (si no cabe, el botón «ver más» pasa de página) y los botones Denegar / Permitir. Si Claude ofrece una regla, aparece «Siempre en esta sesión».
- **Pregunta**: una pregunta tras otra, un botón por opción (máximo 4; con 4, rejilla de 2x2 y etiquetas recortadas). Al acabar se envían todas las respuestas juntas.
- **Tarea terminada**: ✓, proyecto, resumen y Cerrar.
- Tras responder sale «Enviado» durante 1,2 s y pasa al siguiente aviso o a Inicio. Si el aviso ya no existe en el PC (caducó o se contestó allí), se da por atendido.
- Cuando llega un aviso nuevo, el reloj vibra (`@zos/sensor` Vibrator, escena de notificación) y la pantalla se mantiene encendida 2 min (`@zos/display` `setPageBrightTime`).
- El Modo fuera, y los avisos, solo llegan con la app TOW abierta en el reloj (ver abajo).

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
- `setting/`: ajustes. `page/`: Inicio y pantallas de aviso. `app-widget/`: tarjeta.
