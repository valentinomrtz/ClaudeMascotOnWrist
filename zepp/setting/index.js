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
    ]);
  },
});
