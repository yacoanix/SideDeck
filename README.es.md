<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-horizontal-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/logo-horizontal-light.svg" />
    <img alt="SideDeck" src="assets/logo-horizontal-light.svg" width="480" />
  </picture>
</p>

Convierte un móvil o tablet Android antiguo en un accesorio para tu PC con Windows: una **pantalla
de sensores** (GPU, CPU, RAM, FPS) y **páginas de botones programables** al estilo Stream Deck.

> **Estado: desarrollo temprano (pre-alfa).** Todavía no se puede usar. Espera cambios incompatibles.

## Funciones previstas

- Pantalla de sensores con GPU / CPU / RAM / FPS, leídos por SideDeck mismo (NVML, contadores de
  Windows) y completados opcionalmente con LibreHardwareMonitor, MSI Afterburner y RivaTuner (sin
  drivers de kernel, sin permisos de administrador).
- Páginas de botones: lanzar programas, enviar atajos de teclado y teclas multimedia, y más.
- Conexión por USB (`adb reverse`) o Wi-Fi (código de emparejamiento, TLS con pinning).
- App de bandeja y ventana de edición en el PC; una app Android mínima que solo muestra el panel.
- Protección contra quemado (OLED/AMOLED y diseños estáticos): desplazamiento de píxeles, pantalla
  apagada si el PC está apagado, bloqueado o desconectado, y salvapantallas opcional.
- Panel ligero que funciona en hardware antiguo.

## Modelo de seguridad (resumen)

El dispositivo solo puede pedir "pulsar el botón `<id>`". Todo lo que se ejecuta está definido en la
configuración local del PC. El servidor escucha solo en localhost por defecto, siempre se exige un
token (también por USB), el Wi-Fi usa TLS con pinning de certificado, se comprueban `Origin` y
`Host`, y nada requiere drivers ni permisos de administrador. Detalles en [SECURITY.md](SECURITY.md)
y [docs/architecture.md](docs/architecture.md).

## Estructura del repositorio

`src/` interfaz del editor, `src-tauri/` app en Rust, `panel/` panel de la tablet, `android/` app Android, `docs/`, `assets/`.

## Desarrollo

```bash
pnpm install
pnpm tauri dev
```

Consulta [CONTRIBUTING.md](CONTRIBUTING.md). Las contribuciones requieren firmar el [CLA](CLA.md).

## Licencia

[GPL-3.0-only](LICENSE).
