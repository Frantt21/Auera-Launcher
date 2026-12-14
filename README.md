<p align="center">
  <img src="assets/icon.png" width="150" alt="Auera Launcher">
</p>

<h1 align="center">Auera Launcher</h1>

<p align="center">Launcher de juegos offline para Windows y Linux, con biblioteca local, integración con Proton y modo consola para mandos.</p>

## Características

- **Bibliotecas**: escaneo manual de Steam, Epic Games, Heroic, Hydra y accesos `.desktop` de Linux.
- **Carpetas vigiladas**: cada subcarpeta con ejecutable se propone como juego.
- **Arte y metadatos**: portadas, héroes, logos e iconos desde SteamGridDB; capturas y fondos desde RAWG; nivel de ProtonDB. Todo cacheado en disco.
- **Lanzamiento**: nativo en Linux o vía Proton/Wine, con `STEAM_COMPAT_DATA_PATH`, `WINEPREFIX`, GameMode y MangoHud opcionales.
- **Prefijos Wine**: detección en Steam, Hydra, Heroic y carpetas locales; edición manual, re-detección y creación cuando falta.
- **Interfaz**: biblioteca con filtros y orden persistentes, fondos animados, ficha con el arte y el acento del juego, ajustes y español/inglés.
- **Modo consola**: navegación completa con mando, carrusel y galería de capturas, ajustes adaptados y repetición al mantener las direcciones.
- **Mandos**: XInput, DualShock y DualSense con mapeado configurable.

## Tecnología

Tauri 2 (Rust) + Svelte 5 + Vite.

## Requisitos

- Node.js y Rust 1.90 o superior.
- Windows: WebView2 y MSVC.
- Linux: dependencias de Tauri/WebKitGTK, `pkg-config` y `libudev` para mandos.

## Desarrollo

```bash
npm install
npm run tauri dev
```

Solo la interfaz:

```bash
npm run dev
```

## Compilación

```bash
npm run tauri build
```

Para un binario autónomo con el frontend embebido:

```bash
npm run build
cargo build --release --manifest-path src-tauri/Cargo.toml --features custom-protocol
```

En Windows se pueden usar `build.ps1` y `build-release.ps1`, que preparan el entorno MSVC. Un `cargo build` sin `custom-protocol` espera Vite en `http://localhost:1420`.

## Pruebas

```bash
cd src-tauri
cargo test
```

## APIs

Las claves se leen de `.env` al compilar (`STEAMGRIDDB_API_KEY`, `RAWG_API_KEY`). SteamGridDB también se puede configurar en Ajustes → Integraciones; la clave se guarda en `config.json`. Sin claves, el escaneo y el lanzamiento siguen funcionando, pero no se descargan arte ni capturas.

## Datos locales

Se guardan en la carpeta de configuración del sistema, subcarpeta `auera`:

- Linux: `~/.config/auera`
- Windows: `%APPDATA%\auera`

La biblioteca, las carpetas y las preferencias viven en `auera.db` (SQLite). `config.json`, `protondb.json`, `accents.json` y las cachés de arte siguen en JSON. Al abrir una instalación anterior, los `library.json`, `folders.json` y `prefs.json` se importan una sola vez y se conservan como `.bak`.

## Licencia

GPL-3.0. Consulta [LICENSE](LICENSE).
