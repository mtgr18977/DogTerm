//! Uma sessão de terminal: ConPTY (Windows) ou PTY Unix + emulador VT do alacritty_terminal.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::sync::Arc;

use alacritty_terminal::event::{Event, EventListener, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Notifier};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{self, Term};
use alacritty_terminal::tty;
use winit::event_loop::EventLoopProxy;

use crate::config::Config;

/// Eventos que chegam à thread da interface.
pub enum UserEvent {
    Term(Event),
}

impl std::fmt::Debug for UserEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UserEvent::Term(e) => write!(f, "Term({e:?})"),
        }
    }
}

#[derive(Clone)]
pub struct Listener {
    proxy: EventLoopProxy<UserEvent>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.proxy.send_event(UserEvent::Term(event));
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
}

impl Session {
    pub fn spawn(
        config: &Config,
        size: GridSize,
        proxy: EventLoopProxy<UserEvent>,
        command: Option<(String, Vec<String>)>,
    ) -> io::Result<Self> {
        let listener = Listener { proxy };
        let shell = command
            .or_else(|| config.shell_program())
            .map(|(program, args)| tty::Shell::new(program, args));

        let mut env = HashMap::new();
        env.insert("COLORTERM".to_string(), "truecolor".to_string());
        env.insert("TERM_PROGRAM".to_string(), "DogTerm".to_string());
        env.insert(
            "TERM_PROGRAM_VERSION".to_string(),
            env!("CARGO_PKG_VERSION").to_string(),
        );

        // `..Default::default()` preenche `escape_args`, que só existe no Windows.
        #[allow(clippy::needless_update)]
        let options = tty::Options {
            shell,
            working_directory: None,
            drain_on_exit: true,
            env,
            ..Default::default()
        };

        let pty = tty::new(&options, size.window_size(), 0)?;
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
        })
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.notifier.notify(bytes);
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
