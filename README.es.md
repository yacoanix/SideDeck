<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-horizontal-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/logo-horizontal-light.svg" />
    <img alt="SideDeck" src="assets/logo-horizontal-light.svg" width="480" />
  </picture>
</p>

<p align="center">
  <a href="LICENSE"><img alt="Licencia: GPL-3.0-only" src="https://img.shields.io/badge/license-GPL--3.0--only-blue" /></a>
  <a href="https://github.com/yacoanix/SideDeck/releases"><img alt="Última versión" src="https://img.shields.io/github/v/release/yacoanix/SideDeck?include_prereleases&amp;sort=semver&amp;filter=v*&amp;label=release" /></a>
  <a href="https://github.com/yacoanix/SideDeck/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/yacoanix/SideDeck/ci.yml?branch=develop&amp;label=CI" /></a>
  <img alt="Plataforma: Windows 10/11 y Android" src="https://img.shields.io/badge/platform-Windows%2010%2F11%20%7C%20Android-lightgrey" />
</p>

<p align="center"><a href="README.md">English</a> | Español</p>

Convierte un móvil o tablet Android antiguo en un accesorio para tu PC con Windows: una **pantalla
de sensores en vivo** y **páginas de botones programables** al estilo Stream Deck.

## Estado

**Beta abierta** (`0.1.0-beta.x`). Se puede probar, pero espera cambios incompatibles y asperezas.
[Avisa de los problemas](https://github.com/yacoanix/SideDeck/issues); los de seguridad, [en
privado](SECURITY.md).

## Descarga e instalación

