//! Opções da linha de comando.

use std::path::PathBuf;

#[derive(Debug, PartialEq)]
pub struct Args {
    pub screenshot: Option<PathBuf>,
    /// Programa e argumentos a executar no lugar do shell.
    pub command: Option<(String, Vec<String>)>,
    pub delay_ms: u64,
    pub mode: Option<String>,
    pub accent: Option<String>,
    pub demo_farejadas: bool,
    /// Força a escala da tela (1.25 = 125%), para os testes do CI.
    pub scale: Option<f32>,
    pub working_directory: Option<PathBuf>,
    pub app_id: Option<String>,
    pub title: Option<String>,
    pub version: bool,
    pub help: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            screenshot: None,
            command: None,
            delay_ms: 2500,
            mode: None,
            accent: None,
            demo_farejadas: false,
            scale: None,
            working_directory: None,
            app_id: None,
            title: None,
            version: false,
            help: false,
        }
    }
}

pub const HELP: &str = "\
Uso: dogterm [opções] [-e programa argumentos...]

  -e programa args...        Executa um programa no lugar do shell (deve ser a última opção)
  --command \"cmd\"            Executa uma linha de comando pelo shell do sistema
  --working-directory pasta  Abre nesta pasta
  --title título             Título fixo da janela
  --app-id id                app_id no Wayland, WM_CLASS no X11
  --modo claro|escuro
  --acento caramelo|oceano|floresta|lavanda|cereja|grafite
  --screenshot arquivo.png [--delay ms] [--demo-farejadas] [--escala 1.25]";

/// Linha de comando executada pelo shell do sistema.
fn shell_command(cmd: String) -> (String, Vec<String>) {
    if cfg!(windows) {
        ("cmd.exe".into(), vec!["/C".into(), cmd])
    } else {
        ("/bin/sh".into(), vec!["-c".into(), cmd])
    }
}

/// Aceita `--opção valor` e `--opção=valor`.
pub fn parse(args: impl IntoIterator<Item = String>) -> Args {
    let mut out = Args::default();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n.to_string(), Some(v.to_string())),
            _ => (arg, None),
        };
        match name.as_str() {
            "-e" => {
                // Tudo o que vem depois é do programa.
                if let Some(program) = it.next() {
                    out.command = Some((program, it.by_ref().collect()));
                }
            }
            "--demo-farejadas" => out.demo_farejadas = true,
            "--version" | "-V" => out.version = true,
            "--help" | "-h" => out.help = true,
            "--screenshot"
            | "--command"
            | "--delay"
            | "--escala"
            | "--scale"
            | "--modo"
            | "--mode"
            | "--acento"
            | "--accent"
            | "--working-directory"
            | "--app-id"
            | "--class"
            | "--title" => {
                let Some(value) = inline.or_else(|| it.next()) else {
                    log::warn!("faltou o valor de {name}");
                    continue;
                };
                match name.as_str() {
                    "--screenshot" => out.screenshot = Some(value.into()),
                    "--command" => out.command = Some(shell_command(value)),
                    "--delay" => out.delay_ms = value.parse().unwrap_or(out.delay_ms),
                    "--escala" | "--scale" => out.scale = value.parse().ok(),
                    "--modo" | "--mode" => out.mode = Some(value),
                    "--acento" | "--accent" => out.accent = Some(value),
                    "--working-directory" => {
                        out.working_directory = std::path::absolute(value).ok();
                    }
                    "--title" => out.title = Some(value),
                    _ => out.app_id = Some(value),
                }
            }
            other => log::warn!("argumento ignorado: {other}"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Args {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn exec_takes_the_rest_verbatim() {
        let a = p(&[
            "--app-id=org.omarchy.btop",
            "-e",
            "bash",
            "-c",
            "a=1; echo $a",
            "--title",
        ]);
        assert_eq!(a.app_id.as_deref(), Some("org.omarchy.btop"));
        assert_eq!(
            a.command,
            Some((
                "bash".into(),
                vec!["-c".into(), "a=1; echo $a".into(), "--title".into()]
            ))
        );
        assert_eq!(a.title, None);
    }

    #[test]
    fn values_inline_or_separate() {
        assert_eq!(p(&["--title=a=b"]).title.as_deref(), Some("a=b"));
        assert_eq!(p(&["--title", "x"]).title.as_deref(), Some("x"));
        assert_eq!(p(&["--delay", "10"]).delay_ms, 10);
        assert_eq!(p(&["--escala", "1.25"]).scale, Some(1.25));
        assert_eq!(p(&["--title"]).title, None);
    }
}
