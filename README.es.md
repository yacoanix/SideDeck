<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-horizontal-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/logo-horizontal-light.svg" />
    <img alt="SideDeck" src="assets/logo-horizontal-light.svg" width="480" />
  </picture>
</p>

<p align="center">
  <a href="LICENSE"><img alt="Licencia: GPL-3.0-only" src="https://img.shields.io/badge/license-GPL--3.0--only-blue" /></a>
  <a href="https://github.com/yacoanix/SideDeck/releases"><img alt="Última versión" src="https://img.shields.io/github/v/release/yacoanix/SideDeck?include_prereleases&amp;label=release" /></a>
  <a href="https://github.com/yacoanix/SideDeck/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/yacoanix/SideDeck/ci.yml?branch=develop&amp;label=CI" /></a>
  <img alt="Plataforma: Windows 10/11 y Android" src="https://img.shields.io/badge/platform-Windows%2010%2F11%20%7C%20Android-lightgrey" />
</p>

<p align="center"><a href="README.md">English</a> | Español</p>

Convierte un móvil o tablet Android antiguo en un accesorio para tu PC con Windows: una **pantalla
de sensores en vivo** y **páginas de botones programables** al estilo Stream Deck.

## Estado

Pre-lanzamiento (`0.1.0-beta.x`). Se puede probar, pero espera cambios incompatibles y asperezas.
Todavía no hay instalador: se compila desde el código (ver [Compilar desde el código](#compilar-desde-el-código)).

### Qué funciona hoy

- **Pantalla de sensores** con GPU, CPU y RAM, leídos de forma nativa por SideDeck sin programas
  externos: GPU NVIDIA mediante NVML (la biblioteca que trae el driver de la gráfica), carga por
  hilo y reloj de la CPU, y RAM.
- **Páginas de botones** en la tablet, editadas en la app del PC: abrir programas, atajos de
  teclado, teclas multimedia, silenciar el micrófono, carpetas y enlaces a otras páginas.
- **App de bandeja y ventana de edición** en el PC (páginas, botones, dispositivos, emparejamiento,
  ajustes; en inglés y español).
- **Modo USB** mediante `adb reverse`, con TLS, fijado del certificado y un token que solo puede
  leer la app nativa de Android.
- **Modo Wi-Fi** con TLS, fijado del certificado, código de emparejamiento y descubrimiento
  automático. Solo funciona en redes que Windows clasifica como Privadas.
- **Protección contra quemado:** el desplazamiento de píxeles siempre está activo, el panel se
  pone en negro (y baja la retroiluminación) mientras el PC está desconectado o bloqueado, y la
  app pregunta si la pantalla es OLED/AMOLED para mostrar el aviso solo en esos casos.
- Un panel ligero (HTML/CSS/JS plano) pensado para hardware antiguo.

### Todavía no disponible

- **Las lecturas de GPU AMD e Intel** no se hacen de forma nativa. El soporte de MSI Afterburner,
  RivaTuner y LibreHardwareMonitor se está retirando.
- **La temperatura y el consumo de la CPU y los FPS en juego** vienen de un servicio de sensores
  opcional que el instalador todavía no configura: la CPU con el driver firmado
  [PawnIO](https://pawnio.eu) (solo AMD por ahora) y los FPS con eventos ETW de Windows. Ver
  `docs/architecture.md`.
- Previsto: relojes analógicos con aguja estilo coche, un panel editable (una cuadrícula que
  mezcla botones e indicadores), imágenes en los botones y un instalador con actualización
  automática.

## Conectar la tablet

### USB (recomendado)

1. En la tablet, activa las Opciones de desarrollador y la **Depuración USB**.
2. Conecta el cable y acepta la autorización de tu PC.
3. En el editor, empareja el dispositivo con el código que se muestra allí.

Nota de seguridad: autorizar la depuración USB da a ese PC un acceso amplio al dispositivo.
Autoriza solo tu propio PC. Además, Android revoca estas autorizaciones tras unos 7 días salvo
que actives **Desactivar el tiempo límite de autorización de adb** en Opciones de desarrollador
(el nombre varía según el fabricante).

### Wi-Fi

No hacen falta Opciones de desarrollador. La red del PC debe estar configurada como **Privada** en
Windows. Abre el editor, genera un código de emparejamiento y escanea el QR que aparece con él ("Escanear
QR" en la app) o escribe el código en la tablet. Al escribirlo, la tablet
comprueba la huella del certificado del PC antes de fiarse; compárala con la que muestra el
editor.

El modo "Todos los usuarios" del instalador crea las reglas necesarias en el Firewall de Windows (solo
redes Privadas y la subred local). Con una instalación para un solo usuario, Windows pregunta la
primera vez que se activa el Wi-Fi: permite solo las redes Privadas.

## Modelo de seguridad (resumen)

- El dispositivo solo puede pedir "pulsar el botón `<id>`". Todo lo que se ejecuta está definido
  en la configuración local del PC; el dispositivo nunca envía comandos, rutas ni argumentos.
- Siempre se exige un token, incluso por USB. En el PC solo se guarda su hash.
- USB y Wi-Fi usan TLS con fijado del certificado; se comprueban `Origin` y `Host` en cada
  petición y en cada actualización a WebSocket.
- El Wi-Fi se limita a redes Privadas y direcciones privadas; los códigos de emparejamiento
  caducan y tienen límite de intentos.
- Sin drivers de kernel, sin permisos de administrador, sin plugin de shell, capacidades mínimas
  de Tauri.

Detalles en [SECURITY.md](SECURITY.md) y [docs/architecture.md](docs/architecture.md).

## Requisitos

- Windows 10 u 11.
- Un dispositivo Android (para el modo USB se usa Android Debug Bridge).

## Compilar desde el código

Necesitas [Node.js](https://nodejs.org), [pnpm](https://pnpm.io), [Rust](https://rustup.rs) y los
[requisitos de Tauri 2](https://tauri.app/start/prerequisites/) para Windows.

```bash
pnpm install
pnpm tauri dev      # ejecutar la app del PC
pnpm tauri build    # compilación de producción
```

La app Android es un proyecto Gradle en `android/`. Gradle necesita `ANDROID_HOME` apuntando al
SDK de Android; consulta [docs/device-testing.md](docs/device-testing.md) y
[android/README.md](android/README.md).

Estructura: `src/` interfaz del editor, `src-tauri/` app en Rust, `panel/` panel de la tablet,
`android/` app Android, `docs/`, `assets/`.

## Contribuir

Lee [CONTRIBUTING.md](CONTRIBUTING.md). Las contribuciones exigen firmar el [CLA](CLA.md).

## Licencia

[GPL-3.0-only](LICENSE).

El paquete de iconos es un subconjunto de [Tabler Icons](https://github.com/tabler/tabler-icons) (MIT, Copyright (c) Paweł Kuna); el texto de su licencia viaja con los iconos en `src-tauri/assets/tabler-icons.json`.
