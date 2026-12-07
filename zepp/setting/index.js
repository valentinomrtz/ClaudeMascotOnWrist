AppSettingsPage({
  build() {
    return Section({}, [
      Text({ paragraph: true, align: 'center', style: { fontSize: '20px', fontWeight: 'bold', margin: '8px 0' } }, ['TOW']),
      TextInput({
        label: 'Dirección del PC',
        placeholder: '192.168.1.20:47615',
        settingsKey: 'host',
      }),
      TextInput({
        label: 'Código',
        placeholder: 'ABCD2345',
        settingsKey: 'token',
      }),
      Text({ paragraph: true, style: { fontSize: '13px', opacity: 0.7, margin: '8px 0' } }, [
        'Actívalo en TOW → Ajustes → Compartir con el reloj.',
      ]),
      Text({ paragraph: true, style: { fontSize: '16px', fontWeight: 'bold', margin: '16px 0 4px' } }, ['Respuestas rápidas']),
      Text({ paragraph: true, style: { fontSize: '13px', opacity: 0.7, margin: '0 0 8px' } }, [
        'Cuando Claude termina en Modo fuera, el reloj las ofrece para que siga trabajando.',
      ]),
      TextInput({ label: 'Respuesta 1', placeholder: 'Continúa', settingsKey: 'reply1' }),
      TextInput({ label: 'Respuesta 2', placeholder: 'Ejecuta los tests', settingsKey: 'reply2' }),
      TextInput({ label: 'Respuesta 3', placeholder: 'Haz commit', settingsKey: 'reply3' }),
    ]);
  },
});
