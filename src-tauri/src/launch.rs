use std::path::PathBuf;
use std::process::{Child, Command};

use crate::model::Game;
use crate::prefix::{self, Proton};

/// Ajustes globales de lanzamiento (solo se usan en Linux para Wine, MangoHud
/// y GameMode; en otros sistemas quedan en sus valores por defecto).
pub struct LaunchOptions {
    pub wine_debug: String,
    pub wine_dll_overrides: String,
    pub mangohud: bool,
    pub mangohud_config: String,
    pub gamemode: bool,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            wine_debug: "-all".into(),
            wine_dll_overrides: String::new(),
            mangohud: false,
            mangohud_config: String::new(),
            gamemode: false,
        }
    }
}

pub struct Plan {
    program: PathBuf,
    args: Vec<String>,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    gamemode: bool,
    mangohud: bool,
}

impl Plan {
    pub fn spawn(&self) -> Result<Child, String> {
        let (program, args) = self.command();
        let mut command = Command::new(program);
        command.args(args).current_dir(&self.cwd);
        for (key, value) in &self.env {
            command.env(key, value);
        }
        // Grupo propio para poder cerrar el juego (y sus hijos de Proton) de una vez.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        command.spawn().map_err(|e| e.to_string())
    }

    /// MangoHud y GameMode se aplican envolviendo el comando si sus binarios
    /// están instalados; si no, se lanza el juego igualmente.
    fn command(&self) -> (PathBuf, Vec<String>) {
        let mut program = self.program.clone();
        let mut args = self.args.clone();
        if self.gamemode && cfg!(unix) {
            if let Some(gamemoderun) = which("gamemoderun") {
                let mut wrapped = Vec::with_capacity(args.len() + 1);
                wrapped.push(program.to_string_lossy().to_string());
                wrapped.extend(args.iter().cloned());
                program = gamemoderun;
                args = wrapped;
            }
        }
        if self.mangohud && cfg!(unix) {
            if let Some(mangohud) = which("mangohud") {
                let mut wrapped = Vec::with_capacity(args.len() + 1);
                wrapped.push(program.to_string_lossy().to_string());
                wrapped.extend(args.iter().cloned());
                program = mangohud;
                args = wrapped;
            }
        }
        (program, args)
    }
}

fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(program);
        if candidate.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(meta) = candidate.metadata() {
                    if meta.permissions().mode() & 0o111 == 0 {
                        continue;
                    }
                }
            }
            return Some(candidate);
        }
    }
    None
}

fn mangohud_env(env: &mut Vec<(String, String)>, options: &LaunchOptions) {
    if options.mangohud {
        env.push(("MANGOHUD".into(), "1".into()));
        if !options.mangohud_config.trim().is_empty() {
            env.push(("MANGOHUD_CONFIG".into(), options.mangohud_config.clone()));
        }
    }
}

/// Construye el comando de arranque, usando Proton para juegos de Windows en Linux.
pub fn plan(game: &Game, protons: &[Proton], options: &LaunchOptions) -> Result<Plan, String> {
    let executable = game
        .executable
        .clone()
        .ok_or("El juego no tiene ejecutable")?;
    let cwd = executable
        .parent()
        .unwrap_or(&game.install_dir)
        .to_path_buf();

    if cfg!(windows) || !game.needs_wine() {
        return native(executable, cwd, options);
    }

    let proton = match game.proton.as_ref() {
        Some(name) => protons
            .iter()
            .find(|p| &p.name == name)
            .ok_or_else(|| format!("El Proton configurado no está instalado: {name}"))?,
        None => protons.first().ok_or("No se encontró Proton instalado")?,
    };

    // Se usa el prefijo configurado tal cual: nunca se sustituye por otro en silencio.
    let prefix = match game.prefix.as_deref() {
        Some(path) => {
            let path = prefix::expand(&path.to_string_lossy());
            if !path.is_dir() {
                return Err(format!("El prefijo no existe: {}", path.display()));
            }
            path
        }
        None => return Err("El juego no tiene prefijo; créalo en la ficha".into()),
    };
    let compat = prefix::compat_dir(&prefix);
    let steam_root = proton.steam_root().unwrap_or_default();

    let mut env = vec![
        (
            "STEAM_COMPAT_CLIENT_INSTALL_PATH".into(),
            steam_root.to_string_lossy().to_string(),
        ),
        (
            "STEAM_COMPAT_DATA_PATH".into(),
            compat.to_string_lossy().to_string(),
        ),
        ("WINEPREFIX".into(), prefix.to_string_lossy().to_string()),
    ];
    if !options.wine_debug.trim().is_empty() {
        env.push(("WINEDEBUG".into(), options.wine_debug.clone()));
    }
    if !options.wine_dll_overrides.trim().is_empty() {
        env.push((
            "WINEDLLOVERRIDES".into(),
            options.wine_dll_overrides.clone(),
        ));
    }
    mangohud_env(&mut env, options);

    Ok(Plan {
        program: proton.script(),
        args: vec!["run".into(), executable.to_string_lossy().to_string()],
        cwd,
        env,
        gamemode: options.gamemode && cfg!(unix),
        mangohud: options.mangohud && cfg!(unix),
    })
}

fn native(executable: PathBuf, cwd: PathBuf, options: &LaunchOptions) -> Result<Plan, String> {
    if !executable.exists() {
        return Err(format!("No existe {}", executable.display()));
    }
    let (program, args) = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if executable.extension().and_then(|e| e.to_str()) == Some("sh") {
                let meta = std::fs::metadata(&executable).map_err(|e| e.to_string())?;
                if meta.permissions().mode() & 0o111 == 0 {
                    (
                        PathBuf::from("/bin/sh"),
                        vec![executable.to_string_lossy().to_string()],
                    )
                } else {
                    (executable, Vec::new())
                }
            } else {
                (executable, Vec::new())
            }
        }
        #[cfg(not(unix))]
        {
            (executable, Vec::new())
        }
    };
    let mut env = Vec::new();
    mangohud_env(&mut env, options);
    Ok(Plan {
        program,
        args,
        cwd,
        env,
        gamemode: options.gamemode && cfg!(unix),
        mangohud: options.mangohud && cfg!(unix),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Platform, Source};

    fn juego(prefix: Option<&str>) -> Game {
        let mut game = Game::new(
            "test".into(),
            "Test".into(),
            Source::Manual,
            PathBuf::from("/tmp"),
        );
        game.platform = Platform::Windows;
        game.executable = Some(PathBuf::from("/tmp/juego.exe"));
        game.prefix = prefix.map(PathBuf::from);
        game
    }

    #[test]
    fn el_prefijo_configurado_no_se_sustituye() {
        let protons = vec![Proton {
            name: "Proton".into(),
            dir: PathBuf::from("/tmp"),
        }];
        let options = LaunchOptions::default();
        let err = plan(&juego(Some("/tmp/prefijo-que-no-existe")), &protons, &options)
            .err()
            .unwrap_or_default();
        assert!(err.contains("no existe"), "{err}");

        let err = plan(&juego(None), &protons, &options).err().unwrap_or_default();
        assert!(err.contains("no tiene prefijo"), "{err}");

        let home = dirs::home_dir().expect("home").join("no-existe-aqui");
        let err = plan(&juego(Some("~/no-existe-aqui")), &protons, &options)
            .err()
            .unwrap_or_default();
        assert!(err.contains(&home.display().to_string()), "{err}");
    }
}
