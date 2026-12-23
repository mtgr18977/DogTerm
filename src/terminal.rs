//! Uma sessão de terminal: ConPTY (Windows) ou PTY Unix + emulador VT do alacritty_terminal.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use alacritty_terminal::event::{Event, EventListener, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Notifier};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{self, Term};
use alacritty_terminal::tty;
use winit::event_loop::EventLoopProxy;

use alacritty_terminal::event_loop::Msg;

use crate::config::Config;
use crate::farejadas::NodeId;
use crate::osc::ScanPty;

/// Eventos que chegam à thread da interface.
pub enum UserEvent {
    Term(NodeId, Event),
    /// O shell anunciou uma nova pasta atual.
    Cwd(NodeId, PathBuf),
    /// O tema do Omarchy mudou.
    SystemTheme,
}

impl std::fmt::Debug for UserEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UserEvent::Term(id, e) => write!(f, "Term({id}, {e:?})"),
            UserEvent::Cwd(id, p) => write!(f, "Cwd({id}, {})", p.display()),
            UserEvent::SystemTheme => write!(f, "SystemTheme"),
        }
    }
}

#[derive(Clone)]
pub struct Listener {
    id: NodeId,
    proxy: EventLoopProxy<UserEvent>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.proxy.send_event(UserEvent::Term(self.id, event));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridSize {
    pub columns: usize,
    pub lines: usize,
    pub cell_width: f32,
    pub cell_height: f32,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.columns
    }
}

impl GridSize {
    fn window_size(&self) -> WindowSize {
        WindowSize {
            num_lines: self.lines as u16,
            num_cols: self.columns as u16,
            cell_width: self.cell_width as u16,
            cell_height: self.cell_height as u16,
        }
    }
}

pub struct Session {
    pub term: Arc<FairMutex<Term<Listener>>>,
    notifier: Notifier,
    size: GridSize,
    /// Cópia do lado mestre do PTY, para achar a pasta do shell.
    #[cfg(unix)]
    master: Option<std::fs::File>,
}

impl Session {
    pub fn spawn(
        config: &Config,
        id: NodeId,
        size: GridSize,
        proxy: EventLoopProxy<UserEvent>,
        command: Option<(String, Vec<String>)>,
        cwd: Option<PathBuf>,
    ) -> io::Result<Self> {
        let listener = Listener {
            id,
            proxy: proxy.clone(),
        };
        let shell = command
            .or_else(|| config.shell_program().map(shell_integration))
            .map(|(program, args)| tty::Shell::new(program, args));

        let mut env = HashMap::new();
        env.insert("COLORTERM".to_string(), "truecolor".to_string());
        env.insert("TERM_PROGRAM".to_string(), "DogTerm".to_string());
        // cmd.exe: o prompt anuncia a pasta atual (OSC 9;9), como no Windows Terminal.
        if cfg!(windows) && std::env::var_os("PROMPT").is_none() {
            env.insert("PROMPT".to_string(), "$E]9;9;$P$E\\$P$G".to_string());
        }
        if cfg!(unix) {
            // Aberto pelo menu, o DogTerm não herda TERM (ou herda "linux").
            env.insert("TERM".to_string(), "xterm-256color".to_string());
        }
        // Um .app do macOS não herda o idioma, e sem isto os acentos quebram.
        if cfg!(target_os = "macos")
            && ["LANG", "LC_ALL", "LC_CTYPE"]
                .iter()
                .all(|v| std::env::var_os(v).is_none())
        {
            env.insert("LC_CTYPE".to_string(), "UTF-8".to_string());
        }
        env.insert(
            "TERM_PROGRAM_VERSION".to_string(),
            env!("CARGO_PKG_VERSION").to_string(),
        );

        // `..Default::default()` preenche `escape_args`, que só existe no Windows.
        #[allow(clippy::needless_update)]
        let options = tty::Options {
            shell,
            working_directory: cwd.filter(|p| p.is_dir()),
            drain_on_exit: true,
            env,
            ..Default::default()
        };

        let pty = tty::new(&options, size.window_size(), id)?;
        #[cfg(unix)]
        let master = pty.file().try_clone().ok();
        let pty = ScanPty::new(
            pty,
            Arc::new(move |path| {
                let _ = proxy.send_event(UserEvent::Cwd(id, path));
            }),
        );
        let term_config = term::Config {
            scrolling_history: config.historico,
            ..Default::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(
            term_config,
            &size,
            listener.clone(),
        )));
        let event_loop = EventLoop::new(term.clone(), listener, pty, options.drain_on_exit, false)?;
        let notifier = Notifier(event_loop.channel());
        event_loop.spawn();

        Ok(Self {
            term,
            notifier,
            size,
            #[cfg(unix)]
            master,
        })
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.notifier.notify(bytes);
    }

    /// Pasta atual do shell, perguntada ao sistema (`None` no Windows).
    pub fn cwd(&self) -> Option<PathBuf> {
        #[cfg(unix)]
        return crate::platform::foreground_cwd(self.master.as_ref()?);
        #[cfg(not(unix))]
        None
    }

    pub fn shutdown(&self) {
        let _ = self.notifier.0.send(Msg::Shutdown);
    }

    pub fn resize(&mut self, size: GridSize) {
        if size == self.size || size.columns == 0 || size.lines == 0 {
            return;
        }
        self.size = size;
        self.term.lock().resize(size);
        self.notifier.on_resize(size.window_size());
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// PowerShell: embrulha o prompt (inclusive o do perfil do usuário) para anunciar
/// a pasta atual com OSC 9;9. Funciona no PowerShell 7 e no Windows PowerShell 5.1.
const PWSH_INTEGRATION: &str = "$__dogtermPrompt=$function:prompt;function global:prompt{$l=$executionContext.SessionState.Path.CurrentLocation;if($l.Provider.Name -eq 'FileSystem'){[Console]::Write([char]27+']9;9;'+[char]34+$l.ProviderPath+[char]34+[char]7)};& $__dogtermPrompt}";

fn shell_integration((program, mut args): (String, Vec<String>)) -> (String, Vec<String>) {
    let exe = program
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(&program)
        .to_ascii_lowercase();
    let is_pwsh = matches!(
        exe.as_str(),
        "pwsh" | "pwsh.exe" | "powershell" | "powershell.exe"
    );
    let has_command = args.iter().any(|a| {
        let a = a.to_ascii_lowercase();
        a == "-command" || a == "-c" || a == "-file" || a == "-f" || a == "-encodedcommand"
    });
    if is_pwsh && !has_command {
        args.extend([
            "-NoExit".to_string(),
            "-Command".to_string(),
            PWSH_INTEGRATION.to_string(),
        ]);
    }
    (program, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integration_only_for_plain_powershell() {
        let (_, a) = shell_integration((
            "C:\\Program Files\\PowerShell\\7\\pwsh.exe".into(),
            vec!["-NoLogo".into()],
        ));
        assert_eq!(a.len(), 4);
        let (_, a) = shell_integration(("pwsh.exe".into(), vec!["-Command".into(), "ls".into()]));
        assert_eq!(a.len(), 2);
        let (_, a) = shell_integration(("cmd.exe".into(), vec![]));
        assert!(a.is_empty());
    }
}
