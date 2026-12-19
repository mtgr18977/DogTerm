//! Configuração em TOML: %APPDATA%\DogTerm\config.toml (ou ~/.config/dogterm no Linux).

use serde::Deserialize;
use std::path::PathBuf;

use crate::theme::{Mode, Theme, accent_by_id};

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Config {
    /// "escuro", "claro" ou "sistema".
    pub modo: String,
    /// caramelo, oceano, floresta, lavanda, cereja, grafite.
    pub acento: String,
    pub fonte: Option<String>,
    pub tamanho_fonte: f32,
    /// Programa do shell, por exemplo "pwsh.exe" ou "wsl.exe".
    pub shell: Option<String>,
    pub shell_args: Vec<String>,
    pub historico: usize,
    /// Reabrir as farejadas da última vez ao iniciar.
    pub restaurar: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            modo: "sistema".into(),
            acento: "caramelo".into(),
            fonte: None,
            tamanho_fonte: 15.0,
            shell: None,
            shell_args: Vec::new(),
            historico: 10_000,
            restaurar: true,
        }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return Some(PathBuf::from(appdata).join("DogTerm").join("config.toml"));
        }
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("dogterm").join("config.toml"))
    }

    /// Onde a árvore de farejadas é salva entre execuções.
    pub fn farejadas_path() -> Option<PathBuf> {
        Some(Self::path()?.with_file_name("farejadas.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).unwrap_or_else(|e| {
                log::warn!("config inválida em {}: {e}", path.display());
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    pub fn mode(&self, system: Option<winit::window::Theme>) -> Mode {
        match self.modo.to_lowercase().as_str() {
            "claro" | "light" => Mode::Light,
            "escuro" | "dark" => Mode::Dark,
            _ => match system {
                Some(winit::window::Theme::Light) => Mode::Light,
                _ => Mode::Dark,
            },
        }
    }

    pub fn theme(&self, system: Option<winit::window::Theme>) -> Theme {
        Theme::new(self.mode(system), accent_by_id(&self.acento))
    }

    /// Shell padrão: PowerShell 7 se existir, senão Windows PowerShell.
    pub fn shell_program(&self) -> Option<(String, Vec<String>)> {
        if let Some(s) = &self.shell {
            return Some((s.clone(), self.shell_args.clone()));
        }
        #[cfg(windows)]
        {
            let pwsh = which("pwsh.exe");
            let program = pwsh.unwrap_or_else(|| "powershell.exe".into());
            return Some((program, vec!["-NoLogo".into()]));
        }
        #[allow(unreachable_code)]
        None
    }
}

#[cfg(windows)]
fn which(exe: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(exe))
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_partial_config() {
        let c = Config::parse("modo = \"claro\"\nacento = \"oceano\"\n").unwrap();
        assert_eq!(c.mode(None), Mode::Light);
        assert_eq!(c.theme(None).accent.id, "oceano");
        assert_eq!(c.tamanho_fonte, 15.0);
    }

    #[test]
    fn system_mode_follows_window_theme() {
        let c = Config::default();
        assert_eq!(c.mode(Some(winit::window::Theme::Light)), Mode::Light);
        assert_eq!(c.mode(None), Mode::Dark);
    }
}