Descarga los archivos de la [página de Releases](https://github.com/yacoanix/SideDeck/releases)
(las betas aparecen como "Pre-release"; la entrada "Updater feed" no es una descarga):

- `SideDeck_<versión>_x64-setup.exe` para el PC (Windows 10 u 11 de 64 bits).
- `SideDeck-<versión>.apk` para el móvil o la tablet (Android 8.0 o posterior).
- `SHA256SUMS.txt` para comprobarlos.

**Comprueba la descarga** en PowerShell y compara el resultado con la línea de ese archivo en
`SHA256SUMS.txt` (da igual mayúsculas o minúsculas):

```powershell
Get-FileHash .\SideDeck_<versión>_x64-setup.exe -Algorithm SHA256
```

**PC.** El instalador no lleva firma Authenticode, así que Windows SmartScreen avisa de un editor
desconocido y algún antivirus puede marcarlo. Si la suma coincide, elige **Más información >
Ejecutar de todas formas**. No desactives el antivirus; si bloquea el archivo, abre una incidencia.

El instalador es para todos los usuarios del PC: pide permiso de administrador e instala en Archivos
de programa (en ningún otro sitio, porque el servicio de sensores se ejecuta desde ahí). Instala
SideDeck, su servicio de sensores y, en las CPU que el servicio sabe leer, el instalador oficial de
[PawnIO](https://pawnio.eu). Al desinstalar SideDeck se quita el servicio y se conserva PawnIO, que
otros programas pueden usar.

**Tablet.** Descarga el APK en el dispositivo, ábrelo y permite a tu navegador o gestor de archivos
**instalar apps desconocidas** cuando Android lo pida. Después [conéctala](#conectar-la-tablet). La
app del PC se actualiza cuando se lo pides; para actualizar la de Android, instala el APK nuevo encima.

### Qué funciona hoy

- **Pantalla de sensores** con GPU, CPU y RAM, leídos de forma nativa por SideDeck sin programas
  externos: GPU NVIDIA mediante NVML (la biblioteca que trae el driver de la gráfica), GPU AMD e
  Intel mediante las estadísticas de GPU del propio Windows (experimental), carga por
  hilo y reloj de la CPU, y RAM.
- **Páginas de botones** en la tablet, editadas en la app del PC: abrir programas, atajos de
  teclado, teclas multimedia, silenciar el micrófono, fijar el volumen, cambiar la salida de sonido, escribir textos, bloquear, suspender, reiniciar
  o apagar el PC, macros, carpetas y enlaces a otras páginas, con un segundo toque opcional para
  confirmar.
- **Copia de seguridad y duplicado:** exporta tus páginas, imágenes y la apariencia del panel a un
  archivo, impórtalo tras revisar todo lo que harían sus botones (se puede deshacer) y duplica
  botones y páginas.
- **Páginas automáticas:** la tablet muestra la página que elijas mientras un programa concreto, o
  cualquier juego, está en primer plano en el PC, y después vuelve.
- **App de bandeja y ventana de edición** en el PC (páginas, botones, dispositivos, emparejamiento,
  ajustes; en inglés y español).
- **Modo USB** mediante `adb reverse`, con TLS, fijado del certificado y un token que solo puede
  leer la app nativa de Android.
- **Modo Wi-Fi** con TLS, fijado del certificado, código de emparejamiento y descubrimiento
  automático. Solo funciona en redes que Windows clasifica como Privadas.
- **Protección contra quemado:** el desplazamiento de píxeles siempre está activo, el panel se
  pone en negro (y baja la retroiluminación) mientras el PC está bloqueado; sin conexión muestra un
  mensaje y a los 10 minutos deja de mantener la pantalla encendida; y la
  app pregunta si la pantalla es OLED/AMOLED para mostrar el aviso solo en esos casos.
- **Brillo de la tablet:** el de la propia tablet, o un nivel fijo elegido en el PC mientras se
  muestra SideDeck.
- Un panel ligero (HTML/CSS/JS plano) pensado para hardware antiguo.
- **Relojes analógicos con aguja** estilo coche y otros indicadores (anillo, LEDs, número, gráfica),
  con temas.
- Un **panel editable**: las páginas son cuadrículas que mezclan botones e indicadores, con vista
  previa en vivo.
- **Imágenes en los botones:** una imagen o SVG tuyo, el icono de un programa o un paquete de
  iconos incluido.
- **Actualizaciones desde la app** del PC, iniciadas por ti.
- **Temperatura y consumo de la CPU y FPS en juego** con el servicio de sensores propio de
  SideDeck: la CPU con el driver firmado [PawnIO](https://pawnio.eu) (AMD; Intel es experimental) y los FPS
  con eventos ETW de Windows. El instalador configura el servicio y PawnIO.

### Experimental y límites conocidos

- **La temperatura y el consumo de CPU Intel son experimentales:** nunca se han probado en hardware
  Intel. Si tienes un PC con Intel, abre una incidencia con el modelo de tu CPU y cómo se comparan
  los valores con [HWiNFO](https://www.hwinfo.com) en reposo y bajo carga, también si aparece `--`.
- **Las lecturas de GPU AMD e Intel son experimentales:** nunca se han probado en ese hardware.
  SideDeck muestra carga, VRAM y, si el driver los da, temperatura, velocidad del ventilador (rpm)
  y relojes. El consumo en vatios, el porcentaje del ventilador y los límites aparecen como `--`.
  MSI Afterburner y LibreHardwareMonitor siguen siendo opcionales: si usas alguno, se muestran sus
  valores de GPU y los de SideDeck solo rellenan los huecos. Si tienes una de estas gráficas, abre
  una incidencia con el modelo y cómo se comparan los valores con el Administrador de tareas. En
  portátiles con dos gráficas, leer cada segundo puede mantener despierta la dedicada; no se ha
  medido.
- La app de Android se ha probado en una Samsung Galaxy Tab A7 Lite; otros dispositivos pueden
  comportarse de otra forma.
- Ni el instalador ni los programas propios de SideDeck llevan firma Authenticode (ver
  [Descarga e instalación](#descarga-e-instalación)).

## Conectar la tablet

### USB (recomendado)

1. En el PC, descomprime las [SDK Platform-Tools](https://developer.android.com/tools/releases/platform-tools)
   de Google y añade su carpeta al `PATH` (no hace falta si ya tienes el SDK de Android); reinicia SideDeck.
2. En la tablet, activa las Opciones de desarrollador y la **Depuración USB**.
3. Conecta el cable y acepta la autorización de tu PC.
4. En la pestaña **Dispositivos** del editor pulsa **Añadir dispositivo** y escanea el QR que aparece ("Escanear QR" en la
   app) o escribe el código en la tablet.

Para que la tablet se encienda y abra SideDeck sola al conectarla, activa **Encender el dispositivo y abrir
SideDeck al conectarlo** en los ajustes del editor, y también **Iniciar con Windows** para que pase al arrancar el
PC. Quita el bloqueo de deslizar, pero nunca se salta un PIN, un patrón ni una contraseña.

Nota de seguridad: autorizar la depuración USB da a ese PC un acceso amplio al dispositivo.
Autoriza solo tu propio PC. Además, Android revoca estas autorizaciones tras unos 7 días salvo
que actives **Desactivar el tiempo límite de autorización de adb** en Opciones de desarrollador
(el nombre varía según el fabricante).

### Wi-Fi

No hacen falta Opciones de desarrollador. La red del PC debe estar configurada como **Privada** en
Windows. Activa el modo Wi-Fi en el editor, pulsa **Añadir dispositivo** en la pestaña **Dispositivos** y escanea el QR que
aparece ("Escanear QR" en la app) o escribe el código en la tablet. Al escribirlo, la tablet
comprueba la huella del certificado del PC antes de fiarse; compárala con la que muestra el editor.
Un solo escaneo empareja USB y Wi-Fi cuando ambos funcionan en ese momento.

El instalador crea las reglas necesarias en el Firewall de Windows (solo redes Privadas y la subred
local).

## Modelo de seguridad (resumen)

- El dispositivo solo puede pedir "pulsar el botón `<id>`". Todo lo que se ejecuta está definido
  en la configuración local del PC; el dispositivo nunca envía comandos, rutas ni argumentos.
- Siempre se exige un token, incluso por USB. En el PC solo se guarda su hash.
- USB y Wi-Fi usan TLS con fijado del certificado; se comprueban `Origin` y `Host` en cada
  petición y en cada actualización a WebSocket.
- El Wi-Fi se limita a redes Privadas y direcciones privadas; los códigos de emparejamiento
  caducan y tienen límite de intentos.
- La app no tiene permisos de administrador ni plugin de shell, y usa las capacidades mínimas de
  Tauri. La única parte privilegiada es el servicio de sensores, aparte, que solo lee, no admite
  ninguna entrada y usa el driver firmado de PawnIO.

Detalles en [SECURITY.md](SECURITY.md) y [docs/architecture.md](docs/architecture.md).

## Requisitos

- Windows 10 u 11 de 64 bits.
- Un móvil o tablet con Android 8.0 o posterior.
- Para el modo USB, las [SDK Platform-Tools](https://developer.android.com/tools/releases/platform-tools)
  de Android (`adb`) en el PC. SideDeck no las incluye.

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
