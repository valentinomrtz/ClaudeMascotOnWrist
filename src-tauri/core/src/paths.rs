//! Rutas de TOW. Toda la lógica recibe las rutas como parámetro; estas
//! funciones solo calculan los valores por defecto a partir del entorno.

use std::env;
use std::path::PathBuf;

/// Rutas de los ficheros propios de TOW.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TowPaths {
    pub usage: PathBuf,
    pub chain: PathBuf,
    pub share: PathBuf,
    /// Estado de actividad de la mascota (§10.1).
    pub activity: PathBuf,
    /// Cola de eventos del modo «Fuera» (§9): `<id>.json` y `<id>.answer.json`.
    pub pending: PathBuf,
    /// Petición de «Parar» desde el reloj (§11.2): `{ts}`.
    pub stop: PathBuf,
}

impl TowPaths {
    /// Rutas por defecto (`%LOCALAPPDATA%\TOW\...`).
    pub fn from_env() -> Self {
        Self::in_dir(tow_data_dir())
    }

    /// Rutas dentro de un directorio concreto (tests).
    pub fn in_dir(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        TowPaths {
            usage: dir.join("usage.json"),
            chain: dir.join("chain.json"),
            share: dir.join("share.json"),
            activity: dir.join("activity.json"),
            pending: dir.join("pending"),
            stop: dir.join("stop.json"),
        }
    }
}

fn non_empty_var(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn home_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        non_empty_var("USERPROFILE").or_else(|| non_empty_var("HOME"))
    } else {
        non_empty_var("HOME")
    }
}

/// `%LOCALAPPDATA%\TOW`. Fuera de Windows (solo para desarrollo y tests):
/// `$XDG_DATA_HOME/TOW` o `~/.local/share/TOW`.
pub fn tow_data_dir() -> PathBuf {
    let base = if cfg!(windows) {
        non_empty_var("LOCALAPPDATA")
            .or_else(|| home_dir().map(|h| h.join("AppData").join("Local")))
    } else {
        non_empty_var("XDG_DATA_HOME")
            .or_else(|| home_dir().map(|h| h.join(".local").join("share")))
    };
    base.unwrap_or_else(env::temp_dir).join("TOW")
}

pub fn usage_path() -> PathBuf {
    tow_data_dir().join("usage.json")
}

pub fn chain_path() -> PathBuf {
    tow_data_dir().join("chain.json")
}

pub fn share_path() -> PathBuf {
    tow_data_dir().join("share.json")
}

/// `$CLAUDE_CONFIG_DIR/settings.json` o `~/.claude/settings.json`.
pub fn claude_settings_path() -> PathBuf {
    if let Some(dir) = non_empty_var("CLAUDE_CONFIG_DIR") {
        return dir.join("settings.json");
    }
    home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".claude")
        .join("settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_dir_names() {
        let p = TowPaths::in_dir("/x/TOW");
        assert!(p.usage.ends_with("TOW/usage.json"));
        assert!(p.chain.ends_with("TOW/chain.json"));
        assert!(p.share.ends_with("TOW/share.json"));
        assert!(p.activity.ends_with("TOW/activity.json"));
        assert!(p.pending.ends_with("TOW/pending"));
    }

    #[test]
    fn defaults_end_with_expected_names() {
        assert!(tow_data_dir().ends_with("TOW"));
        assert!(usage_path().ends_with("TOW/usage.json"));
        assert!(chain_path().ends_with("TOW/chain.json"));
        assert!(claude_settings_path().ends_with("settings.json"));
    }
}
