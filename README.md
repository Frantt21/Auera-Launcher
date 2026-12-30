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
- **Cuenta y sincronización**: perfil con Supabase Auth y sincronización de biblioteca, horas, favoritos, nombres personalizados, borrados, carpetas y preferencias entre equipos.

## Tecnología

Tauri 2 (Rust) + Svelte 5 + Vite.

## Requisitos

- Node.js y Rust 1.90 o superior.
- Windows: WebView2 y MSVC.
- Linux: dependencias de Tauri/WebKitGTK, `pkg-config`, `libudev` para mandos y `gst-plugins-base`/`gst-plugins-good` para los sonidos de navegación de WebKitGTK (en Arch/CachyOS: `sudo pacman -S --needed gst-plugins-base gst-plugins-good`).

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

## Cuenta y sincronización

Define `SUPABASE_URL` y `PUBLISHABLE_KEY` en `.env` antes de compilar. La clave publicable se usa en el cliente; la clave secreta nunca se incluye en la aplicación. Ejecuta [`supabase/schema.sql`](supabase/schema.sql) en el editor SQL del proyecto para crear `public.auera_sync` con sus políticas RLS. Si ya la habías ejecutado antes, vuelve a ejecutarlo: la tabla gana `username`, `nickname`, las columnas de estado `playing_game_id`, `playing_game_title`, `playing_since` y `presence_updated_at`, el índice único para el nombre de usuario y la función `auera_username_available`.

La sincronización une juegos y carpetas, conserva las horas máximas, resuelve favoritos y preferencias por su última modificación y propaga los borrados mediante marcas de tiempo (`deleted_games`) para que un juego eliminado no reaparezca al sincronizar. Un juego solo vuelve si se añade o detecta de nuevo después del borrado. El estado «jugando ahora» se envía a `auera_sync` al iniciar el juego, se refresca con un pulso cada 2 minutos mientras el launcher sigue abierto, se limpia al cerrar el juego, al arrancar el launcher y antes de salir de él, y se muestra en el perfil de la cuenta. El trigger de `schema.sql` guarda el pulso con hora del servidor y `pg_cron` limpia automáticamente los estados con más de 2 minutos sin latido; si Supabase no permite habilitar `pg_cron`, habilita la integración Cron y vuelve a ejecutar el esquema. La sesión se guarda en `cloud_session.json` dentro de la carpeta de datos local.

El registro pide correo, nombre de usuario (3-24 caracteres, letras/números/`_`), apodo, contraseña de al menos 8 caracteres con letras y números, y su confirmación; el nombre de usuario es único y se guarda junto al apodo en `auera_sync`. Añade `auera://auth/callback` en **Authentication → URL Configuration → Redirect URLs** de Supabase. El launcher registra el esquema `auera://` al iniciarse y procesa el enlace mediante PKCE: ábrelo en el mismo equipo donde creaste la cuenta. Si el enlace caduca o no se abre, solicita un correo nuevo.

## Datos locales

Se guardan en la carpeta de configuración del sistema, subcarpeta `auera`:

- Linux: `~/.config/auera`
- Windows: `%APPDATA%\auera`

La biblioteca, las carpetas y las preferencias viven en `auera.db` (SQLite). `config.json`, `protondb.json`, `accents.json` y las cachés de arte siguen en JSON. Al abrir una instalación anterior, los `library.json`, `folders.json` y `prefs.json` se importan una sola vez y se conservan como `.bak`.

## Licencia

GPL-3.0. Consulta [LICENSE](LICENSE).
